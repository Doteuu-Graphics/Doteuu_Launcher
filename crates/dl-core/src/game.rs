//! Minecraft: Java Edition install and launch (L2).
//!
//! Everything comes from Mojang's official endpoints and is checked against the SHA-1 Mojang
//! publishes: version list → version JSON → client jar, libraries (filtered by the version's OS
//! rules), asset index and objects, logging config, and Mojang's own Java runtime for the
//! version's `javaVersion.component`. Files are shared between servers under `game/`; each server
//! gets its own game directory under `instances/<server id>/`.
//!
//! Launching needs a signed-in Minecraft session ([`crate::auth::McSession`]); there is no way
//! to start the game without one (Mojang's AppID review condition).

use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde_json::Value;
use sha1::{Digest, Sha1};

use crate::DataDirs;

const VERSION_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RUNTIME_INDEX: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const ASSET_HOST: &str = "https://resources.download.minecraft.net";
/// Hosts game files may come from (anything else in Mojang's JSON is refused)
const OFFICIAL_HOSTS: [&str; 10] = [
    // Fabric's official meta service and Maven (L3, only when a server asks for Fabric)
    "meta.fabricmc.net",
    "maven.fabricmc.net",
    // NeoForge's and Forge's official Mavens (installers, libraries and version lists)
    "maven.neoforged.net",
    "maven.minecraftforge.net",
    "files.minecraftforge.net",
    "piston-meta.mojang.com",
    "piston-data.mojang.com",
    "launchermeta.mojang.com",
    "libraries.minecraft.net",
    "resources.download.minecraft.net",
];
const DOWNLOAD_THREADS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GameError {
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected data from Mojang: {0}")]
    Unexpected(String),
    #[error("Minecraft {0} is not in Mojang's version list")]
    UnknownVersion(String),
    #[error("{0} does not match the official checksum")]
    Checksum(String),
    #[error("no Java runtime for this platform")]
    NoRuntime,
    #[error("cancelled")]
    Cancelled,
    #[error("the {0} installer failed: {1}")]
    LoaderInstall(String, String),
    #[error("{action} {path}: {message}")]
    Io { action: &'static str, path: String, message: String },
}

pub type GameResult<T> = Result<T, GameError>;

fn io<'a>(action: &'static str, path: &'a Path) -> impl FnOnce(std::io::Error) -> GameError + use<'a> {
    move |e| GameError::Io { action, path: path.display().to_string(), message: e.to_string() }
}

fn unexpected(what: &str) -> GameError {
    GameError::Unexpected(what.to_owned())
}

/// Folders of the shared game files
#[derive(Debug, Clone)]
pub struct GameDirs {
    root: PathBuf,
    instances: PathBuf,
}

impl GameDirs {
    pub fn new(dirs: &DataDirs) -> Self {
        Self { root: dirs.root().join("game"), instances: dirs.root().join("instances") }
    }
    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.root.join("versions").join(id)
    }
    pub fn libraries(&self) -> PathBuf {
        self.root.join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }
    pub fn runtimes(&self) -> PathBuf {
        self.root.join("runtimes")
    }
    pub fn natives(&self, id: &str) -> PathBuf {
        self.root.join("natives").join(id)
    }
    /// The shared game folder itself (the mod loader installers write into it)
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Mod loader installers and their logs
    pub fn loaders(&self) -> PathBuf {
        self.root.join("loaders")
    }
    /// The game directory of one server (saves, options, logs, later mods)
    pub fn instance(&self, server_id: &str) -> PathBuf {
        self.instances.join(server_id)
    }
}

// ---------- platform and rules ----------

/// Mojang's OS name for rules: `windows`, `osx`, `linux`
pub fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "osx",
        _ => "linux",
    }
}

/// Features the launcher turns on for argument rules
#[derive(Debug, Clone, Default)]
pub struct Features {
    pub quick_play_multiplayer: bool,
}

/// Mojang rule semantics: no rules → allowed; otherwise the last matching rule decides,
/// starting from "disallowed".
pub fn rules_allow(rules: Option<&Value>, features: &Features) -> bool {
    let Some(rules) = rules.and_then(Value::as_array) else { return true };
    let mut allowed = false;
    for rule in rules {
        let mut applies = true;
        if let Some(os) = rule.get("os") {
            if let Some(name) = os["name"].as_str() {
                applies &= name == os_name();
            }
            if let Some(arch) = os["arch"].as_str() {
                // "x86" means a 32-bit JVM; launchers here are 64-bit only
                applies &= arch != "x86" && std::env::consts::ARCH.contains(arch);
            }
        }
        if let Some(wanted) = rule.get("features").and_then(Value::as_object) {
            for (name, value) in wanted {
                let on = match name.as_str() {
                    "is_quick_play_multiplayer" => features.quick_play_multiplayer,
                    _ => false,
                };
                applies &= value.as_bool() == Some(on);
            }
        }
        if applies {
            allowed = rule["action"].as_str() == Some("allow");
        }
    }
    allowed
}

// ---------- downloads ----------

/// One file to have on disk with a known SHA-1
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    pub path: PathBuf,
    pub sha1: String,
    pub size: u64,
    pub executable: bool,
}

fn is_official(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| OFFICIAL_HOSTS.contains(&host))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(3)
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(crate::brand::USER_AGENT)
        .build()
        .into()
}

fn sha1_file(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}

/// Already on disk with the right size and hash?
pub fn is_present(d: &Download) -> bool {
    std::fs::metadata(&d.path).is_ok_and(|m| m.len() == d.size) && sha1_file(&d.path).as_deref() == Some(d.sha1.as_str())
}

fn fetch_one(agent: &ureq::Agent, d: &Download, done: &AtomicU64) -> GameResult<()> {
    if !is_official(&d.url) {
        return Err(GameError::Unexpected(format!("not an official address: {}", d.url)));
    }
    if let Some(parent) = d.path.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    // `name.ext.part`, never `name.part`: files that differ only by extension (jvm.dll / jvm.lib)
    // are downloaded at the same time and must not share a temporary file
    let mut part = d.path.clone().into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut response = agent.get(&d.url).call().map_err(|e| GameError::Network(e.to_string()))?;
    let mut reader = response.body_mut().with_config().limit(d.size + 1).reader();
    let mut file = std::fs::File::create(&part).map_err(io("write", &part))?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| GameError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        std::io::Write::write_all(&mut file, &buf[..n]).map_err(io("write", &part))?;
        got += n as u64;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    drop(file);
    if got != d.size || hex::encode(hasher.finalize()) != d.sha1 {
        let _ = std::fs::remove_file(&part);
        return Err(GameError::Checksum(d.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())));
    }
    std::fs::rename(&part, &d.path).map_err(io("replace", &d.path))?;
    #[cfg(unix)]
    if d.executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d.path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

/// Brings every file up to date, `DOWNLOAD_THREADS` at a time. `progress(done, total)` in bytes.
pub fn download_all(items: &[Download], progress: &(dyn Fn(u64, u64) + Sync), cancel: &AtomicBool) -> GameResult<()> {
    let mut seen = std::collections::HashSet::new();
    let listed: Vec<&Download> = items.iter().filter(|d| seen.insert(d.path.clone())).collect();
    // thousands of files to hash: on a few threads
    let present = crate::parallel::map(&listed, |d| cancel.load(Ordering::Relaxed) || is_present(d));
    let missing: Vec<&Download> = listed.into_iter().zip(present).filter(|(_, ok)| !ok).map(|(d, _)| d).collect();
    let total: u64 = missing.iter().map(|d| d.size).sum();
    let done = AtomicU64::new(0);
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<GameError>> = Mutex::new(None);
    let agent = agent();
    progress(0, total);
    std::thread::scope(|scope| {
        for _ in 0..DOWNLOAD_THREADS.min(missing.len().max(1)) {
            scope.spawn(|| {
                loop {
                    if cancel.load(Ordering::Relaxed) || failed.lock().expect("failed").is_some() {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(d) = missing.get(i) else { return };
                    // One retry for a flaky connection
                    let result = fetch_one(&agent, d, &done).or_else(|_| fetch_one(&agent, d, &done));
                    if let Err(e) = result {
                        *failed.lock().expect("failed") = Some(e);
                        return;
                    }
                }
            });
        }
        // Progress while the workers run
        while next.load(Ordering::Relaxed) < missing.len() + DOWNLOAD_THREADS
            && failed.lock().expect("failed").is_none()
            && !cancel.load(Ordering::Relaxed)
            && done.load(Ordering::Relaxed) < total
        {
            progress(done.load(Ordering::Relaxed).min(total), total);
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    if let Some(e) = failed.into_inner().expect("failed") {
        return Err(e);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(GameError::Cancelled);
    }
    progress(total, total);
    Ok(())
}

/// A small JSON document pinned by SHA-1, cached at `path`
fn fetch_json_pinned(url: &str, sha1: &str, size: u64, path: &Path) -> GameResult<Value> {
    let d = Download { url: url.to_owned(), path: path.to_owned(), sha1: sha1.to_owned(), size, executable: false };
    if !is_present(&d) {
        fetch_one(&agent(), &d, &AtomicU64::new(0))?;
    }
    let bytes = std::fs::read(path).map_err(io("read", path))?;
    serde_json::from_slice(&bytes).map_err(|_| unexpected("JSON"))
}

pub(crate) fn fetch_json(url: &str) -> GameResult<Value> {
    if !is_official(url) {
        return Err(GameError::Unexpected(format!("not an official address: {url}")));
    }
    let mut response = agent().get(url).call().map_err(|e| GameError::Network(e.to_string()))?;
    let text = response
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| GameError::Network(e.to_string()))?;
    serde_json::from_str(&text).map_err(|_| unexpected("JSON"))
}

/// A small text file (checksum files)
pub(crate) fn fetch_text(url: &str) -> GameResult<String> {
    if !is_official(url) {
        return Err(GameError::Unexpected(format!("not an official address: {url}")));
    }
    let mut response = agent().get(url).call().map_err(|e| GameError::Network(e.to_string()))?;
    response.body_mut().with_config().limit(4096).read_to_string().map_err(|e| GameError::Network(e.to_string()))
}

/// Size of a file from its `Content-Length`
pub(crate) fn content_length(url: &str) -> GameResult<u64> {
    if !is_official(url) {
        return Err(GameError::Unexpected(format!("not an official address: {url}")));
    }
    let response = agent().head(url).call().map_err(|e| GameError::Network(e.to_string()))?;
    response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| unexpected("file size"))
}

// ---------- version, libraries, assets ----------

fn file_ref(v: &Value, what: &str) -> GameResult<(String, String, u64)> {
    let url = v["url"].as_str().ok_or_else(|| unexpected(what))?;
    let sha1 = v["sha1"].as_str().filter(|h| h.len() == 40).ok_or_else(|| unexpected(what))?;
    let size = v["size"].as_u64().ok_or_else(|| unexpected(what))?;
    Ok((url.to_owned(), sha1.to_ascii_lowercase(), size))
}

/// The version JSON (from Mojang's list, checked, cached)
pub fn version_json(dirs: &GameDirs, id: &str) -> GameResult<Value> {
    let list = fetch_json(VERSION_MANIFEST)?;
    let entry = list["versions"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["id"].as_str() == Some(id)))
        .ok_or_else(|| GameError::UnknownVersion(id.to_owned()))?;
    let url = entry["url"].as_str().ok_or_else(|| unexpected("version list"))?;
    let sha1 = entry["sha1"].as_str().ok_or_else(|| unexpected("version list"))?;
    // The list gives no size for version JSONs; allow up to 2 MiB
    let path = dirs.version_dir(id).join(format!("{id}.json"));
    if sha1_file(&path).as_deref() == Some(sha1) {
        let bytes = std::fs::read(&path).map_err(io("read", &path))?;
        return serde_json::from_slice(&bytes).map_err(|_| unexpected("version JSON"));
    }
    if !is_official(url) {
        return Err(GameError::Unexpected(format!("not an official address: {url}")));
    }
    let raw = {
        let mut r = agent().get(url).call().map_err(|e| GameError::Network(e.to_string()))?;
        r.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec().map_err(|e| GameError::Network(e.to_string()))?
    };
    if hex::encode(Sha1::digest(&raw)) != sha1 {
        return Err(GameError::Checksum(format!("{id}.json")));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    std::fs::write(&path, &raw).map_err(io("write", &path))?;
    serde_json::from_slice(&raw).map_err(|_| unexpected("version JSON"))
}

/// What a version needs on disk and on the class path
#[derive(Debug, Clone)]
pub struct GamePlan {
    pub id: String,
    pub downloads: Vec<Download>,
    pub classpath: Vec<PathBuf>,
    pub asset_index: Download,
    pub asset_index_id: String,
    pub logging: Option<(String, PathBuf)>,
    pub java_component: String,
    pub java_major: u64,
}

/// Turns a version JSON into the files to fetch and the class path
pub fn plan(dirs: &GameDirs, version: &Value) -> GameResult<GamePlan> {
    let id = version["id"].as_str().ok_or_else(|| unexpected("version id"))?.to_owned();
    let features = Features::default();
    let mut downloads = Vec::new();
    let mut classpath = Vec::new();
    for lib in version["libraries"].as_array().ok_or_else(|| unexpected("libraries"))? {
        if !rules_allow(lib.get("rules"), &features) {
            continue;
        }
        let Some(artifact) = lib["downloads"].get("artifact") else { continue };
        let rel = artifact["path"].as_str().ok_or_else(|| unexpected("library path"))?;
        if rel.split('/').any(|p| p == ".." || p.is_empty()) {
            return Err(unexpected("library path"));
        }
        let (url, sha1, size) = file_ref(artifact, "library")?;
        let path = dirs.libraries().join(rel);
        classpath.push(path.clone());
        downloads.push(Download { url, path, sha1, size, executable: false });
    }
    let (url, sha1, size) = file_ref(&version["downloads"]["client"], "client")?;
    let client = dirs.version_dir(&id).join(format!("{id}.jar"));
    classpath.push(client.clone());
    downloads.push(Download { url, path: client, sha1, size, executable: false });

    let index = &version["assetIndex"];
    let asset_index_id = index["id"].as_str().ok_or_else(|| unexpected("asset index"))?.to_owned();
    let (url, sha1, size) = file_ref(index, "asset index")?;
    let asset_index = Download {
        url,
        path: dirs.assets().join("indexes").join(format!("{asset_index_id}.json")),
        sha1,
        size,
        executable: false,
    };

    let logging = match version["logging"].get("client") {
        Some(log) => {
            let file = &log["file"];
            let name = file["id"].as_str().filter(|n| !n.contains(['/', '\\'])).ok_or_else(|| unexpected("logging"))?;
            let (url, sha1, size) = file_ref(file, "logging")?;
            let path = dirs.assets().join("log_configs").join(name);
            downloads.push(Download { url, path: path.clone(), sha1, size, executable: false });
            let argument = log["argument"].as_str().unwrap_or("-Dlog4j.configurationFile=${path}").to_owned();
            Some((argument, path))
        }
        None => None,
    };
    let java = &version["javaVersion"];
    Ok(GamePlan {
        id,
        downloads,
        classpath,
        asset_index,
        asset_index_id,
        logging,
        java_component: java["component"].as_str().unwrap_or("jre-legacy").to_owned(),
        java_major: java["majorVersion"].as_u64().unwrap_or(8),
    })
}

/// Objects listed in an asset index
pub fn asset_downloads(dirs: &GameDirs, index: &Value) -> GameResult<Vec<Download>> {
    let objects = index["objects"].as_object().ok_or_else(|| unexpected("asset index"))?;
    let mut out = Vec::with_capacity(objects.len());
    let mut seen = std::collections::HashSet::new();
    for obj in objects.values() {
        let hash = obj["hash"].as_str().filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let (Some(hash), Some(size)) = (hash, obj["size"].as_u64()) else { return Err(unexpected("asset")) };
        if !seen.insert(hash.to_owned()) {
            continue;
        }
        out.push(Download {
            url: format!("{ASSET_HOST}/{}/{hash}", &hash[..2]),
            path: dirs.assets().join("objects").join(&hash[..2]).join(hash),
            sha1: hash.to_ascii_lowercase(),
            size,
            executable: false,
        });
    }
    Ok(out)
}

// ---------- Mojang Java runtime ----------

/// Mojang's platform key for the runtime index
pub fn runtime_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "aarch64") => Some("windows-arm64"),
        ("macos", "x86_64") => Some("mac-os"),
        ("macos", "aarch64") => Some("mac-os-arm64"),
        ("linux", "x86_64") => Some("linux"),
        _ => None,
    }
}

/// Files of a runtime component, and the path of its `java` executable
pub fn runtime_plan(dirs: &GameDirs, component: &str) -> GameResult<(Vec<Download>, PathBuf)> {
    if !component.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(unexpected("runtime component"));
    }
    let platform = runtime_platform().ok_or(GameError::NoRuntime)?;
    let index = fetch_json(RUNTIME_INDEX)?;
    let entry = index[platform][component]
        .as_array()
        .and_then(|a| a.first())
        .ok_or(GameError::NoRuntime)?;
    let (url, sha1, size) = file_ref(&entry["manifest"], "runtime")?;
    let home = dirs.runtimes().join(component);
    let manifest = fetch_json_pinned(&url, &sha1, size, &dirs.runtimes().join(format!("{component}.json")))?;
    let files = manifest["files"].as_object().ok_or_else(|| unexpected("runtime files"))?;
    let mut downloads = Vec::new();
    for (rel, file) in files {
        if rel.split('/').any(|p| p == ".." || p.is_empty()) || rel.starts_with('/') {
            return Err(unexpected("runtime path"));
        }
        // Folders are made as needed; links (macOS bundles) are not needed to run java
        if file["type"] == "file" {
            let (url, sha1, size) = file_ref(&file["downloads"]["raw"], "runtime file")?;
            downloads.push(Download {
                url,
                path: home.join(rel),
                sha1,
                size,
                executable: file["executable"].as_bool().unwrap_or(false),
            });
        }
    }
    let exe = if cfg!(windows) { "bin/javaw.exe" } else { "bin/java" };
    let java = if cfg!(target_os = "macos") { home.join("jre.bundle/Contents/Home").join(exe) } else { home.join(exe) };
    Ok((downloads, java))
}

// ---------- mod loaders ----------

/// Mod loaders a client manifest may ask for (MANIFEST_V1 §5.1; Quilt is not supported yet)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderKind {
    Fabric,
    NeoForge,
    Forge,
}

impl LoaderKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fabric" => Some(Self::Fabric),
            "neoforge" => Some(Self::NeoForge),
            "forge" => Some(Self::Forge),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::NeoForge => "neoforge",
            Self::Forge => "forge",
        }
    }
    /// The name players see
    pub fn label(self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::NeoForge => "NeoForge",
            Self::Forge => "Forge",
        }
    }
}

/// The loader a server asks for; `version: None` picks the recommended one
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loader<'a> {
    pub kind: LoaderKind,
    pub version: Option<&'a str>,
}

/// `group:artifact[:classifier]` — the identity used to drop duplicates
fn library_key(name: &str) -> String {
    let p: Vec<&str> = name.split(':').collect();
    match p.len() {
        n if n >= 4 => format!("{}:{}:{}", p[0], p[1], p[3]),
        n if n >= 2 => format!("{}:{}", p[0], p[1]),
        _ => name.to_owned(),
    }
}

/// The vanilla version JSON with a loader's profile (`inheritsFrom` = vanilla) merged in: the
/// loader's libraries first (they win over the same artifact in vanilla), its main class, vanilla's
/// arguments plus the loader's. The id stays vanilla's, so the client jar and `${version_name}`
/// keep pointing at the vanilla jar like the official launcher's inherited versions.
pub fn merge_loader(vanilla: &Value, profile: &Value, loader_libraries: Vec<Value>, tag: &str) -> GameResult<Value> {
    let main = profile["mainClass"].as_str().ok_or_else(|| unexpected("loader main class"))?;
    let mut merged = vanilla.clone();
    let keys: std::collections::HashSet<String> =
        loader_libraries.iter().filter_map(|l| l["name"].as_str()).map(library_key).collect();
    let mut libs = loader_libraries;
    for lib in vanilla["libraries"].as_array().ok_or_else(|| unexpected("libraries"))? {
        if !lib["name"].as_str().is_some_and(|n| keys.contains(&library_key(n))) {
            libs.push(lib.clone());
        }
    }
    merged["libraries"] = Value::Array(libs);
    merged["mainClass"] = Value::String(main.to_owned());
    for kind in ["jvm", "game"] {
        let mut list = vanilla["arguments"][kind].as_array().cloned().unwrap_or_default();
        list.extend(profile["arguments"][kind].as_array().cloned().unwrap_or_default());
        merged["arguments"][kind] = Value::Array(list);
    }
    merged["dotLoader"] = serde_json::json!({ tag: profile["id"] });
    Ok(merged)
}

// ---------- prepare ----------

/// Everything needed to launch one version
#[derive(Debug, Clone)]
pub struct Prepared {
    pub version: Value,
    pub plan: GamePlan,
    pub java: PathBuf,
}

/// Downloads and checks every file a version needs (game, libraries, assets, Java runtime).
/// `progress(done, total)` counts bytes still to download; it starts at (0, 0) while checking.
/// `loader`: the mod loader the server asks for. NeoForge and Forge run their official installer
/// once (with the game's Java runtime); `installing(name)` is called right before that.
pub fn prepare(
    dirs: &GameDirs,
    id: &str,
    loader: Option<Loader<'_>>,
    server_id: &str,
    progress: &(dyn Fn(u64, u64) + Sync),
    installing: &(dyn Fn(&str) + Sync),
    cancel: &AtomicBool,
) -> GameResult<Prepared> {
    progress(0, 0);
    let mut version = version_json(dirs, id)?;
    match loader {
        None => {}
        Some(Loader { kind: LoaderKind::Fabric, version: v }) => {
            let profile = crate::fabric::profile(id, v)?;
            let libraries = crate::fabric::libraries(&profile)?;
            version = crate::fabric::merge(&version, &profile, libraries)?;
        }
        Some(Loader { kind, version: v }) => {
            // The installer needs a Java runtime and the vanilla client: get them first
            let vanilla = plan(dirs, &version)?;
            let (runtime, java) = runtime_plan(dirs, &vanilla.java_component)?;
            let mut first = vanilla.downloads.clone();
            first.extend(runtime);
            download_all(&first, progress, cancel)?;
            progress(0, 0);
            let profile = crate::forge::install(dirs, &java, kind, id, v, installing, cancel)?;
            let libraries = crate::forge::libraries(dirs, kind, &profile)?;
            version = merge_loader(&version, &profile, libraries, kind.as_str())?;
        }
    }
    let plan = plan(dirs, &version)?;
    let (runtime, java) = runtime_plan(dirs, &plan.java_component)?;
    download_all(std::slice::from_ref(&plan.asset_index), &|_, _| {}, cancel)?;
    let index_path = &plan.asset_index.path;
    let index: Value = serde_json::from_slice(&std::fs::read(index_path).map_err(io("read", index_path))?)
        .map_err(|_| unexpected("asset index"))?;
    let mut all = plan.downloads.clone();
    all.extend(runtime);
    all.extend(asset_downloads(dirs, &index)?);
    download_all(&all, progress, cancel)?;
    for dir in [dirs.natives(&plan.id), dirs.instance(server_id)] {
        std::fs::create_dir_all(&dir).map_err(io("create folder", &dir))?;
    }
    if !java.is_file() {
        return Err(unexpected("java executable missing from the runtime"));
    }
    Ok(Prepared { version, plan, java })
}

// ---------- launch ----------

/// Who plays and where to connect
#[derive(Debug, Clone)]
pub struct LaunchInput<'a> {
    pub java: &'a Path,
    pub version: &'a Value,
    pub plan: &'a GamePlan,
    pub dirs: &'a GameDirs,
    pub server_id: &'a str,
    pub player_name: &'a str,
    pub uuid: &'a str,
    pub access_token: &'a str,
    pub xuid: Option<&'a str>,
    pub client_id: &'a str,
    pub memory_mb: u32,
    /// `host:port` to join right away (quick play)
    pub join: Option<&'a str>,
}

/// Expands `${name}` placeholders
fn expand(text: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else { break };
        let key = &rest[start + 2..start + end];
        out.push_str(vars.get(key).map_or("", String::as_str));
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out
}

fn collect_args(list: &Value, features: &Features, vars: &HashMap<&str, String>, out: &mut Vec<String>) {
    for arg in list.as_array().into_iter().flatten() {
        match arg {
            Value::String(s) => out.push(expand(s, vars)),
            Value::Object(o) => {
                if !rules_allow(o.get("rules"), features) {
                    continue;
                }
                match &o["value"] {
                    Value::String(s) => out.push(expand(s, vars)),
                    Value::Array(items) => out.extend(items.iter().filter_map(Value::as_str).map(|s| expand(s, vars))),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// The command line: (program, arguments, working directory)
pub fn launch_command(input: &LaunchInput<'_>) -> (PathBuf, Vec<String>, PathBuf) {
    let game_dir = input.dirs.instance(input.server_id);
    let sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = input.plan.classpath.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(sep);
    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("auth_player_name", input.player_name.to_owned());
    vars.insert("version_name", input.plan.id.clone());
    vars.insert("game_directory", game_dir.display().to_string());
    vars.insert("assets_root", input.dirs.assets().display().to_string());
    vars.insert("assets_index_name", input.plan.asset_index_id.clone());
    vars.insert("auth_uuid", input.uuid.to_owned());
    vars.insert("auth_access_token", input.access_token.to_owned());
    vars.insert("clientid", input.client_id.to_owned());
    vars.insert("auth_xuid", input.xuid.unwrap_or("0").to_owned());
    vars.insert("user_type", "msa".to_owned());
    vars.insert("version_type", input.version["type"].as_str().unwrap_or("release").to_owned());
    vars.insert("natives_directory", input.dirs.natives(&input.plan.id).display().to_string());
    vars.insert("launcher_name", "dot-launcher".to_owned());
    vars.insert("launcher_version", env!("CARGO_PKG_VERSION").to_owned());
    vars.insert("classpath", classpath);
    vars.insert("classpath_separator", sep.to_owned());
    vars.insert("library_directory", input.dirs.libraries().display().to_string());
    vars.insert("quickPlayMultiplayer", input.join.unwrap_or_default().to_owned());
    let features = Features { quick_play_multiplayer: input.join.is_some() };

    let mut args = vec![format!("-Xmx{}M", input.memory_mb), "-Xms512M".to_owned()];
    collect_args(&input.version["arguments"]["jvm"], &features, &vars, &mut args);
    if let Some((argument, path)) = &input.plan.logging {
        let mut v = vars.clone();
        v.insert("path", path.display().to_string());
        args.push(expand(argument, &v));
    }
    args.push(input.version["mainClass"].as_str().unwrap_or("net.minecraft.client.main.Main").to_owned());
    collect_args(&input.version["arguments"]["game"], &features, &vars, &mut args);
    (input.java.to_owned(), args, game_dir)
}

/// The Minecraft version a server's client manifest asks for (MANIFEST_V1 §6)
pub fn client_manifest_version(bytes: &[u8]) -> GameResult<String> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|_| unexpected("client manifest"))?;
    if doc["format"].as_str() != Some("dot.client-manifest") || doc["minecraft"]["edition"].as_str() != Some("java") {
        return Err(unexpected("client manifest"));
    }
    doc["minecraft"]["version"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+ ".contains(&b)))
        .map(str::to_owned)
        .ok_or_else(|| unexpected("client manifest version"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rules() {
        let f = Features::default();
        assert!(rules_allow(None, &f));
        let only_here = json!([{"action": "allow", "os": {"name": os_name()}}]);
        assert!(rules_allow(Some(&only_here), &f));
        let elsewhere = json!([{"action": "allow", "os": {"name": "not-this-os"}}]);
        assert!(!rules_allow(Some(&elsewhere), &f));
        let all_but_here = json!([{"action": "allow"}, {"action": "disallow", "os": {"name": os_name()}}]);
        assert!(!rules_allow(Some(&all_but_here), &f));
        let x86 = json!([{"action": "allow", "os": {"arch": "x86"}}]);
        assert!(!rules_allow(Some(&x86), &f));
        let quick = json!([{"action": "allow", "features": {"is_quick_play_multiplayer": true}}]);
        assert!(!rules_allow(Some(&quick), &f));
        assert!(rules_allow(Some(&quick), &Features { quick_play_multiplayer: true }));
        let demo = json!([{"action": "allow", "features": {"is_demo_user": true}}]);
        assert!(!rules_allow(Some(&demo), &Features { quick_play_multiplayer: true }));
    }

    fn version() -> Value {
        let sha = "0".repeat(40);
        json!({
            "id": "26.3", "type": "release", "mainClass": "net.minecraft.client.main.Main",
            "javaVersion": {"component": "java-runtime-epsilon", "majorVersion": 25},
            "assetIndex": {"id": "34", "sha1": sha, "size": 10, "url": "https://piston-meta.mojang.com/x/34.json"},
            "downloads": {"client": {"sha1": sha, "size": 5, "url": "https://piston-data.mojang.com/x/client.jar"}},
            "logging": {"client": {"argument": "-Dlog4j.configurationFile=${path}", "file": {"id": "client.xml", "sha1": sha, "size": 1, "url": "https://piston-data.mojang.com/x/client.xml"}}},
            "libraries": [
                {"name": "a:b:1", "downloads": {"artifact": {"path": "a/b/1/b-1.jar", "sha1": sha, "size": 1, "url": "https://libraries.minecraft.net/a/b/1/b-1.jar"}}},
                {"name": "a:n:1:natives-other", "downloads": {"artifact": {"path": "a/n/1/n.jar", "sha1": sha, "size": 1, "url": "https://libraries.minecraft.net/a/n.jar"}}, "rules": [{"action": "allow", "os": {"name": "not-this-os"}}]}
            ],
            "arguments": {
                "jvm": ["-Djava.library.path=${natives_directory}/java", "-cp", "${classpath}",
                        {"rules": [{"action": "allow", "os": {"name": "not-this-os"}}], "value": ["-XstartOnFirstThread"]}],
                "game": ["--username", "${auth_player_name}", "--accessToken", "${auth_access_token}", "--userType", "${user_type}",
                         {"rules": [{"action": "allow", "features": {"is_demo_user": true}}], "value": "--demo"},
                         {"rules": [{"action": "allow", "features": {"is_quick_play_multiplayer": true}}], "value": ["--quickPlayMultiplayer", "${quickPlayMultiplayer}"]}]
            }
        })
    }

    #[test]
    fn plans_files_and_builds_the_command() {
        let dirs = GameDirs::new(&DataDirs::at("/data"));
        let v = version();
        let p = plan(&dirs, &v).unwrap();
        // the other-OS native is skipped; library + client + logging
        assert_eq!(p.downloads.len(), 3);
        assert_eq!(p.classpath.len(), 2);
        assert_eq!(p.java_component, "java-runtime-epsilon");
        let java = PathBuf::from("/java");
        let input = LaunchInput {
            java: &java,
            version: &v,
            plan: &p,
            dirs: &dirs,
            server_id: "dot-survival",
            player_name: "Steve",
            uuid: "uuid",
            access_token: "token",
            xuid: None,
            client_id: "cid",
            memory_mb: 4096,
            join: Some("play.example.com:25565"),
        };
        let (program, args, dir) = launch_command(&input);
        assert_eq!(program, java);
        assert_eq!(dir, dirs.instance("dot-survival"));
        assert_eq!(args[0], "-Xmx4096M");
        assert!(args.iter().any(|a| a.starts_with("-Dlog4j.configurationFile=")));
        assert!(!args.iter().any(|a| a == "-XstartOnFirstThread" || a == "--demo"));
        let joined = args.join(" ");
        assert!(joined.contains("--username Steve"));
        assert!(joined.contains("--userType msa"));
        assert!(joined.contains("--quickPlayMultiplayer play.example.com:25565"));
        let main = args.iter().position(|a| a == "net.minecraft.client.main.Main").unwrap();
        assert!(args.iter().position(|a| a == "-cp").unwrap() < main);
        // without a server to join, no quick play
        let input = LaunchInput { join: None, ..input };
        assert!(!launch_command(&input).1.iter().any(|a| a == "--quickPlayMultiplayer"));
    }

    #[test]
    fn unsafe_paths_and_hosts_are_refused() {
        let dirs = GameDirs::new(&DataDirs::at("/data"));
        let mut v = version();
        v["libraries"][0]["downloads"]["artifact"]["path"] = json!("../evil.jar");
        assert!(plan(&dirs, &v).is_err());
        assert!(is_official("https://libraries.minecraft.net/x"));
        assert!(!is_official("https://libraries.minecraft.net.example.com/x"));
        assert!(!is_official("http://libraries.minecraft.net/x"));
        let index = json!({"objects": {"a": {"hash": "../../../../../../etc/passwd", "size": 1}}});
        assert!(asset_downloads(&dirs, &index).is_err());
    }

    #[test]
    fn asset_objects_are_deduplicated() {
        let dirs = GameDirs::new(&DataDirs::at("/data"));
        let h = "ab".repeat(20);
        let index = json!({"objects": {"x": {"hash": h, "size": 3}, "y": {"hash": h, "size": 3}}});
        let list = asset_downloads(&dirs, &index).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].url, format!("https://resources.download.minecraft.net/ab/{h}"));
    }

    #[test]
    fn reads_the_client_manifest_version() {
        let m = br#"{"format":"dot.client-manifest","minecraft":{"edition":"java","version":"26.3"}}"#;
        assert_eq!(client_manifest_version(m).unwrap(), "26.3");
        assert!(client_manifest_version(br#"{"format":"dot.client-manifest","minecraft":{"edition":"bedrock","version":"1"}}"#).is_err());
        assert!(client_manifest_version(br#"{"format":"x"}"#).is_err());
    }

    /// Real download of a whole version from Mojang (hundreds of MB). Run by hand:
    /// `DL_TEST_GAME_DIR=<empty folder> cargo test -p dl-core prepare_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn prepare_real_version() {
        let root = std::env::var("DL_TEST_GAME_DIR").expect("set DL_TEST_GAME_DIR");
        let dirs = GameDirs::new(&DataDirs::at(&root));
        let started = std::time::Instant::now();
        let last = Mutex::new(0u64);
        // DL_TEST_LOADER=fabric|neoforge|forge (latest recommended loader)
        let kind = std::env::var("DL_TEST_LOADER").ok().and_then(|k| LoaderKind::parse(&k));
        let fabric = kind.map(|kind| Loader { kind, version: None });
        let installing = |name: &str| eprintln!("installing {name}");
        let p = prepare(&dirs, "26.3", fabric, "test-server", &|done, total| {
            let mut l = last.lock().unwrap();
            if done >= *l + 50 * 1024 * 1024 || done == total {
                *l = done;
                eprintln!("{} / {} MiB", done >> 20, total >> 20);
            }
        }, &installing, &AtomicBool::new(false))
        .unwrap();
        eprintln!("prepared {} in {:?}, java {}", p.plan.id, started.elapsed(), p.java.display());
        // javaw has no console; java.exe sits next to it
        let java = if cfg!(windows) { p.java.with_file_name("java.exe") } else { p.java.clone() };
        let out = std::process::Command::new(&java).arg("-version").output().unwrap();
        eprintln!("{}", String::from_utf8_lossy(&out.stderr));
        // second run only checks
        let again = std::time::Instant::now();
        let no_install = |name: &str| panic!("{name} installed twice");
        prepare(&dirs, "26.3", fabric, "test-server", &|_, total| assert_eq!(total, 0), &no_install, &AtomicBool::new(false)).unwrap();
        // the launch command carries the loader's main class when asked
        let (_, args, _) = launch_command(&LaunchInput {
            java: &p.java,
            version: &p.version,
            plan: &p.plan,
            dirs: &dirs,
            server_id: "test-server",
            player_name: "Steve",
            uuid: "0",
            access_token: "0",
            xuid: None,
            client_id: "",
            memory_mb: 2048,
            join: None,
        });
        let main = p.version["mainClass"].as_str().unwrap();
        assert!(args.iter().any(|a| a == main));
        eprintln!("main class: {main}, {} libraries on the class path", p.plan.classpath.len());
        // every class path entry is on disk
        assert!(p.plan.classpath.iter().all(|f| f.is_file()));
        // the installers' temporary files are gone
        assert!(!dirs.root().join("launcher_profiles.json").exists());
        eprintln!("check only: {:?}", again.elapsed());
    }

    #[test]
    fn placeholders() {
        let mut vars = HashMap::new();
        vars.insert("a", "1".to_owned());
        assert_eq!(expand("x${a}y${missing}z", &vars), "x1yz");
        assert_eq!(expand("no vars", &vars), "no vars");
    }
}
