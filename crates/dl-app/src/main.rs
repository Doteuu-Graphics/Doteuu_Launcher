//! Dot Launcher desktop app. UI only; logic lives in `dl-core` (decision D-L1).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod update_view;
mod anim;
mod app;
mod home;
mod memory_view;
mod notice_view;
mod pages;
mod play;
mod palette;
mod skin;
mod skin_page;
mod splash;
mod widgets;

use std::sync::OnceLock;

use dl_core::{
    DataDirs, Settings, SettingsStore, ThemePreference,
    distribution::{Source, SourceError},
};
use freya::prelude::*;

/// Things decided once at start-up, before the window opens.
pub struct Boot {
    pub dirs: DataDirs,
    pub store: SettingsStore,
    pub initial: Settings,
    /// Shown in Settings when the data folder or settings file could not be used.
    pub problem: Option<String>,
    /// Where the administrator's server list comes from (decision D-L5).
    pub source: Result<Option<Source>, SourceError>,
}

static BOOT: OnceLock<Boot> = OnceLock::new();

pub fn boot() -> &'static Boot {
    BOOT.get().expect("boot runs before the UI")
}

fn main() {
    let (dirs, mut problem) = match DataDirs::resolve() {
        Ok(dirs) => (dirs, None),
        Err(e) => (
            DataDirs::at(std::env::temp_dir().join("dot-launcher")),
            Some(e.to_string()),
        ),
    };
    let store = SettingsStore::new(&dirs);
    let initial = store.load().unwrap_or_else(|e| {
        problem = Some(e.to_string());
        Settings::default()
    });
    let _first_background = match initial.theme {
        ThemePreference::Light => palette::Palette::light().bg,
        _ => palette::Palette::dark().bg,
    };
    let source = Source::from_environment();
    let _ = BOOT.set(Boot {
        dirs,
        store,
        initial,
        problem,
        source,
    });

    launch(
        // Banners are the only big textures; 64 MiB of GPU cache is plenty (default 256 MiB).
        LaunchConfig::new()
            .with_gpu_resource_cache_limit(GpuResourceCacheLimit::from_mb(64))
            // No OS frame: our own title bar draws the window buttons; the plugin adds
            // resize edges (Windows, Linux) and rounds the corners.
            .with_plugin(freya::borderless::BorderlessPlugin::new().with_corner_radius(12.))
            .with_window(
                WindowConfig::new(app::app)
                    .with_title(dl_core::brand::NAME)
                    .with_size(1100., 700.)
                    .with_min_size(900., 580.)
                    .with_decorations(false)
                    .with_transparency(true)
                    .with_background(Color::TRANSPARENT),
            ),
    )
}
