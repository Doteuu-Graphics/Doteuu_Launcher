//! Build-time settings for official builds (guide docs/guides/MICROSOFT_LOGIN_SETUP.md §5.4).
//!
//! `DL_MS_CLIENT_ID` and `DL_DISTRIBUTION_URL` (the server list an official build follows when
//! no `launcher.json` sits beside it) come from the environment (CI secrets) or, for local builds, from the
//! repository's `.env` file, which is never committed. Without it the launcher builds fine and
//! the account screen says sign-in is not configured.

use std::path::Path;

const KEYS: [&str; 4] = ["DL_MS_CLIENT_ID", "DL_DISTRIBUTION_URL", "DL_UPDATE_REPO", "DL_UPDATE_TOKEN"];

fn main() {
    let env_file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env");
    println!("cargo:rerun-if-changed={}", env_file.display());
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        if std::env::var_os(key).is_some() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&env_file) else { continue };
        let value = text.lines().find_map(|line| {
            // Notepad may save UTF-8 with a byte order mark
            let (k, v) = line.trim_start_matches('\u{feff}').trim().split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
        });
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            println!("cargo:rustc-env={key}={value}");
        }
    }
}
