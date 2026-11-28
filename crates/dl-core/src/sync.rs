//! Client manifest files (L3): mods, configs and packs a server asks for, applied to the server's
//! game folder. Rules: Doteuu Core MANIFEST_V1 §2.4–§4 and §6.
//!
//! - Every path is checked before anything changes; one bad path rejects the whole manifest.
//! - Files come from their `sources` in order and must match the size and every listed hash
//!   (`sha256`/`sha512`). Downloads are cached by hash.
//! - `enforce` files are kept identical; `initial` files are only placed when missing.
//! - Files the launcher placed earlier and the manifest dropped, files in `managedDirectories` the
//!   manifest does not list, and files of switched-off optional groups are **moved** to
//!   `.dot/removed/<time>/`, never deleted. Protected paths are never touched.
//! - The launcher's own record of what it placed is `.dot/sync-state.json` in the game folder.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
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
pub const DEFAULT_PROTECTED: [&str; 5] = ["saves", "screenshots", "logs", "crash-reports", "servers.dat"];
/// The launcher's own folder inside the game folder
const DOT_DIR: &str = ".dot";
/// Largest single file the launcher downloads for a server
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Largest total an archive may unpack to when the manifest gives no `unpackedSize` (§3.2)
const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// How the state file marks an archive folder
const ARCHIVE_MARK: &str = "archive:";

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
}

/// One file of the manifest
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub reference: Reference,
    pub sync: SyncPolicy,
    pub group: Option<String>,
    /// Display name (`meta.name`), when given
    pub name: Option<String>,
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
    /// (`fabric`, version) — version may be absent (latest stable)
    pub loader: Option<(String, Option<String>)>,
    pub files: Vec<ManifestFile>,
    pub optional_groups: Vec<OptionalGroup>,
    pub managed: Vec<String>,
    pub protected: Vec<String>,
}

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// MANIFEST_V1 §2.4. `allow_wildcards` for protected-path patterns (§2.5).
pub fn check_path(path: &str, allow_wildcards: bool) -> Result<(), String> {
    if path.is_empty() || path.len() > 1024 {
        return Err(format!("bad path length: {path:?}"));
    }
    if path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return Err(format!("bad path: {path:?}"));
    }
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.len() > 255 {
            return Err(format!("bad path segment in {path:?}"));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!("segment ends with a space or dot in {path:?}"));
        }
        let bad = |c: char| c.is_control() || "\"<>|".contains(c) || (!allow_wildcards && "*?".contains(c));
        if seg.chars().any(bad) || (allow_wildcards && seg.contains('?')) {
            return Err(format!("bad character in {path:?}"));
        }
        let stem = seg.split('.').next().unwrap_or("").to_ascii_lowercase();
        if RESERVED.contains(&stem.as_str()) {
            return Err(format!("reserved name in {path:?}"));
        }
    }
    Ok(())
}

/// Does `pattern` (§2.5: `*`, `**`, folder name = whole folder) cover `path`? Case-insensitive.
pub fn pattern_matches(pattern: &str, path: &str) -> bool {
    fn segs(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => segs(&p[1..], s) || (!s.is_empty() && segs(p, &s[1..])),
            (Some(pp), Some(ss)) => glob(pp, ss) && segs(&p[1..], &s[1..]),
            _ => false,
        }
    }
    fn glob(p: &str, s: &str) -> bool {
        match p.split_once('*') {
            None => p == s,
            Some((head, tail)) => {
                s.starts_with(head) && (0..=s.len() - head.len()).any(|i| s.is_char_boundary(head.len() + i) && glob(tail, &s[head.len() + i..]))
            }
        }
    }
    let pattern = pattern.to_lowercase();
    let path = path.to_lowercase();
    let p: Vec<&str> = pattern.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    // A plain folder name covers everything under it
    segs(&p, &s) || (!pattern.contains('*') && path.starts_with(&format!("{pattern}/")))
}

fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str, SyncError> {
    v[key].as_str().ok_or_else(|| invalid(format!("{key} is missing")))
}

fn hex_ok(v: Option<&str>, len: usize) -> bool {
    v.is_none_or(|h| h.len() == len && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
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
            if kind != "fabric" {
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
        for s in f["sources"].as_array().into_iter().flatten() {
            if let Some(url) = s["url"].as_str() {
                locations.push(resolve_reference_url(base, url).map_err(|e| invalid(format!("{path}: {e}")))?);
            }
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
            sync,
            group,
            name: f["meta"]["name"].as_str().map(str::to_owned),
            archive,
            unpacked_size: f["unpackedSize"].as_u64(),
        });
    }
    // A path must not be a folder of another path (mods/a.jar and mods/a.jar/b)
    for a in &seen {
        if seen.iter().any(|b| b.starts_with(&format!("{a}/"))) {
            return Err(invalid(format!("{a} is both a file and a folder")));
        }
    }
    Ok(ClientManifest {
        id: str_field(&doc, "id")?.to_owned(),
        version: str_field(&doc, "version")?.to_owned(),
        minecraft_version,
        loader,
        files,
        optional_groups: groups,
        managed,
        protected,
    })
}

/// What the launcher placed last time (§4.2)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SyncState {
    /// path → hash of what was placed (sha256 or sha512 hex)
    files: BTreeMap<String, String>,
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
    let previous: SyncState = std::fs::read(&state_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let removed_dir = dot.join("removed").join(stamp.to_string());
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
    for f in &wanted {
        let target = game_dir.join(&f.path);
        let ok = if f.archive {
            // a folder: the record says which ZIP was unpacked there
            let unpacked = previous.files.get(&f.path).map(String::as_str) == Some(&format!("{ARCHIVE_MARK}{}", wanted_hash(&f.reference)));
            target.is_dir() && (f.sync == SyncPolicy::Initial || unpacked)
        } else {
            match f.sync {
                SyncPolicy::Initial => target.is_file(),
                SyncPolicy::Enforce => file_hash(&target, &f.reference).as_deref() == Some(&wanted_hash(&f.reference)),
            }
        };
        if ok {
            report.kept += 1;
        } else {
            todo.push(*f);
        }
    }

    // 2. fetch (verified, cached by hash) before changing anything
    let mut fetched: Vec<(&ManifestFile, Vec<u8>)> = Vec::new();
    progress(0, todo.len());
    for (i, f) in todo.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        let bytes = assets::fetch_verified(dirs, &f.reference, MAX_FILE_BYTES)
            .map_err(|e| SyncError::Download { path: f.path.clone(), message: e.to_string() })?;
        fetched.push((f, bytes));
        progress(i + 1, todo.len());
    }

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
        let was_enforce = manifest.files.iter().find(|f| f.path.eq_ignore_ascii_case(path)).is_none_or(|f| f.sync == SyncPolicy::Enforce);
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
        let to = removed_dir.join(rel);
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
        if let Some((_, bytes)) = fetched.iter().find(|(x, _)| x.path == f.path)
            && f.archive
        {
            // check everything first, then replace the folder as a whole
            let limit = f.unpacked_size.unwrap_or(MAX_UNPACKED_BYTES).min(MAX_UNPACKED_BYTES);
            check_zip(bytes, limit).map_err(|m| invalid(format!("{}: {m}", f.path)))?;
            if target.exists() {
                let aside = removed_dir.join(&f.path);
                if let Some(parent) = aside.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
                }
                std::fs::rename(&target, &aside).map_err(|e| io(e, &target))?;
            }
            extract_zip(bytes, &target)?;
            report.placed += 1;
        } else if let Some((_, bytes)) = fetched.iter().find(|(x, _)| x.path == f.path) {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
            }
            // an older version the player had is kept aside, never overwritten silently
            if target.is_file() {
                let aside = removed_dir.join(&f.path);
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
        if f.sync == SyncPolicy::Enforce {
            let mark = if f.archive { ARCHIVE_MARK } else { "" };
            state.files.insert(f.path.clone(), format!("{mark}{}", wanted_hash(&f.reference)));
        }
    }

    // 5. record
    std::fs::create_dir_all(&dot).map_err(|e| io(e, &dot))?;
    let text = serde_json::to_vec_pretty(&state).expect("state serializes");
    std::fs::write(&state_path, text).map_err(|e| io(e, &state_path))?;
    Ok(report)
}

/// §3.2: every entry path passes §2.4, no links, total size within `limit`
fn check_zip(bytes: &[u8], limit: u64) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a ZIP ({e})"))?;
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let full = entry.name().map_err(|e| e.to_string())?.into_owned();
        if entry.is_symlink() {
            return Err(format!("link entry {full}"));
        }
        let name = full.trim_end_matches('/');
        if name.is_empty() {
            continue;
        }
        check_path(name, false)?;
        total = total.saturating_add(entry.size());
        if total > limit {
            return Err("unpacks to more than allowed".into());
        }
    }
    Ok(())
}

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

fn host_of(location: &Location) -> Option<String> {
    match location {
        Location::Remote(url) => url.host_str().map(str::to_ascii_lowercase),
        Location::File(_) => None,
    }
}

/// Download hosts in the manifest other than the manifest's own host and the hosts the player
/// already allowed for this server (MANIFEST_V1 §2.8: ask before using a host for the first time).
pub fn unknown_hosts(game_dir: &Path, manifest: &ClientManifest, manifest_location: &Location) -> Vec<String> {
    let own = host_of(manifest_location);
    let trusted = trusted_hosts(game_dir);
    let mut out: Vec<String> = manifest
        .files
        .iter()
        .flat_map(|f| std::iter::once(&f.reference.location).chain(&f.reference.mirrors))
        .filter_map(host_of)
        .filter(|h| Some(h) != own.as_ref() && !trusted.contains(h))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn trusted_hosts(game_dir: &Path) -> HashSet<String> {
    std::fs::read(game_dir.join(DOT_DIR).join("trusted-hosts.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Remembers hosts the player allowed for this server
pub fn trust_hosts(game_dir: &Path, hosts: &[String]) -> Result<(), SyncError> {
    let mut all = trusted_hosts(game_dir);
    all.extend(hosts.iter().map(|h| h.to_ascii_lowercase()));
    let dot = game_dir.join(DOT_DIR);
    std::fs::create_dir_all(&dot).map_err(|e| io(e, &dot))?;
    let mut list: Vec<&String> = all.iter().collect();
    list.sort();
    let path = dot.join("trusted-hosts.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&list).expect("hosts serialize")).map_err(|e| io(e, &path))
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
        // nothing is deleted: moved files are kept under .dot/removed
        let kept: usize = walk(&game.join(".dot/removed"));
        assert!(kept >= 3);
    }

    #[test]
    fn asks_about_new_hosts_once() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let base = Location::Remote(url::Url::parse("https://files.example.com/net/client.json").unwrap());
        let sha = "a".repeat(64);
        let m = parse_client_manifest(
            &manifest_json(&[
                format!(r#"{{"path":"mods/a.jar","size":1,"hashes":{{"sha256":"{sha}"}},"sources":[{{"url":"https://cdn.modrinth.com/a.jar"}},{{"url":"objects/a"}}]}}"#),
                format!(r#"{{"path":"mods/b.jar","size":1,"hashes":{{"sha256":"{sha}"}},"sources":[{{"url":"https://CDN.modrinth.com/b.jar"}},{{"url":"https://github.com/x/b.jar"}}]}}"#),
            ]
            .join(",")),
            &base,
        )
        .unwrap();
        assert_eq!(unknown_hosts(&game, &m, &base), ["cdn.modrinth.com", "github.com"]);
        trust_hosts(&game, &["cdn.modrinth.com".into()]).unwrap();
        assert_eq!(unknown_hosts(&game, &m, &base), ["github.com"]);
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
}
