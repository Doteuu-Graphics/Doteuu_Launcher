//! Game option keys (`options.txt`, Core C-5, MANIFEST_V1 §6.6).
//!
//! `options.txt` is `key:value` per line, split at the first colon. The launcher never overwrites
//! it: lines it does not know stay as they are, enforced keys get their value on every sync, initial
//! keys are added only when missing, and new keys go at the end. When the player had no `options.txt`
//! before this sync, the initial keys also win over the file a modpack or the manifest just placed.

use std::{io, path::Path};

/// What a modpack with the "Default Options" mod starts players with
const DEFAULT_OPTIONS: &str = "config/defaultoptions/options.txt";

/// Keys from the manifest, in a stable order
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameOptions {
    pub enforce: Vec<(String, String)>,
    pub initial: Vec<(String, String)>,
}

pub fn valid_key(key: &str) -> bool {
    (1..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub fn valid_value(value: &str) -> bool {
    value.chars().count() <= 1024 && !value.chars().any(char::is_control)
}

/// The merged text. `None` when nothing changes. `fresh`: nothing in `text` is the player's own yet.
pub fn merged(text: &str, options: &GameOptions, fresh: bool) -> Option<String> {
    let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let key_of = |line: &str| line.split_once(':').map(|(k, _)| k.to_owned());
    let mut changed = false;
    let mut set = |lines: &mut Vec<String>, key: &str, value: &str, overwrite: bool| {
        let line = format!("{key}:{value}");
        match lines.iter().position(|l| key_of(l).as_deref() == Some(key)) {
            Some(i) if overwrite && lines[i] != line => {
                lines[i] = line;
                changed = true;
            }
            Some(_) => {}
            None => {
                lines.push(line);
                changed = true;
            }
        }
    };
    for (k, v) in &options.enforce {
        set(&mut lines, k, v, true);
    }
    for (k, v) in &options.initial {
        set(&mut lines, k, v, fresh);
    }
    changed.then(|| {
        let mut out = lines.join(ending);
        out.push_str(ending);
        out
    })
}

/// Merges into `<game>/options.txt` (creates it when missing).
pub fn merge(game_dir: &Path, options: &GameOptions, fresh: bool) -> io::Result<()> {
    let path = game_dir.join("options.txt");
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        // the "Default Options" mod copies its file only when there is no options.txt: start from it,
        // or the modpack's resource packs and sound levels would be lost
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::read_to_string(game_dir.join(DEFAULT_OPTIONS)).unwrap_or_default(),
        Err(e) => return Err(e),
    };
    if let Some(next) = merged(&text, options, fresh) {
        let tmp = path.with_extension("txt.tmp");
        std::fs::write(&tmp, next)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(enforce: &[(&str, &str)], initial: &[(&str, &str)]) -> GameOptions {
        let own = |v: &[(&str, &str)]| v.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        GameOptions { enforce: own(enforce), initial: own(initial) }
    }

    #[test]
    fn enforce_overwrites_initial_only_fills_and_other_lines_stay() {
        let text = "version:4000\r\nlang:en_us\r\nrenderDistance:6\r\nkey_key.drop:key.keyboard.q\r\n";
        let o = opts(&[("lang", "ko_kr")], &[("renderDistance", "12"), ("guiScale", "2")]);
        let out = merged(text, &o, false).unwrap();
        assert_eq!(out, "version:4000\r\nlang:ko_kr\r\nrenderDistance:6\r\nkey_key.drop:key.keyboard.q\r\nguiScale:2\r\n");
        // nothing more to do the second time
        assert!(merged(&out, &o, false).is_none());
        // a file that was only just placed: the admin's first values win over it
        let placed = "version:3955\nkey_key.map:key.keyboard.m\n";
        let first = opts(&[], &[("key_key.map", "key.keyboard.j")]);
        assert_eq!(merged(placed, &first, true).unwrap(), "version:3955\nkey_key.map:key.keyboard.j\n");
        assert!(merged(placed, &first, false).is_none());
        // a value that itself has colons stays whole
        let out = merged("resourcePacks:[\"vanilla\"]\n", &opts(&[("resourcePacks", "[\"vanilla\",\"file/x.zip\"]")], &[]), false).unwrap();
        assert_eq!(out, "resourcePacks:[\"vanilla\",\"file/x.zip\"]\n");
    }

    #[test]
    fn a_missing_file_is_created_with_just_these_keys() {
        let dir = tempfile::tempdir().unwrap();
        merge(dir.path(), &opts(&[("lang", "ko_kr")], &[]), true).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("options.txt")).unwrap(), "lang:ko_kr\n");
        // a modpack's own defaults are kept under the admin's
        std::fs::remove_file(dir.path().join("options.txt")).unwrap();
        std::fs::create_dir_all(dir.path().join("config/defaultoptions")).unwrap();
        std::fs::write(dir.path().join(DEFAULT_OPTIONS), "version:3955\nresourcePacks:[\"a\"]\nguiScale:3\n").unwrap();
        merge(dir.path(), &opts(&[("lang", "ko_kr")], &[("guiScale", "2")]), true).unwrap();
        let out = std::fs::read_to_string(dir.path().join("options.txt")).unwrap();
        assert_eq!(out, "version:3955\nresourcePacks:[\"a\"]\nguiScale:2\nlang:ko_kr\n");
        assert!(valid_key("key_key.attack") && !valid_key("a:b") && !valid_key(""));
        assert!(!valid_value("a\nb"));
    }
}
