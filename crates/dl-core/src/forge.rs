//! NeoForge and Forge for servers whose client manifest asks for them.
//!
//! Both are installed by their official installer (`--installClient`) into the shared game folder,
//! run once with the game's own Java runtime. The installer jar comes from the loader's official
//! Maven and is checked against the `.sha1` file next to it; the installer checks what it
//! downloads and builds, and the launcher checks every library again against the SHA-1 in the
//! version file it leaves (`versions/<id>/<id>.json`, which inherits from vanilla). That file is
//! then merged into the vanilla version JSON like Fabric's profile. Forge is supported from
//! Minecraft 1.17 (the first versions whose installers leave a plain launch profile).

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::game::{self, Download, GameDirs, GameError, GameResult, LoaderKind};

const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/";
const NEOFORGE_VERSIONS: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/";
const FORGE_PROMOTIONS: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const MOJANG_LIBRARIES: &str = "libraries.minecraft.net";
/// The installers download the game and libraries themselves; a slow line can take a while
const INSTALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);

fn unexpected(what: &str) -> GameError {
    GameError::Unexpected(what.to_owned())
}

fn safe_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
}

/// Numbers of a dotted version (`21.1.268-beta` → [21, 1, 268]); `None` when a part is not a number
fn numbers(v: &str) -> Option<Vec<u64>> {
    v.split(['-', '+']).next()?.split('.').map(|p| p.parse().ok()).collect()
}

/// A plain release version of the game (`1.21.1`, `26.3`)
fn is_release(game: &str) -> bool {
    numbers(game).is_some() && !game.contains(['-', '+'])
}

// ---------- versions ----------

/// The NeoForge version prefix of a game version: `1.21.1` → `21.1.`, `1.21` → `21.0.`,
/// `26.3` → `26.3.0.`, `26.3.1` → `26.3.1.`
pub fn neoforge_prefix(game: &str) -> Option<String> {
    if !is_release(game) {
        return None;
    }
    let parts: Vec<&str> = game.split('.').collect();
    match parts.as_slice() {
        ["1", minor] => Some(format!("{minor}.0.")),
        ["1", minor, patch] => Some(format!("{minor}.{patch}.")),
        [year, drop] => Some(format!("{year}.{drop}.0.")),
        [year, drop, hotfix] => Some(format!("{year}.{drop}.{hotfix}.")),
        _ => None,
    }
}

/// The game version of a NeoForge version (`21.1.268` → `1.21.1`, `26.3.0.119` → `26.3`)
pub fn neoforge_game(version: &str) -> Option<String> {
    match numbers(version)?.as_slice() {
        // before 2026: <minor>.<patch>.<build>
        [minor, patch, _] if (20..25).contains(minor) => {
            Some(if *patch == 0 { format!("1.{minor}") } else { format!("1.{minor}.{patch}") })
        }
        // from 26.1: <year>.<drop>.<hotfix>.<build>
        [year, drop, hotfix, _] if *year >= 25 => {
            Some(if *hotfix == 0 { format!("{year}.{drop}") } else { format!("{year}.{drop}.{hotfix}") })
        }
        _ => None,
    }
}

/// The newest NeoForge release for a game version; a beta only when there is no release yet
pub fn pick_neoforge(list: &Value, game: &str) -> Option<String> {
    let prefix = neoforge_prefix(game)?;
    let candidates = list["versions"].as_array()?.iter().filter_map(Value::as_str).filter(|v| {
        safe_version(v)
            && !v.contains("alpha")
            && !v.contains("snapshot")
            && !v.contains('+')
            && v.starts_with(&prefix)
            && neoforge_game(v).as_deref() == Some(game)
    });
    // (release?, numbers) — releases win, then the highest number
    candidates.max_by_key(|v| (!v.contains('-'), numbers(v).unwrap_or_default())).map(str::to_owned)
}

/// Forge's recommended version for a game version, else its latest
pub fn pick_forge(promotions: &Value, game: &str) -> Option<String> {
    let promos = &promotions["promos"];
    [format!("{game}-recommended"), format!("{game}-latest")]
        .iter()
        .find_map(|k| promos[k].as_str())
        .filter(|v| safe_version(v))
        .map(str::to_owned)
}

/// Forge from Minecraft 1.17; every NeoForge version (they start at 1.20.2)
pub fn supported(kind: LoaderKind, game: &str) -> bool {
    match kind {
        LoaderKind::Forge => match numbers(game).as_deref() {
            Some([1, minor, ..]) => *minor >= 17,
            Some([year, ..]) => *year >= 25,
            _ => false,
        },
        _ => is_release(game),
    }
}

/// The loader version to install: the manifest's, else the recommended one (network)
pub fn resolve(kind: LoaderKind, game: &str, wanted: Option<&str>) -> GameResult<String> {
    if !is_release(game) || !supported(kind, game) {
        return Err(GameError::UnknownVersion(format!("{} for {game}", kind.label())));
    }
    if let Some(v) = wanted.map(str::trim).filter(|v| !v.is_empty()) {
        // Forge versions are sometimes written with the game version in front (`26.3-66.1.9`)
        let v = v.strip_prefix(&format!("{game}-")).unwrap_or(v);
        return if safe_version(v) { Ok(v.to_owned()) } else { Err(unexpected("loader version")) };
    }
    let picked = match kind {
        LoaderKind::NeoForge => pick_neoforge(&game::fetch_json(NEOFORGE_VERSIONS)?, game),
        LoaderKind::Forge => pick_forge(&game::fetch_json(FORGE_PROMOTIONS)?, game),
        LoaderKind::Fabric => None,
    };
    picked.ok_or_else(|| GameError::UnknownVersion(format!("{} for {game}", kind.label())))
}

/// The id of the version the installer leaves (`neoforge-26.3.0.119`, `26.3-forge-66.1.9`)
pub fn version_id(kind: LoaderKind, game: &str, loader: &str) -> String {
    match kind {
        LoaderKind::Forge => format!("{game}-forge-{loader}"),
        _ => format!("neoforge-{loader}"),
    }
}

/// The official installer's address
pub fn installer_url(kind: LoaderKind, game: &str, loader: &str) -> String {
    match kind {
        LoaderKind::Forge => {
            format!("{FORGE_MAVEN}net/minecraftforge/forge/{game}-{loader}/forge-{game}-{loader}-installer.jar")
        }
        _ => format!("{NEOFORGE_MAVEN}net/neoforged/neoforge/{loader}/neoforge-{loader}-installer.jar"),
    }
}

// ---------- the version file ----------

fn library_hosts(kind: LoaderKind) -> [&'static str; 2] {
    match kind {
        LoaderKind::Forge => ["maven.minecraftforge.net", MOJANG_LIBRARIES],
        _ => ["maven.neoforged.net", MOJANG_LIBRARIES],
    }
}

/// The loader's libraries, checked: a safe path, a SHA-1 and size, and either an address on the
/// loader's Maven (or Mojang's) or no address at all — a file the installer built, which must be
/// on disk already with that hash.
pub fn libraries(dirs: &GameDirs, kind: LoaderKind, profile: &Value) -> GameResult<Vec<Value>> {
    let hosts = library_hosts(kind);
    let mut out = Vec::new();
    for lib in profile["libraries"].as_array().ok_or_else(|| unexpected("loader libraries"))? {
        let name = lib["name"].as_str().ok_or_else(|| unexpected("loader library"))?;
        let artifact = &lib["downloads"]["artifact"];
        let rel = artifact["path"].as_str().ok_or_else(|| unexpected("loader library path"))?;
        if rel.is_empty() || rel.starts_with('/') || rel.split(['/', '\\']).any(|p| p == ".." || p.is_empty()) {
            return Err(unexpected("loader library path"));
        }
        let sha1 = artifact["sha1"].as_str().filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let (Some(sha1), Some(size)) = (sha1, artifact["size"].as_u64()) else {
            return Err(GameError::Unexpected(format!("no checksum for {name}")));
        };
        let url = artifact["url"].as_str().unwrap_or("");
        if url.is_empty() {
            let built = Download {
                url: String::new(),
                path: dirs.libraries().join(rel),
                sha1: sha1.to_ascii_lowercase(),
                size,
                executable: false,
            };
            if !game::is_present(&built) {
                return Err(GameError::Unexpected(format!("{name} is missing; install the loader again")));
            }
        } else {
            let host = url.strip_prefix("https://").and_then(|r| r.split('/').next());
            if !host.is_some_and(|h| hosts.contains(&h)) {
                return Err(GameError::Unexpected(format!("{} library from another host: {url}", kind.label())));
            }
        }
        out.push(lib.clone());
    }
    Ok(out)
}

/// The installed version file, if it is there, inherits from `game` and its built files are intact
fn installed(dirs: &GameDirs, kind: LoaderKind, game: &str, id: &str) -> Option<Value> {
    let path = dirs.version_dir(id).join(format!("{id}.json"));
    let profile: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (profile["id"].as_str() == Some(id) && profile["inheritsFrom"].as_str() == Some(game))
        .then_some(())
        .and_then(|()| libraries(dirs, kind, &profile).ok())
        .map(|_| profile)
}

// ---------- install ----------

/// The console `java` next to the runtime's `javaw` (Windows), so the installer's output is kept
fn console_java(java: &Path) -> PathBuf {
    let console = java.with_file_name(if cfg!(windows) { "java.exe" } else { "java" });
    if console.is_file() { console } else { java.to_owned() }
}

/// Makes sure the loader is installed and returns its version file (`inheritsFrom` = `game`).
/// Runs the official installer only when it is not installed yet; `installing(name)` is called
/// right before.
pub fn install(
    dirs: &GameDirs,
    java: &Path,
    kind: LoaderKind,
    game: &str,
    wanted: Option<&str>,
    installing: &(dyn Fn(&str) + Sync),
    cancel: &AtomicBool,
) -> GameResult<Value> {
    let loader = resolve(kind, game, wanted)?;
    let id = version_id(kind, game, &loader);
    if let Some(profile) = installed(dirs, kind, game, &id) {
        return Ok(profile);
    }
    installing(kind.label());

    // the installer, checked against the official checksum
    let url = installer_url(kind, game, &loader);
    let sha1 = game::fetch_text(&format!("{url}.sha1"))?.trim().to_ascii_lowercase();
    if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(unexpected("installer checksum"));
    }
    let file = url.rsplit('/').next().unwrap_or("installer.jar").to_owned();
    let installer =
        Download { url: url.clone(), path: dirs.loaders().join(&file), sha1, size: game::content_length(&url)?, executable: false };
    game::download_all(std::slice::from_ref(&installer), &|_, _| {}, cancel)?;

    run_installer(dirs, java, kind, &installer.path, &id, cancel)?;
    installed(dirs, kind, game, &id)
        .ok_or_else(|| GameError::LoaderInstall(kind.label().to_owned(), format!("{id}.json was not written")))
}

fn run_installer(
    dirs: &GameDirs,
    java: &Path,
    kind: LoaderKind,
    installer: &Path,
    id: &str,
    cancel: &AtomicBool,
) -> GameResult<()> {
    let io = |action: &'static str, path: &Path| {
        let path = path.display().to_string();
        move |e: std::io::Error| GameError::Io { action, path, message: e.to_string() }
    };
    let root = dirs.root();
    // The installers refuse a folder without the official launcher's profile file; it only
    // matters to them, so it lives for the run only. The installer's own log goes to `work`.
    let profiles = root.join("launcher_profiles.json");
    let work = dirs.loaders().join("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(io("create folder", &work))?;
    std::fs::write(&profiles, br#"{"profiles":{}}"#).map_err(io("write", &profiles))?;
    let log_path = dirs.loaders().join(format!("{id}-install.log"));
    let log = std::fs::File::create(&log_path).map_err(io("write", &log_path))?;
    let log_err = log.try_clone().map_err(io("write", &log_path))?;

    let mut command = Command::new(console_java(java));
    command
        .arg("-jar")
        .arg(installer)
        .arg("--installClient")
        .arg(root)
        .current_dir(&work)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window pops up next to the launcher
        command.creation_flags(0x0800_0000);
    }
    let result = (|| {
        let mut child = command.spawn().map_err(|e| GameError::LoaderInstall(kind.label().to_owned(), e.to_string()))?;
        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait().map_err(|e| GameError::LoaderInstall(kind.label().to_owned(), e.to_string()))? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(GameError::LoaderInstall(
                        kind.label().to_owned(),
                        format!("exit code {} (log: {})", status.code().unwrap_or(-1), log_path.display()),
                    ))
                };
            }
            let timed_out = started.elapsed() > INSTALL_TIMEOUT;
            if cancel.load(Ordering::Relaxed) || timed_out {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if timed_out {
                    GameError::LoaderInstall(kind.label().to_owned(), "timed out".into())
                } else {
                    GameError::Cancelled
                });
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    })();
    let _ = std::fs::remove_file(&profiles);
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataDirs;
    use serde_json::json;

    #[test]
    fn neoforge_versions_follow_the_game() {
        assert_eq!(neoforge_prefix("1.21.1").as_deref(), Some("21.1."));
        assert_eq!(neoforge_prefix("1.21").as_deref(), Some("21.0."));
        assert_eq!(neoforge_prefix("26.3").as_deref(), Some("26.3.0."));
        assert_eq!(neoforge_prefix("26.3.1").as_deref(), Some("26.3.1."));
        assert!(neoforge_prefix("26.3-rc1").is_none());
        assert_eq!(neoforge_game("21.1.268").as_deref(), Some("1.21.1"));
        assert_eq!(neoforge_game("21.0.167").as_deref(), Some("1.21"));
        assert_eq!(neoforge_game("26.3.0.119").as_deref(), Some("26.3"));
        assert_eq!(neoforge_game("26.3.1.4").as_deref(), Some("26.3.1"));
        assert!(neoforge_game("0.25w14craftmine.3-beta").is_none());

        let list = json!({"versions": ["21.1.1", "21.1.268", "21.10.5", "26.3.0.118", "26.3.0.119",
            "26.3.0.120-beta", "26.3.1.1-beta", "26.3.0.121+snapshot", "0.25w14craftmine.3-beta"]});
        assert_eq!(pick_neoforge(&list, "1.21.1").as_deref(), Some("21.1.268"));
        assert_eq!(pick_neoforge(&list, "26.3").as_deref(), Some("26.3.0.119"));
        // only betas yet: take the newest beta
        assert_eq!(pick_neoforge(&list, "26.3.1").as_deref(), Some("26.3.1.1-beta"));
        assert!(pick_neoforge(&list, "1.20.1").is_none());
    }

    #[test]
    fn forge_promotions_and_support() {
        let promos = json!({"promos": {"26.3-latest": "66.1.10", "26.3-recommended": "66.1.9", "1.21-latest": "51.0.33"}});
        assert_eq!(pick_forge(&promos, "26.3").as_deref(), Some("66.1.9"));
        assert_eq!(pick_forge(&promos, "1.21").as_deref(), Some("51.0.33"));
        assert!(pick_forge(&promos, "1.20").is_none());
        assert!(supported(LoaderKind::Forge, "1.17.1") && supported(LoaderKind::Forge, "26.3"));
        assert!(!supported(LoaderKind::Forge, "1.16.5") && !supported(LoaderKind::Forge, "1.7.10"));
        assert!(matches!(resolve(LoaderKind::Forge, "1.16.5", Some("36.2.39")), Err(GameError::UnknownVersion(_))));
        // the version from the manifest is used as is (with or without the game in front)
        assert_eq!(resolve(LoaderKind::Forge, "26.3", Some("26.3-66.1.9")).unwrap(), "66.1.9");
        assert_eq!(resolve(LoaderKind::NeoForge, "26.3", Some(" 26.3.0.119 ")).unwrap(), "26.3.0.119");
        assert!(resolve(LoaderKind::NeoForge, "26.3", Some("../x")).is_err());
    }

    #[test]
    fn ids_and_installer_addresses() {
        assert_eq!(version_id(LoaderKind::NeoForge, "26.3", "26.3.0.119"), "neoforge-26.3.0.119");
        assert_eq!(version_id(LoaderKind::Forge, "26.3", "66.1.9"), "26.3-forge-66.1.9");
        assert_eq!(
            installer_url(LoaderKind::NeoForge, "26.3", "26.3.0.119"),
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/26.3.0.119/neoforge-26.3.0.119-installer.jar"
        );
        assert_eq!(
            installer_url(LoaderKind::Forge, "26.3", "66.1.9"),
            "https://maven.minecraftforge.net/net/minecraftforge/forge/26.3-66.1.9/forge-26.3-66.1.9-installer.jar"
        );
    }

    #[test]
    fn libraries_are_checked() {
        let tmp = std::env::temp_dir().join(format!("dl-forge-libs-{}", std::process::id()));
        let dirs = GameDirs::new(&DataDirs::at(&tmp));
        let sha = "0".repeat(40);
        let lib = |path: &str, url: &str| {
            json!({"name": "a:b:1", "downloads": {"artifact": {"path": path, "url": url, "sha1": sha, "size": 1}}})
        };
        let ok = json!({"libraries": [lib("a/b/1/b-1.jar", "https://maven.neoforged.net/releases/a/b/1/b-1.jar"),
                                      lib("c/d/1/d-1.jar", "https://libraries.minecraft.net/c/d/1/d-1.jar")]});
        assert_eq!(libraries(&dirs, LoaderKind::NeoForge, &ok).unwrap().len(), 2);
        // Forge's Maven is not NeoForge's
        let other = json!({"libraries": [lib("a/b/1/b-1.jar", "https://maven.minecraftforge.net/a/b/1/b-1.jar")]});
        assert!(libraries(&dirs, LoaderKind::NeoForge, &other).is_err());
        assert!(libraries(&dirs, LoaderKind::Forge, &other).is_ok());
        let evil = json!({"libraries": [lib("../x.jar", "https://maven.neoforged.net/x.jar")]});
        assert!(libraries(&dirs, LoaderKind::NeoForge, &evil).is_err());
        let plain = json!({"libraries": [lib("a/b/1/b-1.jar", "http://maven.neoforged.net/a.jar")]});
        assert!(libraries(&dirs, LoaderKind::NeoForge, &plain).is_err());
        // a file the installer builds has no address and must already be there with its hash
        let built = json!({"libraries": [lib("a/b/1/b-1-client.jar", "")]});
        assert!(libraries(&dirs, LoaderKind::Forge, &built).is_err());
        let path = dirs.libraries().join("a/b/1/b-1-client.jar");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        let mut real = built.clone();
        real["libraries"][0]["downloads"]["artifact"]["sha1"] = json!("11f6ad8ec52a2984abaafd7c3b516503785c2072");
        assert!(libraries(&dirs, LoaderKind::Forge, &real).is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
