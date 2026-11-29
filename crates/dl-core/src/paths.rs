//! Where the launcher keeps its files.
//!
//! Default: the per-user data folder of the OS
//! (Windows `%APPDATA%\Doteuu\Dot Launcher\data`, macOS `~/Library/Application Support/com.Doteuu.Dot-Launcher`,
//! Linux `$XDG_DATA_HOME/dotlauncher`). Development and tests point it elsewhere
//! with the `DL_DATA_DIR` environment variable so real user data is never touched.
//! Portable copy: a file named `portable` next to the executable keeps everything in `data\`
//! beside it.

use std::path::{Path, PathBuf};

use crate::{CoreError, CoreResult, io_err};

/// Environment variable that overrides the data folder.
pub const DATA_DIR_ENV: &str = "DL_DATA_DIR";
/// File next to the executable that makes the launcher portable
pub const PORTABLE_MARKER: &str = "portable";

/// The launcher's folders. Only `root` is chosen; the rest hang below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirs {
    root: PathBuf,
}

impl DataDirs {
    /// `DL_DATA_DIR` if set, then a portable copy's `data\` folder, otherwise the OS per-user
    /// data folder.
    pub fn resolve() -> CoreResult<Self> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::at(dir));
        }
        if let Some(dir) = portable_dir() {
            return Ok(Self::at(dir));
        }
        directories::ProjectDirs::from("com", crate::brand::DATA_ORG, crate::brand::DATA_NAME)
            .map(|dirs| Self::at(dirs.data_dir()))
            .ok_or(CoreError::NoDataDir)
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// Last distribution document that loaded fine (offline fallback).
    pub fn distribution_cache_file(&self) -> PathBuf {
        self.root.join("distribution.cache.json")
    }

    /// Creates the root folder if it does not exist yet.
    pub fn ensure(&self) -> CoreResult<()> {
        std::fs::create_dir_all(&self.root).map_err(io_err("create folder", &self.root))
    }
}

/// `data` next to the executable when a `portable` file sits there
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join(PORTABLE_MARKER).is_file().then(|| dir.join("data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_live_under_the_root() {
        let dirs = DataDirs::at("/tmp/dl");
        assert_eq!(dirs.settings_file(), Path::new("/tmp/dl").join("settings.json"));
    }
}
