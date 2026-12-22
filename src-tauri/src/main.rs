#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod check;
mod scan;
mod ssh_config;
mod store;

use check::{CheckResult, Target};
use scan::SearchResult;
use store::Data;

/// Prüft alle Geräte gleichzeitig. Jedes Gerät bekommt immer ein Ergebnis.
#[tauri::command(async)]
fn check_devices(targets: Vec<Target>) -> Vec<CheckResult> {
    check::check_all(&targets)
}

/// Sucht im Heimnetz und in den gespeicherten SSH-Verbindungen. Ändert nichts daran.
#[tauri::command(async)]
fn search_computers(known_hosts: Vec<String>) -> SearchResult {
    scan::search(&known_hosts)
}

#[tauri::command(async)]
fn load_data(app: tauri::AppHandle) -> Result<Data, String> {
    store::load(&app)
}

#[tauri::command(async)]
fn save_data(app: tauri::AppHandle, data: Data) -> Result<(), String> {
    store::save(&app, &data)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![
            check_devices,
            search_computers,
            load_data,
            save_data
        ])
        .run(tauri::generate_context!())
        .expect("Visual Connect konnte nicht gestartet werden");
}
