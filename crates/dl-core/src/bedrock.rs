//! Bedrock on Windows (L4, decision D-L3): the launcher never downloads or changes the game. It
//! finds the official Microsoft Store (GDK) install, puts the server into the game's own server
//! list and starts the game through its registered `minecraft:` protocol; the player then picks
//! the server in the Servers tab.
//!
//! Checked on a real GDK install (1.26.65, 2026-12-07):
//! - The package is `Microsoft.MinecraftUWP_<version>_x64__8wekyb3d8bbwe` (the name did not change
//!   with GDK). Its version `1.26.6501.0` is game `1.26.65` hotfix 1.
//! - Game data lives in `%APPDATA%\Minecraft Bedrock\Users\<Xbox user>\games\com.mojang`; shared
//!   packs and worlds in `Users\Shared\games\com.mojang`.
//! - Each Xbox user's `minecraftpe\external_servers.txt` is the Servers tab list: one line per
//!   server, `index:name:host:port:unix seconds`, LF line ends, no BOM.
//! - `MicrosoftGame.config` registers the `minecraft` protocol. No deep link that adds or joins a
//!   server could be confirmed, so the launcher does not rely on one.

use std::{
    io,
    path::{Path, PathBuf},
};

/// Microsoft Store product of Minecraft for Windows (Bedrock)
pub const STORE_PRODUCT: &str = "9NBLGGH2JHXJ";
/// Store page that installs the game
pub const STORE_LINK: &str = "ms-windows-store://pdp/?productid=9NBLGGH2JHXJ";
const PACKAGE_PREFIX: &str = "Microsoft.MinecraftUWP_";
const PACKAGE_SUFFIX: &str = "__8wekyb3d8bbwe";
const LIST_FILE: &str = "external_servers.txt";
/// The list stays small; anything bigger is not the game's file
const MAX_LIST_BYTES: u64 = 256 * 1024;
const MAX_NAME_CHARS: usize = 32;

/// The installed game
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// Game version as players see it, for example `1.26.65`
    pub version: String,
}

/// `Microsoft.MinecraftUWP_1.26.6501.0_x64__8wekyb3d8bbwe` → `1.26.65`
pub fn version_from_package(name: &str) -> Option<String> {
    let rest = name.strip_prefix(PACKAGE_PREFIX)?.strip_suffix(PACKAGE_SUFFIX)?;
    let version = rest.split('_').next()?;
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [major, minor, build, _] = parts[..] else {
        return None;
    };
    Some(format!("{major}.{minor}.{}", build / 100))
}

/// The part of a Bedrock version that has to match for a client to join: `1.26.65`, `1.26.65.1`
/// and `26.65` all become `(26, 65)` (newer version names drop the leading `1.`).
pub fn version_key(version: &str) -> Option<(u32, u32)> {
    let parts: Vec<u32> = version
        .trim()
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    match parts[..] {
        [1, a, b, ..] => Some((a, b)),
        [a, b, ..] if a != 1 => Some((a, b)),
        _ => None,
    }
}

/// Whether the client can join a server of `server` version. Unknown versions are not a mismatch.
pub fn same_version(client: &str, server: &str) -> bool {
    match (version_key(client), version_key(server)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// Whether the client is inside a crossplay range (MANIFEST_V1 §7.6). Missing bounds are open.
pub fn in_range(client: &str, min: Option<&str>, max: Option<&str>) -> bool {
    let Some(c) = version_key(client) else { return true };
    let above = min.and_then(version_key).is_none_or(|m| c >= m);
    let below = max.and_then(version_key).is_none_or(|m| c <= m);
    above && below
}

/// Every Xbox user's `minecraftpe` folder under `%APPDATA%\Minecraft Bedrock` (only folders that
/// already exist: the game makes them the first time someone plays)
pub fn user_folders(bedrock_data: &Path) -> Vec<PathBuf> {
    let Ok(users) = std::fs::read_dir(bedrock_data.join("Users")) else {
        return vec![];
    };
    let mut out: Vec<PathBuf> = users
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|e| e.path().join("games").join("com.mojang").join("minecraftpe"))
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

/// `%APPDATA%\Minecraft Bedrock`
pub fn data_folder() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Minecraft Bedrock"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    Added,
    AlreadyThere,
}

/// Name shown in the Servers tab: no `:` (field separator) or control characters, at most 32 chars
pub fn list_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c == ':' || c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = clean.chars().take(MAX_NAME_CHARS).collect();
    if short.is_empty() { "Server".into() } else { short }
}

/// Adds a server to one user's Servers tab list, unless the same host and port is already there.
/// Lines the launcher does not understand are kept as they are.
pub fn add_server(minecraftpe: &Path, name: &str, host: &str, port: u16, now_secs: u64) -> io::Result<Added> {
    if host.is_empty() || host.contains([':', '\n', '\r', ' ']) {
        // the file has no way to write an IPv6 literal
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "address cannot go into the server list",
        ));
    }
    let file = minecraftpe.join(LIST_FILE);
    let text = match std::fs::metadata(&file) {
        Ok(m) if m.len() > MAX_LIST_BYTES => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "server list is larger than expected",
            ));
        }
        Ok(_) => std::fs::read_to_string(&file)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut next = 1u64;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(':').collect();
        if fields.len() < 5 {
            continue;
        }
        if let Ok(i) = fields[0].parse::<u64>() {
            next = next.max(i + 1);
        }
        let (h, p) = (fields[fields.len() - 3], fields[fields.len() - 2]);
        if h.eq_ignore_ascii_case(host) && p.parse::<u16>().ok() == Some(port) {
            return Ok(Added::AlreadyThere);
        }
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("{next}:{}:{host}:{port}:{now_secs}\n", list_name(name)));
    let tmp = file.with_extension("txt.dot-tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, &file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(Added::Added)
}

#[cfg(windows)]
mod windows {
    use std::{os::windows::process::CommandExt, process::Command};

    use super::*;

    /// No console window flashes up for the helper programs
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const PACKAGES: &str =
        r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

    fn output(program: &str, args: &[&str]) -> Option<String> {
        let out = Command::new(program)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The installed game, from the package list Windows keeps for this user
    pub fn installed() -> Option<Install> {
        let list = output("reg", &["query", PACKAGES])?;
        list.lines()
            .filter_map(|l| l.trim().rsplit('\\').next())
            .filter(|n| n.contains("_x64_") || n.contains("_arm64_"))
            .filter_map(version_from_package)
            .max_by_key(|v| version_key(v))
            .map(|version| Install { version })
    }

    /// Whether the game is open (it reads its server list only when it starts)
    pub fn running() -> bool {
        output(
            "tasklist",
            &["/FI", "IMAGENAME eq Minecraft.Windows.exe", "/NH", "/FO", "CSV"],
        )
        .is_some_and(|o| o.contains("\"Minecraft.Windows.exe\""))
    }

    /// Opens something through its registered protocol (`minecraft:`, the Store link)
    pub fn open(target: &str) -> std::io::Result<()> {
        Command::new("cmd")
            .args(["/C", "start", "", target])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
    }
}

#[cfg(windows)]
pub use windows::{installed, open, running};

#[cfg(not(windows))]
pub fn installed() -> Option<Install> {
    None
}

#[cfg(not(windows))]
pub fn running() -> bool {
    false
}

#[cfg(not(windows))]
pub fn open(_target: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Bedrock runs on Windows only",
    ))
}

/// Starts the game (or brings it to the front)
pub fn launch() -> io::Result<()> {
    open("minecraft:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_package_versions() {
        assert_eq!(
            version_from_package("Microsoft.MinecraftUWP_1.26.6501.0_x64__8wekyb3d8bbwe").as_deref(),
            Some("1.26.65")
        );
        assert_eq!(
            version_from_package("Microsoft.MinecraftUWP_1.21.13001.0_x64__8wekyb3d8bbwe").as_deref(),
            Some("1.21.130")
        );
        assert_eq!(
            version_from_package("Microsoft.MinecraftJavaEdition_1.0.5.0_x64__8wekyb3d8bbwe"),
            None
        );
        assert_eq!(
            version_from_package("Microsoft.MinecraftUWP_1.26_x64__8wekyb3d8bbwe"),
            None
        );
    }

    #[test]
    fn compares_versions() {
        assert_eq!(version_key("1.26.65"), Some((26, 65)));
        assert_eq!(version_key("1.26.66.1"), Some((26, 66)));
        assert_eq!(version_key("26.65"), Some((26, 65)));
        assert_eq!(version_key("v1"), None);
        assert!(same_version("1.26.65", "26.65.1"));
        assert!(!same_version("1.26.65", "1.26.66"));
        assert!(same_version("1.26.65", "?"));
        assert!(in_range("1.26.65", Some("26.40"), Some("26.66")));
        assert!(!in_range("1.26.30", Some("26.40"), Some("26.66")));
        assert!(!in_range("1.26.70", Some("26.40"), Some("26.66")));
        assert!(in_range("1.26.70", Some("26.40"), None));
    }

    #[test]
    fn adds_a_server_once_and_keeps_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let pe = dir.path();
        assert_eq!(
            add_server(pe, "도트: 야생", "play.example.com", 19132, 100).unwrap(),
            Added::Added
        );
        let file = pe.join(LIST_FILE);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "1:도트 야생:play.example.com:19132:100\n"
        );

        std::fs::write(
            &file,
            "3:Old:old.example.com:19132:5\nnot a server line\n7:Other:192.0.2.10:19133:6",
        )
        .unwrap();
        assert_eq!(
            add_server(pe, "Dot", "PLAY.example.com", 19132, 200).unwrap(),
            Added::Added
        );
        assert_eq!(
            add_server(pe, "Dot again", "play.example.com", 19132, 300).unwrap(),
            Added::AlreadyThere
        );
        assert_eq!(
            add_server(pe, "Old", "old.example.com", 19132, 300).unwrap(),
            Added::AlreadyThere
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "3:Old:old.example.com:19132:5\nnot a server line\n7:Other:192.0.2.10:19133:6\n8:Dot:PLAY.example.com:19132:200\n"
        );
        assert!(add_server(pe, "v6", "2001:db8::1", 19132, 1).is_err());
    }

    /// Reads only: the package list and the process list of this PC
    #[test]
    #[ignore = "looks at this PC's Bedrock install"]
    fn looks_at_this_pc() {
        println!("installed: {:?}, running: {}", installed(), running());
        if let Some(d) = data_folder() {
            println!("user folders: {}", user_folders(&d).len());
        }
    }

    #[test]
    fn finds_user_folders_only() {
        let dir = tempfile::tempdir().unwrap();
        let users = dir.path().join("Users");
        for u in ["Shared", "123456789012345678", "42"] {
            std::fs::create_dir_all(users.join(u).join("games/com.mojang/minecraftpe")).unwrap();
        }
        std::fs::create_dir_all(users.join("99")).unwrap();
        let found = user_folders(dir.path());
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.ends_with("games/com.mojang/minecraftpe")));
        assert!(user_folders(&dir.path().join("missing")).is_empty());
        assert_eq!(list_name("  a:b\n c  "), "a b c");
        assert_eq!(list_name(":::"), "Server");
    }
}
