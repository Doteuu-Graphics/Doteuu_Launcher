//! Dot Launcher core.
//!
//! Everything here is independent of the UI stack (decision D-L1 keeps Freya
//! inside `dl-app` only), so the logic can be tested headless and the UI can be
//! replaced without touching it.

pub mod app_update;
pub mod accounts;
pub mod brand;
pub mod assets;
pub mod auth;
pub mod bedrock;
pub mod distribution;
pub mod fabric;
pub mod forge;
pub mod game;
pub mod game_window;
pub mod maintenance;
pub mod memory;
pub mod notices;
pub mod paths;
pub mod options_txt;
mod parallel;
pub mod servers_dat;
pub mod settings;
pub mod skins;
pub mod status;
pub mod sync;

pub use paths::DataDirs;
pub use settings::{CloseBehavior, Settings, SettingsStore, ThemePreference};

/// Errors raised by the core.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("no usable data folder could be found for this user")]
    NoDataDir,
    #[error("{action} {path}: {source}")]
    Io {
        action: &'static str,
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not encode settings: {0}")]
    Encode(#[from] serde_json::Error),
}

pub type CoreResult<T> = Result<T, CoreError>;

pub(crate) fn io_err<'a>(
    action: &'static str,
    path: &'a std::path::Path,
) -> impl FnOnce(std::io::Error) -> CoreError + use<'a> {
    move |source| CoreError::Io {
        action,
        path: path.to_owned(),
        source,
    }
}
