//! L0 UI spike (Tauri 2 + Svelte 5): the same screen as spikes/freya, used only to
//! compare stacks (start time, memory, size, look). Not product code.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Motion test mode (env DL_SPIKE_MOTION=1), same as the Freya spike.
            let page = if std::env::var_os("DL_SPIKE_MOTION").is_some() { "index.html?motion=1" } else { "index.html" };
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App(page.into()))
                .title("Dot Launcher — Tauri spike")
                .inner_size(1100., 700.)
                .min_inner_size(860., 560.)
                .background_color(tauri::window::Color(18, 20, 17, 255))
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the spike");
}
