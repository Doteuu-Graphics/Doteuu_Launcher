//! Client manifest files (L3): mods, configs and packs a server asks for, applied to the server's
//! game folder. Rules: Doteuu Core MANIFEST_V1 §2.4–§4 and §6.
//!
//! - Every path is checked before anything changes; one bad path rejects the whole manifest.
//! - Files come from their `sources` in order and must match the size and every listed hash
//!   (`sha256`/`sha512`). Downloads are cached by hash.
//! - `enforce` files are kept identical; `initial` files are only placed when missing; `update`
//!   files (a modpack's settings) are placed again only when the manifest's file changed (C-9).
//! - A file can come out of a ZIP at its original address (`archives`, §2.9): the ZIP and the file
//!   taken from it are both checked.
//! - Older copies of files the launcher placed (a mod the server updated or dropped) are moved to
//!   `.dot/replaced/<time>/`; only the last `KEEP_REPLACED` updates are kept there.
//! - The player's own files that had to make room (anything in `managedDirectories` the manifest
//!   does not list, or a file at a path the manifest now uses) go to `.dot/kept/<time>/` and are
//!   never deleted. Protected paths are never touched.
//! - The launcher's own record of what it placed is `.dot/sync-state.json` in the game folder,
//!   with each file's `meta` name and version, so the next sync can tell what changed
//!   ("Sodium 0.6.0 → 0.6.1", MANIFEST_V1 §3.4 / E-017). The last changes are kept in
//!   `.dot/last-changes.json`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};

use crate::{
    DataDirs,
    assets,
    distribution::{Location, Reference, resolve_reference_url},
};

/// Paths the launcher always leaves to the player (MANIFEST_V1 §6.3)
pub const DEFAULT_PROTECTED: [&str; 5] = dot_manifest::CLIENT_PROTECTED;
/// The launcher's own folder inside the game folder
const DOT_DIR: &str = ".dot";
/// Largest single file the launcher downloads for a server
const MAX_FILE_BYTES: u64 = dot_manifest::MAX_FILE;
/// Largest total an archive may unpack to when the manifest gives no `unpackedSize` (§3.2)
const MAX_UNPACKED_BYTES: u64 = dot_manifest::MAX_UNPACKED;
/// How the state file marks an archive folder
const ARCHIVE_MARK: &str = "archive:";
/// Files downloaded at the same time
const PARALLEL_DOWNLOADS: usize = 6;
/// Most archives one manifest may name (§2.9)
const MAX_ARCHIVES: usize = 16;
/// How many updates' worth of older files `.dot/replaced` keeps
pub const KEEP_REPLACED: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("the server's file list is invalid: {0}")]
    Invalid(String),
    #[error("{path}: {message}")]
    Download { path: String, message: String },
    #[error("{0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
}

fn invalid(m: impl Into<String>) -> SyncError {
    SyncError::Invalid(m.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncPolicy {
    Enforce,
    Initial,
    /// Placed when the manifest's file differs from the one placed last time (§3.1, C-9)
    Update,
}

/// A ZIP at its original address that files are taken from (§2.9)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceArchive {
    pub id: String,
    pub reference: Reference,
}

/// One file of the manifest
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    /// Size, hashes and download addresses (for a file that only comes out of an archive: the
    /// archive's address, see `inside`)
    pub reference: Reference,
    /// Archive id and entry name, when the file is taken from an archive (§2.9)
    pub inside: Option<(String, String)>,
    /// `sources` also has an address of the file itself
    pub direct: bool,
    pub sync: SyncPolicy,
    pub group: Option<String>,
    /// Display name (`meta.name`), when given
    pub name: Option<String>,
    /// Display version (`meta.version`), when given
    pub version: Option<String>,
    /// `origin.projectId`: the same project under another path is an update, not add + remove
    pub project: Option<String>,
    /// `type: "archive"`: a ZIP unpacked into the folder `path` (§3.2)
    pub archive: bool,
    /// Largest total size the archive may unpack to
    pub unpacked_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalGroup {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub default: bool,
}

/// What the launcher needs from a Java client manifest
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientManifest {
    pub id: String,
    pub version: String,
    pub minecraft_version: String,
    /// (`fabric` | `neoforge` | `forge`, version) — version may be absent (the recommended one)
    pub loader: Option<(String, Option<String>)>,
    pub files: Vec<ManifestFile>,
    pub archives: Vec<SourceArchive>,
    pub optional_groups: Vec<OptionalGroup>,
    pub managed: Vec<String>,
    pub protected: Vec<String>,
    /// In-game server list (§6.5). `None` when the manifest has no `serverList`: leave `servers.dat` alone.
    pub server_list: Option<Vec<crate::servers_dat::ServerEntry>>,
    /// Game option keys for `options.txt` (§6.6)
    pub options: Option<crate::options_txt::GameOptions>,
    /// Memory the game should get (§6.7)
    pub memory: Option<crate::memory::Wanted>,
}

/// `options` (MANIFEST_V1 §6.6)
fn game_options(doc: &serde_json::Value) -> Result<Option<crate::options_txt::GameOptions>, SyncError> {
    use crate::options_txt::{GameOptions, valid_key, valid_value};
    let Some(o) = doc.get("options") else { return Ok(None) };
    let group = |name: &str| -> Result<Vec<(String, String)>, SyncError> {
        let Some(map) = o.get(name) else { return Ok(Vec::new()) };
        let map = map.as_object().ok_or_else(|| invalid(format!("options.{name} is not an object")))?;
        map.iter()
            .map(|(k, v)| match v.as_str() {
                Some(v) if valid_key(k) && valid_value(v) => Ok((k.clone(), v.to_owned())),
                _ => Err(invalid(format!("options.{name}: bad key or value {k:?}"))),
            })
            .collect()
    };
    let out = GameOptions { enforce: group("enforce")?, initial: group("initial")? };
    if out.enforce.len() + out.initial.len() > 200 {
        return Err(invalid("options: more than 200 keys"));
    }
    if let Some((k, _)) = out.enforce.iter().find(|(k, _)| out.initial.iter().any(|(i, _)| i == k)) {
        return Err(invalid(format!("options: {k} is in both enforce and initial")));
    }
    Ok(Some(out))
}

/// `serverList` (MANIFEST_V1 §6.5): at most 16, unique addresses, no spaces in an address
fn server_list(doc: &serde_json::Value) -> Result<Option<Vec<crate::servers_dat::ServerEntry>>, SyncError> {
    let Some(list) = doc.get("serverList") else { return Ok(None) };
    let items = list.as_array().ok_or_else(|| invalid("serverList is not a list"))?;
    if items.len() > 16 {
        return Err(invalid("serverList has more than 16 servers"));
    }
    let mut out: Vec<crate::servers_dat::ServerEntry> = Vec::new();
    for s in items {
        let name = s["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.chars().count() <= 64);
        let address = s["address"].as_str().filter(|a| !a.is_empty() && a.len() <= 255 && !a.chars().any(|c| c.is_whitespace() || c.is_control()));
        let (Some(name), Some(address)) = (name, address) else {
            return Err(invalid("serverList: bad name or address"));
        };
        if out.iter().any(|e| e.address.eq_ignore_ascii_case(address)) {
            return Err(invalid(format!("serverList: {address} twice")));
        }
        let resource_pack = match s["resourcePack"].as_str() {
            Some("enabled") => Some(true),
            Some("disabled") => Some(false),
            _ => None,
        };
        out.push(crate::servers_dat::ServerEntry { name: name.to_owned(), address: address.to_owned(), resource_pack });
    }
    Ok(Some(out))
}

// Path rules come from Doteuu_Core `dot-manifest` (the same as the Publisher and Server Engine)

/// MANIFEST_V1 §2.4. `allow_wildcards` for protected-path patterns (§2.5).
pub fn check_path(path: &str, allow_wildcards: bool) -> Result<(), String> {
    dot_manifest::check_path(path, allow_wildcards).map_err(|e| e.to_string())
}

/// Does `pattern` (§2.5: `*`, `**`, folder name = whole folder) cover `path`? Case-insensitive.
pub use dot_manifest::pattern_matches;

fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str, SyncError> {
    v[key].as_str().ok_or_else(|| invalid(format!("{key} is missing")))
}

fn hex_ok(v: Option<&str>, len: usize) -> bool {
    v.is_none_or(|h| h.len() == len && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// `archives` (MANIFEST_V1 §2.9)
fn source_archives(doc: &Value, base: &Location) -> Result<Vec<SourceArchive>, SyncError> {
    let mut out: Vec<SourceArchive> = Vec::new();
    for a in doc["archives"].as_array().into_iter().flatten() {
        let id = str_field(a, "id")?;
        if out.len() == MAX_ARCHIVES || out.iter().any(|x| x.id == id) {
            return Err(invalid(format!("archives: too many, or {id:?} twice")));
        }
        let size = a["size"].as_u64().ok_or_else(|| invalid(format!("archive {id}: size is missing")))?;
        let (sha256, sha512) = (a["hashes"]["sha256"].as_str(), a["hashes"]["sha512"].as_str());
        if (sha256.is_none() && sha512.is_none()) || !hex_ok(sha256, 64) || !hex_ok(sha512, 128) {
            return Err(invalid(format!("archive {id}: needs a lowercase sha256 or sha512")));
        }
        let mut locations = Vec::new();
        for s in a["sources"].as_array().into_iter().flatten() {
            if let Some(url) = s["url"].as_str() {
                locations.push(resolve_reference_url(base, url).map_err(|e| invalid(format!("archive {id}: {e}")))?);
            }
        }
        if locations.is_empty() {
            return Err(invalid(format!("archive {id}: no source")));
        }
        let location = locations.remove(0);
        out.push(SourceArchive {
            id: id.to_owned(),
            reference: Reference {
                location,
                mirrors: locations,
                size,
                sha256: sha256.map(str::to_owned),
                sha512: sha512.map(str::to_owned),
            },
        });
    }
    Ok(out)
}

/// Reads and checks a Java client manifest. `base` is where the manifest came from
/// (relative `sources` resolve against it).
pub fn parse_client_manifest(bytes: &[u8], base: &Location) -> Result<ClientManifest, SyncError> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    if doc["format"].as_str() != Some("dot.client-manifest") {
        return Err(invalid("not a client manifest"));
    }
    if doc["schemaVersion"].as_u64() != Some(1) {
        return Err(invalid("unsupported schemaVersion"));
    }
    if doc["minecraft"]["edition"].as_str() != Some("java") {
        return Err(invalid("not a Java manifest"));
    }
    let minecraft_version = str_field(&doc["minecraft"], "version")?.to_owned();
    let loader = match doc.get("loader") {
        Some(l) if !l.is_null() => {
            let kind = str_field(l, "type")?.to_owned();
            if crate::game::LoaderKind::parse(&kind).is_none() {
                return Err(invalid(format!("loader {kind} is not supported yet")));
            }
            Some((kind, l["version"].as_str().map(str::to_owned)))
        }
        _ => None,
    };

    let mut groups = Vec::new();
    for g in doc["optionalGroups"].as_array().into_iter().flatten() {
        let id = str_field(g, "id")?;
        let ok = !id.is_empty()
            && id.len() <= 64
            && id.as_bytes()[0].is_ascii_alphanumeric()
            && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if !ok || groups.iter().any(|x: &OptionalGroup| x.id == id) {
            return Err(invalid(format!("bad optional group {id:?}")));
        }
        groups.push(OptionalGroup {
            id: id.to_owned(),
            name: g["name"].as_str().unwrap_or(id).to_owned(),
            description: g["description"].as_str().map(str::to_owned),
            default: g["default"].as_bool().unwrap_or(false),
        });
    }

    let list = |key: &str, wildcards: bool| -> Result<Vec<String>, SyncError> {
        let mut out = Vec::new();
        for v in doc[key].as_array().into_iter().flatten() {
            let p = v.as_str().ok_or_else(|| invalid(format!("{key} must be paths")))?;
            check_path(p, wildcards).map_err(invalid)?;
            out.push(p.to_owned());
        }
        Ok(out)
    };
    let managed = list("managedDirectories", false)?;
    let protected = list("protectedPaths", true)?;

    let archives = source_archives(&doc, base)?;
    let mut files = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for f in doc["files"].as_array().ok_or_else(|| invalid("files is missing"))? {
        let path = str_field(f, "path")?;
        check_path(path, false).map_err(invalid)?;
        let archive = match f["type"].as_str() {
            None | Some("file") => false,
            Some("archive") => true,
            Some(other) => return Err(invalid(format!("{path}: unknown type {other}"))),
        };
        if DEFAULT_PROTECTED.iter().any(|p| pattern_matches(p, path)) {
            return Err(invalid(format!("{path} is a protected path")));
        }
        let lower = path.to_lowercase();
        if !seen.insert(lower.clone()) {
            return Err(invalid(format!("{path} is listed twice")));
        }
        let size = f["size"].as_u64().ok_or_else(|| invalid(format!("{path}: size is missing")))?;
        let sha256 = f["hashes"]["sha256"].as_str();
        let sha512 = f["hashes"]["sha512"].as_str();
        if (sha256.is_none() && sha512.is_none()) || !hex_ok(sha256, 64) || !hex_ok(sha512, 128) {
            return Err(invalid(format!("{path}: needs a lowercase sha256 or sha512")));
        }
        let mut locations = Vec::new();
        let mut inside = None;
        for s in f["sources"].as_array().into_iter().flatten() {
            if let Some(url) = s["url"].as_str() {
                locations.push(resolve_reference_url(base, url).map_err(|e| invalid(format!("{path}: {e}")))?);
            } else if let (Some(id), Some(entry)) = (s["archive"].as_str(), s["entry"].as_str()) {
                check_path(entry, false).map_err(|e| invalid(format!("{path}: {e}")))?;
                if !archives.iter().any(|a| a.id == id) {
                    return Err(invalid(format!("{path}: unknown archive {id}")));
                }
                inside = inside.or(Some((id.to_owned(), entry.to_owned())));
            }
        }
        let direct = !locations.is_empty();
        if let (false, Some((id, _))) = (direct, &inside) {
            let archive = archives.iter().find(|a| &a.id == id).expect("checked above");
            locations.push(archive.reference.location.clone());
        }
        if locations.is_empty() {
            return Err(invalid(format!("{path}: no source")));
        }
        let group = f["group"].as_str().map(str::to_owned);
        if let Some(g) = &group
            && !groups.iter().any(|x| &x.id == g)
        {
            return Err(invalid(format!("{path}: unknown group {g}")));
        }
        let sync = match f["sync"].as_str() {
            None | Some("enforce") => SyncPolicy::Enforce,
            Some("initial") => SyncPolicy::Initial,
            Some("update") if !archive => SyncPolicy::Update,
            Some(other) => return Err(invalid(format!("{path}: unknown sync {other}"))),
        };
        let location = locations.remove(0);
        files.push(ManifestFile {
            path: path.to_owned(),
            reference: Reference {
                location,
                mirrors: locations,
                size,
                sha256: sha256.map(str::to_owned),
                sha512: sha512.map(str::to_owned),
            },
            inside,
            direct,
            sync,
            group,
            name: f["meta"]["name"].as_str().map(str::to_owned),
            version: f["meta"]["version"].as_str().map(str::to_owned),
            project: f["origin"]["projectId"].as_str().map(str::to_owned),
            archive,
            unpacked_size: f["unpackedSize"].as_u64(),
        });
    }
    // A path must not be a folder of another path (mods/a.jar and mods/a.jar/b)
    for a in &seen {
        let folder = format!("{a}/");
        if seen.iter().any(|b| b.starts_with(&folder)) {
            return Err(invalid(format!("{a} is both a file and a folder")));
        }
    }
    Ok(ClientManifest {
        id: str_field(&doc, "id")?.to_owned(),
        version: str_field(&doc, "version")?.to_owned(),
        minecraft_version,
        loader,
        files,
        archives,
        optional_groups: groups,
        managed,
        protected,
        server_list: server_list(&doc)?,
        options: game_options(&doc)?,
        memory: crate::memory::parse(&doc).map_err(invalid)?,
    })
}

/// What the launcher placed last time (§4.2)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SyncState {
    /// path → hash of what was placed (sha256 or sha512 hex)
    files: BTreeMap<String, String>,
    /// path → what the manifest said about it (older state files have none)
    #[serde(default)]
    meta: BTreeMap<String, FileMeta>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct FileMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
}

/// One file that changed, for the screen
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// `meta.name`, or the file name
    pub name: String,
    /// Version before (updates and removals), when known
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Version after (additions and updates), when known
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// What a sync changed in the server's files
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    /// First sync of this game folder: everything is new, there is nothing to compare
    pub first: bool,
    pub added: Vec<Change>,
    pub updated: Vec<Change>,
    pub removed: Vec<Change>,
    /// The player's own files moved to `.dot/kept` (never deleted)
    pub kept_aside: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.updated.is_empty() && self.removed.is_empty() && self.kept_aside.is_empty()
    }
}

/// The changes of the last sync that changed anything, with when it happened (Unix seconds)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChanges {
    pub at: u64,
    #[serde(flatten)]
    pub changes: Changes,
}

/// Result of one sync, for the screen
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub placed: usize,
    pub kept: usize,
    /// Moved aside (not deleted)
    pub removed: Vec<String>,
    /// Dropped from the manifest but changed by the player — left alone
    pub left_changed: Vec<String>,
    /// What changed, by name and version
    pub changes: Changes,
}

/// The last recorded changes of a game folder, if any
pub fn last_changes(game_dir: &Path) -> Option<SavedChanges> {
    std::fs::read(game_dir.join(DOT_DIR).join("last-changes.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// The folder for the player's own files that had to make room (never cleaned up)
pub fn kept_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(DOT_DIR).join("kept")
}

fn display_name(path: &str, meta: Option<&FileMeta>) -> String {
    meta.and_then(|m| m.name.clone())
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned())
}

/// Compares what was placed before with what is placed now
fn diff_states(before: &SyncState, after: &SyncState, first: bool) -> Changes {
    let mut changes = Changes { first, ..Changes::default() };
    if first {
        return changes;
    }
    let gone: Vec<&String> = before.files.keys().filter(|p| !after.files.contains_key(*p)).collect();
    let mut matched: HashSet<&String> = HashSet::new();
    for (path, hash) in &after.files {
        let meta = after.meta.get(path);
        match before.files.get(path) {
            Some(old) if old == hash => {}
            Some(_) => changes.updated.push(Change {
                path: path.clone(),
                name: display_name(path, meta),
                from: before.meta.get(path).and_then(|m| m.version.clone()),
                to: meta.and_then(|m| m.version.clone()),
            }),
            None => {
                // a mod's file name usually carries its version: same project = update
                let project = meta.and_then(|m| m.project.as_ref());
                let previous = project.and_then(|id| {
                    gone.iter()
                        .find(|p| !matched.contains(*p) && before.meta.get(**p).and_then(|m| m.project.as_ref()) == Some(id))
                        .copied()
                });
                match previous {
                    Some(old_path) => {
                        matched.insert(old_path);
                        changes.updated.push(Change {
                            path: path.clone(),
                            name: display_name(path, meta),
                            from: before.meta.get(old_path).and_then(|m| m.version.clone()),
                            to: meta.and_then(|m| m.version.clone()),
                        });
                    }
                    None => changes.added.push(Change {
                        path: path.clone(),
                        name: display_name(path, meta),
                        from: None,
                        to: meta.and_then(|m| m.version.clone()),
                    }),
                }
            }
        }
    }
    for path in gone {
        if matched.contains(path) {
            continue;
        }
        let meta = before.meta.get(path);
        changes.removed.push(Change {
            path: path.clone(),
            name: display_name(path, meta),
            from: meta.and_then(|m| m.version.clone()),
            to: None,
        });
    }
    // the many small files of a modpack share one name and version: say it once
    for list in [&mut changes.added, &mut changes.updated, &mut changes.removed] {
        let mut said: HashSet<(String, Option<String>, Option<String>)> = HashSet::new();
        list.retain(|c| said.insert((c.name.clone(), c.from.clone(), c.to.clone())));
    }
    changes
}

/// A new, unused folder `<base>/<millis>` (a suffix when two syncs share a millisecond)
fn stamped_dir(base: &Path) -> PathBuf {
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut dir = base.join(format!("{millis:015}"));
    let mut n = 1;
    while dir.exists() {
        dir = base.join(format!("{millis:015}-{n}"));
        n += 1;
    }
    dir
}

/// Keeps the newest `keep` folders in `.dot/replaced` and deletes the rest
fn prune_replaced(dot: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dot.join("replaced")) else { return };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    let extra = dirs.len().saturating_sub(keep);
    for old in dirs.into_iter().take(extra) {
        let _ = std::fs::remove_dir_all(old);
    }
}

fn file_hash(path: &Path, want: &Reference) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 != want.size {
        return Some(String::new());
    }
    Some(if want.sha256.is_some() { hex::encode(Sha256::digest(&bytes)) } else { hex::encode(Sha512::digest(&bytes)) })
}

fn hash_any(path: &Path) -> Option<(String, String)> {
    let bytes = std::fs::read(path).ok()?;
    Some((hex::encode(Sha256::digest(&bytes)), hex::encode(Sha512::digest(&bytes))))
}

fn wanted_hash(r: &Reference) -> String {
    r.sha256.clone().or_else(|| r.sha512.clone()).unwrap_or_default()
}

fn io(e: std::io::Error, what: &Path) -> SyncError {
    SyncError::Io(format!("{}: {e}", what.display()))
}

/// Where the bytes of the manifest's files come from: downloads (kept in the cache, not in
/// memory) and the archives opened for this sync
struct Fetcher<'a> {
    dirs: &'a DataDirs,
    archives: HashMap<&'a str, Vec<u8>>,
}

impl Fetcher<'_> {
    /// The file, checked against its size and hashes
    fn bytes(&self, f: &ManifestFile) -> Result<Vec<u8>, SyncError> {
        let failed = |message: String| SyncError::Download { path: f.path.clone(), message };
        if f.direct {
            match assets::fetch_verified(self.dirs, &f.reference, MAX_FILE_BYTES) {
                Ok(bytes) => return Ok(bytes),
                Err(e) if f.inside.is_none() => return Err(failed(e.to_string())),
                Err(_) => {}
            }
        }
        let (id, name) = f.inside.as_ref().expect("a file has an address or an archive");
        let zip = self.archives.get(id.as_str()).ok_or_else(|| failed(format!("{id} was not downloaded")))?;
        let bytes = archive_entry(zip, name, f.reference.size).map_err(failed)?;
        if !assets::matches(&f.reference, &bytes) {
            return Err(SyncError::Download { path: f.path.clone(), message: format!("{name} in {id} does not match its hash") });
        }
        Ok(bytes)
    }
}

/// One file of a ZIP, at most `size` bytes
fn archive_entry(zip: &[u8], name: &str, size: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    if size > MAX_FILE_BYTES {
        return Err("the file is too large".into());
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| e.to_string())?;
    let entry = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut out = Vec::new();
    entry.take(size + 1).read_to_end(&mut out).map_err(|e| format!("{name}: {e}"))?;
    Ok(out)
}

/// Runs `job` for every item, a few at a time; `progress` is called on this thread. Stops at the
/// first error or when cancelled.
fn in_parallel<T: Sync>(
    items: &[T],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(),
    job: impl Fn(&T) -> Result<(), SyncError> + Sync,
) -> Result<(), SyncError> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), SyncError>>();
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL_DOWNLOADS.min(items.len()) {
            let (tx, next, stop, job) = (tx.clone(), &next, &stop, &job);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let result = if cancel.load(Ordering::Relaxed) { Err(SyncError::Cancelled) } else { job(item) };
                    if result.is_err() {
                        stop.store(true, Ordering::Relaxed);
                    }
                    let _ = tx.send(result);
                }
            });
        }
        drop(tx);
        let mut first_error = None;
        for result in rx {
            match result {
                Ok(()) => progress(),
                Err(e) => first_error = first_error.or(Some(e)),
            }
        }
        first_error.map_or(Ok(()), Err)
    })
}

/// Brings `game_dir` in line with the manifest. `enabled` lists the optional groups switched on.
/// `progress(done, total)` counts files to fetch.
pub fn apply(
    dirs: &DataDirs,
    game_dir: &Path,
    manifest: &ClientManifest,
    enabled: &HashSet<String>,
    progress: &dyn Fn(usize, usize),
    cancel: &AtomicBool,
) -> Result<SyncReport, SyncError> {
    let dot = game_dir.join(DOT_DIR);
    let state_path = dot.join("sync-state.json");
    // a record that is there but cannot be read right now must not look like "nothing placed yet":
    // that would put the pack's settings over the player's
    let previous_bytes = match std::fs::read(&state_path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e, &state_path)),
    };
    let first = previous_bytes.is_none();
    let had_options = game_dir.join("options.txt").exists();
    let previous: SyncState = previous_bytes.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // older copies of what we placed, and the player's own files that had to make room
    let replaced_dir = stamped_dir(&dot.join("replaced"));
    let kept_dir = stamped_dir(&kept_dir(game_dir));
    let placed_before = |path: &str| previous.files.keys().any(|p| p.eq_ignore_ascii_case(path));
    let protected = |p: &str| {
        DEFAULT_PROTECTED.iter().any(|x| pattern_matches(x, p)) || manifest.protected.iter().any(|x| pattern_matches(x, p))
    };

    // 1. plan
    let wanted: Vec<&ManifestFile> = manifest
        .files
        .iter()
        .filter(|f| f.group.as_ref().is_none_or(|g| enabled.contains(g)))
        .collect();
    let mut todo = Vec::new();
    let mut report = SyncReport::default();
    let up_to_date = |f: &&ManifestFile| {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let target = game_dir.join(&f.path);
        if f.archive {
            // a folder: the record says which ZIP was unpacked there
            let unpacked = previous.files.get(&f.path).map(String::as_str) == Some(&format!("{ARCHIVE_MARK}{}", wanted_hash(&f.reference)));
            target.is_dir() && (f.sync == SyncPolicy::Initial || unpacked)
        } else {
            match f.sync {
                SyncPolicy::Initial => target.is_file(),
                SyncPolicy::Enforce => file_hash(&target, &f.reference).as_deref() == Some(&wanted_hash(&f.reference)),
                // changed by the game or the player since: theirs stays until the manifest's file changes
                SyncPolicy::Update => {
                    target.is_file()
                        && (previous.files.get(&f.path) == Some(&wanted_hash(&f.reference))
                            || file_hash(&target, &f.reference).as_deref() == Some(&wanted_hash(&f.reference)))
                }
            }
        }
    };
    let checked = crate::parallel::map(&wanted, up_to_date);
    if cancel.load(Ordering::Relaxed) {
        return Err(SyncError::Cancelled);
    }
    for (f, ok) in wanted.iter().zip(checked) {
        if ok {
            report.kept += 1;
        } else {
            todo.push(*f);
        }
    }

    // 2. fetch (verified, cached by hash) before changing anything. The bytes stay in the cache,
    // not in memory: a modpack is several hundred MB.
    let archives: Vec<&SourceArchive> = manifest
        .archives
        .iter()
        .filter(|a| todo.iter().any(|f| f.inside.as_ref().is_some_and(|(id, _)| *id == a.id)))
        .collect();
    let total = todo.len() + archives.len();
    let mut done = 0;
    progress(0, total);
    let mut fetcher = Fetcher { dirs, archives: HashMap::new() };
    for a in archives {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        let bytes = assets::fetch_verified(dirs, &a.reference, MAX_FILE_BYTES)
            .map_err(|e| SyncError::Download { path: a.id.clone(), message: e.to_string() })?;
        fetcher.archives.insert(&a.id, bytes);
        done += 1;
        progress(done, total);
    }
    in_parallel(
        &todo,
        cancel,
        &mut || {
            done += 1;
            progress(done, total);
        },
        |f| fetcher.bytes(f).map(drop),
    )?;
    let changing: HashSet<&str> = todo.iter().map(|f| f.path.as_str()).collect();

    // 3. move aside what should go
    let wanted_paths: HashSet<String> = wanted.iter().map(|f| f.path.to_lowercase()).collect();
    let all_listed: HashSet<String> = manifest.files.iter().map(|f| f.path.to_lowercase()).collect();
    let mut to_remove: Vec<String> = Vec::new();
    // dropped from the manifest, placed by us earlier
    for (path, hash) in &previous.files {
        if wanted_paths.contains(&path.to_lowercase()) || protected(path) {
            continue;
        }
        let target = game_dir.join(path);
        if hash.starts_with(ARCHIVE_MARK) {
            if target.is_dir() {
                to_remove.push(path.clone());
            }
            continue;
        }
        if !target.is_file() {
            continue;
        }
        let unchanged = hash_any(&target).is_some_and(|(a, b)| &a == hash || &b == hash);
        let was_enforce = manifest.files.iter().find(|f| f.path.eq_ignore_ascii_case(path)).is_none_or(|f| f.sync != SyncPolicy::Initial);
        if unchanged && was_enforce {
            to_remove.push(path.clone());
        } else if !all_listed.contains(&path.to_lowercase()) {
            report.left_changed.push(path.clone());
        }
    }
    let archive_dirs: Vec<String> = wanted.iter().filter(|f| f.archive).map(|f| format!("{}/", f.path.to_lowercase())).collect();
    let in_archive = |rel: &str| {
        let rel = rel.to_lowercase();
        archive_dirs.iter().any(|d| rel.starts_with(d.as_str()))
    };
    // managed folders: anything not wanted
    for dir in &manifest.managed {
        let root = game_dir.join(dir);
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for e in entries.flatten() {
                let p = e.path();
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    stack.push(p);
                    continue;
                }
                let rel = p.strip_prefix(game_dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                if !wanted_paths.contains(&rel.to_lowercase()) && !in_archive(&rel) && !protected(&rel) && !to_remove.contains(&rel) {
                    to_remove.push(rel);
                }
            }
        }
    }
    for rel in &to_remove {
        let from = game_dir.join(rel);
        let to = if placed_before(rel) {
            replaced_dir.join(rel)
        } else {
            report.changes.kept_aside.push(rel.clone());
            kept_dir.join(rel)
        };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
        }
        std::fs::rename(&from, &to).map_err(|e| io(e, &from))?;
        report.removed.push(rel.clone());
    }

    // 4. place
    let mut state = SyncState::default();
    for f in &wanted {
        let target = game_dir.join(&f.path);
        let bytes = if changing.contains(f.path.as_str()) { Some(fetcher.bytes(f)?) } else { None };
        if let Some(bytes) = &bytes
            && f.archive
        {
            // check everything first, then replace the folder as a whole
            let limit = f.unpacked_size.unwrap_or(MAX_UNPACKED_BYTES).min(MAX_UNPACKED_BYTES);
            check_zip(bytes, limit).map_err(|m| invalid(format!("{}: {m}", f.path)))?;
            if target.exists() {
                let aside = if placed_before(&f.path) { replaced_dir.join(&f.path) } else { kept_dir.join(&f.path) };
                if let Some(parent) = aside.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
                }
                std::fs::rename(&target, &aside).map_err(|e| io(e, &target))?;
            }
            extract_zip(bytes, &target)?;
            report.placed += 1;
        } else if let Some(bytes) = &bytes {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
            }
            // an older version the player had is kept aside, never overwritten silently
            if target.is_file() {
                let aside = if placed_before(&f.path) {
                    replaced_dir.join(&f.path)
                } else {
                    report.changes.kept_aside.push(f.path.clone());
                    kept_dir.join(&f.path)
                };
                if let Some(parent) = aside.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
                }
                std::fs::rename(&target, &aside).map_err(|e| io(e, &target))?;
            }
            let mut tmp = target.clone().into_os_string();
            tmp.push(".part");
            let tmp = PathBuf::from(tmp);
            std::fs::write(&tmp, bytes).map_err(|e| io(e, &tmp))?;
            std::fs::rename(&tmp, &target).map_err(|e| io(e, &target))?;
            report.placed += 1;
        }
        if f.sync != SyncPolicy::Initial {
            let mark = if f.archive { ARCHIVE_MARK } else { "" };
            state.files.insert(f.path.clone(), format!("{mark}{}", wanted_hash(&f.reference)));
            state.meta.insert(
                f.path.clone(),
                FileMeta { name: f.name.clone(), version: f.version.clone(), project: f.project.clone() },
            );
        }
    }

    // 5. record
    if first || state != previous {
        std::fs::create_dir_all(&dot).map_err(|e| io(e, &dot))?;
        let text = serde_json::to_vec_pretty(&state).expect("state serializes");
        write_whole(&state_path, &text).map_err(|e| io(e, &state_path))?;
    }
    let kept_aside = std::mem::take(&mut report.changes.kept_aside);
    report.changes = diff_states(&previous, &state, first);
    report.changes.kept_aside = kept_aside;
    if !report.changes.is_empty() || first {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let saved = SavedChanges { at, changes: report.changes.clone() };
        let path = dot.join("last-changes.json");
        let _ = std::fs::write(&path, serde_json::to_vec_pretty(&saved).expect("changes serialize"));
    }
    prune_replaced(&dot, KEEP_REPLACED);
    if let Some(options) = &manifest.options {
        crate::options_txt::merge(game_dir, options, !had_options).map_err(|e| io(e, &game_dir.join("options.txt")))?;
    }
    if let Some(list) = &manifest.server_list {
        crate::servers_dat::merge(game_dir, &dot, list).map_err(|e| io(e, &game_dir.join("servers.dat")))?;
    }
    Ok(report)
}

/// Replaces a file as a whole: after a crash or on a full disk the old one is still there
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let tmp = path.with_extension("json.part");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// §3.2: every entry path passes §2.4, no links, total size within `limit`
use dot_manifest::check_zip;

/// Unpacks a checked ZIP into `dest`
fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), SyncError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| invalid(e.to_string()))?;
    std::fs::create_dir_all(dest).map_err(|e| io(e, dest))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| invalid(e.to_string()))?;
        let name = entry.name().map_err(|e| invalid(e.to_string()))?.trim_end_matches('/').to_owned();
        if name.is_empty() {
            continue;
        }
        let out = dest.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| io(e, &out))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
        }
        let mut file = std::fs::File::create(&out).map_err(|e| io(e, &out))?;
        std::io::copy(&mut entry, &mut file).map_err(|e| io(e, &out))?;
    }
    Ok(())
}

/// Turns an optional group on or off for this server (applied at the next sync)
pub fn set_group(game_dir: &Path, id: &str, on: bool) -> Result<(), SyncError> {
    let dot = game_dir.join(DOT_DIR);
    let path = dot.join("groups.json");
    let mut saved: BTreeMap<String, bool> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    saved.insert(id.to_owned(), on);
    std::fs::create_dir_all(&dot).map_err(|e| io(e, &dot))?;
    std::fs::write(&path, serde_json::to_vec_pretty(&saved).expect("groups serialize")).map_err(|e| io(e, &path))
}

/// Optional groups the player turned on for a server (remembered per game folder)
pub fn enabled_groups(game_dir: &Path, manifest: &ClientManifest) -> HashSet<String> {
    let saved: Option<HashMap<String, bool>> = std::fs::read(game_dir.join(DOT_DIR).join("groups.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    manifest
        .optional_groups
        .iter()
        .filter(|g| saved.as_ref().and_then(|s| s.get(&g.id).copied()).unwrap_or(g.default))
        .map(|g| g.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_rules() {
        for ok in ["mods/a.jar", "config/x/y.toml", "options.txt", "shaderpacks/My Pack.zip"] {
            assert!(check_path(ok, false).is_ok(), "{ok}");
        }
        for bad in ["/abs", "a\\b", "C:/x", "a//b", "./a", "a/../b", "a/b.", "a/b ", "nul.txt", "COM1", "a/<b>", "a/*"] {
            assert!(check_path(bad, false).is_err(), "{bad}");
        }
        assert!(check_path("config/*.json", true).is_ok());
    }

    #[test]
    fn patterns() {
        assert!(pattern_matches("screenshots", "screenshots/2026/a.png"));
        assert!(pattern_matches("servers.dat", "servers.dat"));
        assert!(pattern_matches("config/*.json", "CONFIG/a.json"));
        assert!(!pattern_matches("config/*.json", "config/sub/a.json"));
        assert!(pattern_matches("config/**", "config/sub/a.json"));
        assert!(!pattern_matches("saves", "savesx/a"));
    }

    fn manifest_json(files: &str) -> Vec<u8> {
        format!(
            r#"{{"format":"dot.client-manifest","schemaVersion":1,"id":"s","version":"1","minecraft":{{"edition":"java","version":"26.3"}},
            "managedDirectories":["mods"],"optionalGroups":[{{"id":"shaders","name":"쉐이더","default":false}}],"files":[{files}]}}"#
        )
        .into_bytes()
    }

    fn entry(path: &str, bytes: &[u8], extra: &str) -> String {
        format!(
            r#"{{"path":"{path}","size":{},"hashes":{{"sha256":"{}"}},"sources":[{{"url":"objects/{}"}}]{extra}}}"#,
            bytes.len(),
            hex::encode(Sha256::digest(bytes)),
            hex::encode(Sha256::digest(bytes))
        )
    }

    #[test]
    fn reads_the_game_memory() {
        let base = Location::File(PathBuf::from("/m/client.json"));
        let with = |memory: &str| {
            let text = String::from_utf8(manifest_json("")).unwrap().replacen("\"files\"", &format!("\"memory\":{memory},\"files\""), 1);
            parse_client_manifest(text.as_bytes(), &base)
        };
        assert_eq!(parse_client_manifest(&manifest_json(""), &base).unwrap().memory, None);
        let wanted = with(r#"{"minimumMb":6144,"recommendedMb":8192}"#).unwrap().memory.unwrap();
        assert_eq!((wanted.minimum, wanted.recommended), (Some(6144), Some(8192)));
        assert!(with(r#"{"recommendedMb":8}"#).is_err());
    }

    #[test]
    fn rejects_bad_manifests() {
        let base = Location::File(PathBuf::from("/m/client.json"));
        let bad = |files: &str| parse_client_manifest(&manifest_json(files), &base).is_err();
        assert!(bad(&entry("../x", b"a", "")));
        assert!(bad(&entry("saves/w/level.dat", b"a", "")));
        assert!(bad(&format!("{},{}", entry("mods/A.jar", b"a", ""), entry("mods/a.jar", b"b", ""))));
        assert!(bad(&format!("{},{}", entry("mods/a.jar", b"a", ""), entry("mods/a.jar/x", b"b", ""))));
        assert!(bad(&entry("mods/a.jar", b"a", r#","group":"nope""#)));
        assert!(bad(&entry("mods/a.jar", b"a", r#","type":"folder""#)));
        assert!(bad(r#"{"path":"mods/a.jar","size":1,"hashes":{"sha1":"00"},"sources":[{"url":"x"}]}"#));
        assert!(bad(r#"{"path":"mods/a.jar","size":1,"hashes":{"sha256":"00"},"sources":[{"url":"http://x/a"}]}"#));
        assert!(!bad(&entry("mods/a.jar", b"a", "")));
    }

    #[test]
    fn reads_the_server_list() {
        let base = Location::File(PathBuf::from("/m/client.json"));
        let with = |list: &str| {
            let text = String::from_utf8(manifest_json("")).unwrap().replacen("\"files\"", &format!("\"serverList\":{list},\"files\""), 1);
            parse_client_manifest(text.as_bytes(), &base)
        };
        let m = with(r#"[{"name":"도트","address":"play.example.com","resourcePack":"enabled"}]"#).unwrap();
        assert_eq!(m.server_list.unwrap()[0].resource_pack, Some(true));
        assert!(parse_client_manifest(&manifest_json(""), &base).unwrap().server_list.is_none());
        assert!(with(r#"[{"name":"a","address":"x.example"},{"name":"b","address":"X.example"}]"#).is_err());
        assert!(with(r#"[{"name":"a","address":"has space"}]"#).is_err());
        // game options (C-5)
        let opts = |o: &str| {
            let text = String::from_utf8(manifest_json("")).unwrap().replacen("\"files\"", &format!("\"options\":{o},\"files\""), 1);
            parse_client_manifest(text.as_bytes(), &base)
        };
        let m = opts(r#"{"enforce":{"lang":"ko_kr"},"initial":{"renderDistance":"12"}}"#).unwrap();
        assert_eq!(m.options.unwrap().enforce, [("lang".to_owned(), "ko_kr".to_owned())]);
        assert!(opts(r#"{"enforce":{"a:b":"1"}}"#).is_err());
        assert!(opts(r#"{"enforce":{"lang":"ko_kr"},"initial":{"lang":"en_us"}}"#).is_err());
    }

    #[test]
    fn reads_the_mod_loader() {
        let base = Location::File(PathBuf::from("/m/client.json"));
        let with = |l: &str| {
            let text = String::from_utf8(manifest_json("")).unwrap().replacen("\"files\"", &format!("\"loader\":{l},\"files\""), 1);
            parse_client_manifest(text.as_bytes(), &base)
        };
        for kind in ["fabric", "neoforge", "forge"] {
            let m = with(&format!(r#"{{"type":"{kind}","version":"1.0"}}"#)).unwrap();
            assert_eq!(m.loader, Some((kind.to_owned(), Some("1.0".to_owned()))));
        }
        assert_eq!(with(r#"{"type":"neoforge"}"#).unwrap().loader, Some(("neoforge".to_owned(), None)));
        assert!(with(r#"{"type":"quilt","version":"0.29"}"#).is_err());
        assert!(parse_client_manifest(&manifest_json(""), &base).unwrap().loader.is_none());
    }

    /// First values win over the options.txt that came in the same sync, then the player's stay
    #[test]
    fn first_options_are_set_once() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        let pack = b"version:3955\nkey_key.map:key.keyboard.m\n";
        std::fs::create_dir_all(site.join("objects")).unwrap();
        std::fs::write(site.join("objects").join(hex::encode(Sha256::digest(pack))), pack).unwrap();
        let (dirs, game) = (DataDirs::at(tmp.path().join("data")), tmp.path().join("game"));
        let sync = |key: &str| {
            let text = String::from_utf8(manifest_json(&entry("options.txt", pack, r#","sync":"initial""#))).unwrap();
            let options = format!(r#""options":{{"initial":{{"key_key.map":"{key}"}}}},"files""#);
            let m = parse_client_manifest(text.replacen("\"files\"", &options, 1).as_bytes(), &Location::File(site.join("client.json"))).unwrap();
            apply(&dirs, &game, &m, &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
            std::fs::read_to_string(game.join("options.txt")).unwrap()
        };
        assert_eq!(sync("key.keyboard.j"), "version:3955\nkey_key.map:key.keyboard.j\n");
        std::fs::write(game.join("options.txt"), "version:3955\nkey_key.map:key.keyboard.k\n").unwrap();
        assert_eq!(sync("key.keyboard.j"), "version:3955\nkey_key.map:key.keyboard.k\n");
        assert_eq!(sync("key.keyboard.h"), "version:3955\nkey_key.map:key.keyboard.k\n");
    }

    /// A local "server": manifest and objects in a folder; sync into a game folder
    #[test]
    fn syncs_enforces_and_moves_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        let put = |bytes: &[u8]| {
            let h = hex::encode(Sha256::digest(bytes));
            std::fs::create_dir_all(site.join("objects")).unwrap();
            std::fs::write(site.join("objects").join(&h), bytes).unwrap();
        };
        for b in [&b"mod-a v1"[..], b"mod-b", b"options default", b"shader", b"mod-a v2"] {
            put(b);
        }
        let base = Location::File(site.join("client.json"));
        let dirs = DataDirs::at(tmp.path().join("data"));
        let game = tmp.path().join("game");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/players-own.jar"), b"own").unwrap();
        std::fs::create_dir_all(game.join("saves/w")).unwrap();
        std::fs::write(game.join("saves/w/level.dat"), b"world").unwrap();

        let v1 = parse_client_manifest(
            &manifest_json(&[
                entry("mods/a.jar", b"mod-a v1", ""),
                entry("mods/b.jar", b"mod-b", ""),
                entry("options.txt", b"options default", r#","sync":"initial""#),
                entry("shaderpacks/s.zip", b"shader", r#","group":"shaders""#),
            ]
            .join(",")),
            &base,
        )
        .unwrap();
        let groups = enabled_groups(&game, &v1);
        assert!(groups.is_empty());
        let r = apply(&dirs, &game, &v1, &groups, &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.placed, 3);
        assert_eq!(r.removed, vec!["mods/players-own.jar".to_owned()]);
        assert!(r.changes.first);
        // the player's own mod is kept, never deleted
        assert_eq!(r.changes.kept_aside, vec!["mods/players-own.jar".to_owned()]);
        assert_eq!(walk(&game.join(".dot/kept")), 1);
        assert!(!game.join("shaderpacks/s.zip").exists());
        assert_eq!(std::fs::read(game.join("saves/w/level.dat")).unwrap(), b"world");

        // the player edits options.txt (initial: kept) and tampers with a mod (enforce: fixed)
        std::fs::write(game.join("options.txt"), b"my options").unwrap();
        std::fs::write(game.join("mods/b.jar"), b"tampered").unwrap();
        let r = apply(&dirs, &game, &v1, &groups, &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.placed, 1);
        assert_eq!(std::fs::read(game.join("options.txt")).unwrap(), b"my options");
        assert_eq!(std::fs::read(game.join("mods/b.jar")).unwrap(), b"mod-b");

        // v2: a.jar updated, b.jar dropped
        let v2 = parse_client_manifest(
            &manifest_json(&[entry("mods/a.jar", b"mod-a v2", ""), entry("options.txt", b"options default", r#","sync":"initial""#)].join(",")),
            &base,
        )
        .unwrap();
        let r = apply(&dirs, &game, &v2, &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(game.join("mods/a.jar")).unwrap(), b"mod-a v2");
        assert!(!game.join("mods/b.jar").exists());
        assert!(r.removed.contains(&"mods/b.jar".to_owned()));
        assert_eq!(r.changes.updated.len(), 1);
        assert_eq!(r.changes.removed.len(), 1);
        // older copies are kept under .dot/replaced
        assert!(walk(&game.join(".dot/replaced")) >= 2);
    }

    #[test]
    fn a_stopped_or_unreadable_sync_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        std::fs::create_dir_all(site.join("objects")).unwrap();
        let pack = b"from the pack";
        std::fs::write(site.join("objects").join(hex::encode(Sha256::digest(pack))), pack).unwrap();
        let base = Location::File(site.join("client.json"));
        let dirs = DataDirs::at(tmp.path().join("data"));
        let game = tmp.path().join("game");
        let m = parse_client_manifest(&manifest_json(&entry("config/a.txt", pack, r#","sync":"update""#)), &base).unwrap();
        let run = |stop: bool| apply(&dirs, &game, &m, &HashSet::new(), &|_, _| {}, &AtomicBool::new(stop));
        assert!(matches!(run(true), Err(SyncError::Cancelled)));
        assert!(!game.join("config/a.txt").exists());
        run(false).unwrap();
        std::fs::write(game.join("config/a.txt"), b"the player's").unwrap();

        // nothing to fetch: still stops when asked, and the record is not written again
        let record = game.join(".dot/sync-state.json");
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(&record).unwrap().set_modified(old).unwrap();
        assert!(matches!(run(true), Err(SyncError::Cancelled)));
        run(false).unwrap();
        assert_eq!(std::fs::metadata(&record).unwrap().modified().unwrap(), old);

        // a record that cannot be read is not "nothing placed yet": the player's settings stay
        std::fs::remove_file(&record).unwrap();
        std::fs::create_dir(&record).unwrap();
        assert!(matches!(run(false), Err(SyncError::Io(_))));
        assert_eq!(std::fs::read(game.join("config/a.txt")).unwrap(), b"the player's");
    }

    /// `DL_TIME_DIR=<folder> cargo test -p dl-core --release times_hashing -- --ignored --nocapture`
    #[test]
    #[ignore = "measures a real folder"]
    fn times_hashing() {
        let root = PathBuf::from(std::env::var("DL_TIME_DIR").unwrap());
        let (mut files, mut stack) = (Vec::new(), vec![root]);
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.file_type().unwrap().is_dir() { stack.push(e.path()) } else { files.push(e.path()) }
            }
        }
        for round in 0..2 {
            let t = std::time::Instant::now();
            let one = files.iter().filter_map(|f| hash_any(f)).count();
            let single = t.elapsed();
            let t = std::time::Instant::now();
            let many = crate::parallel::map(&files, |f| hash_any(f)).into_iter().flatten().count();
            println!("round {round}: {one} files one by one {single:?}, {many} on threads {:?}", t.elapsed());
        }
    }

    #[test]
    fn reports_versions_and_keeps_three_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        std::fs::create_dir_all(site.join("objects")).unwrap();
        let base = Location::File(site.join("client.json"));
        let dirs = DataDirs::at(tmp.path().join("data"));
        let game = tmp.path().join("game");
        let manifest = |n: u32| {
            let bytes = format!("sodium {n}").into_bytes();
            std::fs::write(site.join("objects").join(hex::encode(Sha256::digest(&bytes))), &bytes).unwrap();
            let extra = format!(r#","meta":{{"name":"Sodium","version":"0.6.{n}"}},"origin":{{"provider":"modrinth","projectId":"AANobbMI"}}"#);
            parse_client_manifest(&manifest_json(&entry(&format!("mods/sodium-0.6.{n}.jar"), &bytes, &extra)), &base).unwrap()
        };
        let sync = |m: &ClientManifest| apply(&dirs, &game, m, &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert!(sync(&manifest(0)).changes.first);
        // a new file name for the same project is an update, not add + remove
        let r = sync(&manifest(1));
        assert!(r.changes.added.is_empty() && r.changes.removed.is_empty());
        assert_eq!(
            r.changes.updated,
            vec![Change {
                path: "mods/sodium-0.6.1.jar".into(),
                name: "Sodium".into(),
                from: Some("0.6.0".into()),
                to: Some("0.6.1".into())
            }]
        );
        assert_eq!(last_changes(&game).unwrap().changes, r.changes);
        // nothing changed: nothing reported, the saved changes stay
        assert!(sync(&manifest(1)).changes.is_empty());
        assert_eq!(last_changes(&game).unwrap().changes.updated.len(), 1);
        for n in 2..7 {
            sync(&manifest(n));
        }
        let kept = std::fs::read_dir(game.join(".dot/replaced")).unwrap().count();
        assert_eq!(kept, KEEP_REPLACED);
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            for (name, data) in files {
                w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn unpacks_archives_and_keeps_them_exact() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        std::fs::create_dir_all(site.join("objects")).unwrap();
        let put = |bytes: &[u8]| {
            std::fs::write(site.join("objects").join(hex::encode(Sha256::digest(bytes))), bytes).unwrap();
        };
        let v1 = zip_of(&[("a.json", b"1"), ("sub/b.json", b"2")]);
        let v2 = zip_of(&[("a.json", b"1b")]);
        put(&v1);
        put(&v2);
        let base = Location::File(site.join("client.json"));
        let dirs = DataDirs::at(tmp.path().join("data"));
        let game = tmp.path().join("game");
        let m = |zip: &[u8]| parse_client_manifest(&manifest_json(&entry("config/pack", zip, r#","type":"archive""#)), &base).unwrap();
        apply(&dirs, &game, &m(&v1), &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(game.join("config/pack/sub/b.json")).unwrap(), b"2");
        // unchanged: nothing to do
        let r = apply(&dirs, &game, &m(&v1), &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!((r.placed, r.kept), (0, 1));
        // new ZIP: the folder becomes exactly the new contents, the old one is kept aside
        apply(&dirs, &game, &m(&v2), &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(game.join("config/pack/a.json")).unwrap(), b"1b");
        assert!(!game.join("config/pack/sub").exists());
        // zip slip and links are refused before anything changes
        let evil = zip_of(&[("../escape.txt", b"x")]);
        assert!(check_zip(&evil, MAX_UNPACKED_BYTES).is_err());
        assert!(check_zip(&v1, 1).is_err());
    }

    fn walk(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .map(|it| it.flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { 1 }).sum())
            .unwrap_or(0)
    }

    /// A modpack ZIP at its own address: files are taken from it, settings follow `update` (C-9)
    /// Applies a real client manifest, downloads included, and applies it again:
    /// `DOT_MANIFEST=<client-….json> DOT_OUT=<empty folder> cargo test -p dl-core real_manifest -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn applies_a_real_manifest() {
        let file = std::path::PathBuf::from(std::env::var("DOT_MANIFEST").expect("DOT_MANIFEST"));
        let out = std::path::PathBuf::from(std::env::var("DOT_OUT").expect("DOT_OUT"));
        let m = parse_client_manifest(&std::fs::read(&file).unwrap(), &Location::File(file.clone())).unwrap();
        let (dirs, game) = (DataDirs::at(out.join("data")), out.join("game"));
        let run = || {
            let start = std::time::Instant::now();
            let r = apply(&dirs, &game, &m, &HashSet::new(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
            println!("placed {} removed {} changes {:?} in {:?}", r.placed, r.removed.len(), r.changes.added.len(), start.elapsed());
            r
        };
        assert_eq!(run().placed, m.files.len());
        assert_eq!(run().placed, 0);
    }

    #[test]
    fn takes_modpack_files_from_the_original_archive() {
        use std::io::Write as _;
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        std::fs::create_dir_all(&site).unwrap();
        let pack = |name: &str, files: &[(&str, &[u8])]| {
            let mut out = std::io::Cursor::new(Vec::new());
            let mut zip = zip::ZipWriter::new(&mut out);
            for (n, b) in files {
                zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(b).unwrap();
            }
            zip.finish().unwrap();
            let bytes = out.into_inner();
            std::fs::write(site.join(name), &bytes).unwrap();
            format!(
                r#"{{"id":"pack","size":{},"hashes":{{"sha256":"{}"}},"sources":[{{"url":"{name}"}}]}}"#,
                bytes.len(),
                hex::encode(Sha256::digest(&bytes))
            )
        };
        let from_pack = |path: &str, bytes: &[u8], sync: &str| {
            format!(
                r#"{{"path":"{path}","size":{},"hashes":{{"sha256":"{}"}},"sync":"{sync}","meta":{{"name":"Pack files","version":"1"}},"sources":[{{"archive":"pack","entry":"overrides/{path}"}}]}}"#,
                bytes.len(),
                hex::encode(Sha256::digest(bytes))
            )
        };
        let base = Location::File(site.join("client.json"));
        let manifest = |archive: &str, files: &str| {
            let text = String::from_utf8(manifest_json(files)).unwrap().replacen("\"files\"", &format!("\"archives\":[{archive}],\"files\""), 1);
            parse_client_manifest(text.as_bytes(), &base)
        };
        let dirs = DataDirs::at(tmp.path().join("data"));
        let game = tmp.path().join("game");
        let run = |m: &ClientManifest| apply(&dirs, &game, m, &HashSet::new(), &|_, _| {}, &AtomicBool::new(false));

        let v1 = pack("v1.mrpack", &[("overrides/config/a.toml", b"a=1"), ("overrides/config/b.toml", b"b=1"), ("overrides/resourcepacks/r.zip", b"rp")]);
        let files = [from_pack("config/a.toml", b"a=1", "update"), from_pack("config/b.toml", b"b=1", "update"), from_pack("resourcepacks/r.zip", b"rp", "enforce")].join(",");
        let m1 = manifest(&v1, &files).unwrap();
        assert_eq!(run(&m1).unwrap().placed, 3);
        assert_eq!(std::fs::read(game.join("config/a.toml")).unwrap(), b"a=1");
        // the game rewrites its settings: they stay; a damaged pack file is put back
        std::fs::write(game.join("config/a.toml"), b"a=mine").unwrap();
        std::fs::write(game.join("config/b.toml"), b"b=mine").unwrap();
        std::fs::write(game.join("resourcepacks/r.zip"), b"xx").unwrap();
        assert_eq!(run(&m1).unwrap().placed, 1);
        assert_eq!(std::fs::read(game.join("config/a.toml")).unwrap(), b"a=mine");
        assert_eq!(std::fs::read(game.join("resourcepacks/r.zip")).unwrap(), b"rp");
        // the pack changes one of them: only that one is replaced, the old one is kept aside
        let v2 = pack("v2.mrpack", &[("overrides/config/a.toml", b"a=2"), ("overrides/config/b.toml", b"b=1")]);
        let m2 = manifest(&v2, &[from_pack("config/a.toml", b"a=2", "update"), from_pack("config/b.toml", b"b=1", "update")].join(",")).unwrap();
        let r = run(&m2).unwrap();
        assert_eq!((r.placed, r.removed.clone()), (1, vec!["resourcepacks/r.zip".to_owned()]));
        assert_eq!(r.changes.updated.len(), 1);
        assert_eq!(std::fs::read(game.join("config/a.toml")).unwrap(), b"a=2");
        assert_eq!(std::fs::read(game.join("config/b.toml")).unwrap(), b"b=mine");
        // refused: an entry that is not what the manifest says, a missing entry, an unknown archive
        std::fs::remove_file(game.join("config/a.toml")).unwrap();
        let wrong = manifest(&v2, &from_pack("config/a.toml", b"a=9", "update")).unwrap();
        assert!(matches!(run(&wrong), Err(SyncError::Download { .. })));
        assert!(!game.join("config/a.toml").exists());
        let missing = manifest(&v2, &from_pack("config/none.toml", b"a=2", "update")).unwrap();
        assert!(run(&missing).is_err());
        assert!(manifest(&v2.replace("\"id\":\"pack\"", "\"id\":\"other\""), &from_pack("config/a.toml", b"a=2", "update")).is_err());
        assert!(manifest(&v2, &from_pack("config/a.toml", b"a=2", "update").replace("overrides/", "../")).is_err());
    }
}
