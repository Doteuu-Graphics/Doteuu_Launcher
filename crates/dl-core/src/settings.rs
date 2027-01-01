//! Launcher settings, stored as `settings.json` in the data folder.
//!
//! - Unknown fields are ignored and missing fields take their defaults, so older
//!   and newer launchers can share one file.
//! - A file that cannot be read as JSON is kept aside as `settings.json.broken`
//!   and defaults are used, instead of refusing to start.
//! - Writes go to a temporary file first and then replace the old one.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{CoreResult, DataDirs, io_err};

/// Version of the settings file layout. Raised only for breaking changes.
pub const SETTINGS_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseBehavior {
    /// Quit the launcher.
    #[default]
    Quit,
    /// Keep running in the tray (used while a game is running).
    Tray,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    pub theme: ThemePreference,
    /// UI language tag. Only `ko` and `en` are planned for now.
    pub language: String,
    /// Shorten or skip transitions (accessibility, low-end PCs).
    pub reduce_motion: bool,
    /// Moving background on the home screen. Off by default (L0 decision: animate only on events).
    pub parallax_background: bool,
    /// Hide the launcher window while a game runs.
    pub hide_while_playing: bool,
    pub close_behavior: CloseBehavior,
    /// Server id picked last time, shown first on the next start.
    pub last_server: Option<String>,
    /// Memory for Minecraft: Java Edition (MiB, `-Xmx`), used when `game_memory_auto` is off
    pub game_memory_mb: u32,
    /// Give each server what it asks for, as far as the PC can (see [`crate::memory`])
    pub game_memory_auto: bool,
    /// Servers the player was already told run better with more memory, and with which amounts
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub memory_noted: BTreeMap<String, String>,
    /// Server list address the player typed (used only when the administrator fixed none:
    /// no `launcher.json`, no build-time address) — decision D-L13
    pub distribution: Option<String>,
    /// Look for a new launcher version (30 s after start, then every 12 hours)
    pub update_auto_check: bool,
    /// Also offer pre-releases
    pub update_prerelease: bool,
}

impl Settings {
    /// The amount the player chose; `None` = automatic
    pub fn chosen_memory(&self) -> Option<u32> {
        (!self.game_memory_auto).then_some(self.game_memory_mb)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemePreference::System,
            language: "ko".into(),
            reduce_motion: false,
            parallax_background: false,
            hide_while_playing: true,
            close_behavior: CloseBehavior::Quit,
            last_server: None,
            game_memory_mb: crate::memory::DEFAULT_MB,
            game_memory_auto: true,
            memory_noted: BTreeMap::new(),
            distribution: None,
            update_auto_check: true,
            update_prerelease: false,
        }
    }
}

/// Loads and saves [`Settings`] at one path.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(dirs: &DataDirs) -> Self {
        Self {
            path: dirs.settings_file(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the settings. A missing file gives the defaults; a broken file is
    /// moved aside and also gives the defaults.
    pub fn load(&self) -> CoreResult<Settings> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => return Err(io_err("read", &self.path)(e)),
        };
        let text = String::from_utf8_lossy(&bytes);
        match serde_json::from_str::<Settings>(text.trim_start_matches('\u{feff}')) {
            Ok(mut settings) => {
                settings.version = SETTINGS_VERSION;
                // written before "automatic" existed: an amount other than the default was the
                // player's choice
                if !text.contains("\"gameMemoryAuto\"") {
                    settings.game_memory_auto = settings.game_memory_mb == crate::memory::DEFAULT_MB;
                }
                Ok(settings)
            }
            Err(_) => {
                let aside = self.path.with_extension("json.broken");
                std::fs::rename(&self.path, &aside).map_err(io_err("move aside", &self.path))?;
                Ok(Settings::default())
            }
        }
    }

    /// Writes the settings atomically (temporary file, then replace).
    pub fn save(&self, settings: &Settings) -> CoreResult<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err("create folder", parent))?;
        }
        let mut text = serde_json::to_string_pretty(settings)?;
        text.push('\n');
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(io_err("write", &tmp))?;
        std::fs::rename(&tmp, &self.path).map_err(io_err("replace", &self.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, SettingsStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(&DataDirs::at(dir.path()));
        (dir, store)
    }

    #[test]
    fn missing_file_gives_defaults() {
        let (_dir, store) = store();
        assert_eq!(store.load().unwrap(), Settings::default());
    }

    #[test]
    fn save_then_load_round_trips() {
        let (_dir, store) = store();
        let settings = Settings {
            theme: ThemePreference::Dark,
            reduce_motion: true,
            ..Settings::default()
        };
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
        assert!(!store.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let (_dir, store) = store();
        std::fs::write(store.path(), "\u{feff}{\"theme\":\"light\",\"futureField\":42}").unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.theme, ThemePreference::Light);
        assert_eq!(loaded.language, "ko");
    }

    #[test]
    fn an_older_file_keeps_the_memory_the_player_chose() {
        let (_dir, store) = store();
        for (mb, chosen) in [(4096, None), (6144, Some(6144))] {
            std::fs::write(store.path(), format!("{{\"gameMemoryMb\":{mb}}}")).unwrap();
            assert_eq!(store.load().unwrap().chosen_memory(), chosen);
        }
        // chosen later, even the default amount stays
        let settings = Settings { game_memory_auto: false, ..Settings::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap().chosen_memory(), Some(4096));
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let (_dir, store) = store();
        std::fs::write(store.path(), "{not json").unwrap();
        assert_eq!(store.load().unwrap(), Settings::default());
        assert!(store.path().with_extension("json.broken").exists());
        assert!(!store.path().exists());
    }
}
