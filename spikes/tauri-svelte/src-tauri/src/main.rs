//! L0 UI spike (Tauri 2 + Svelte 5): the same screen as spikes/freya, used only to
//! compare stacks (start time, memory, size, look). Not product code.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("failed to run the spike");
}
