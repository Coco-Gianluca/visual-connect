#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod check;
mod files;
#[cfg(test)]
mod live_tests;
mod peers;
mod scan;
mod session;
mod ssh_config;
mod store;

use check::{CheckResult, Target};
use files::{Listing, Order, Progress, Report};
use scan::SearchResult;
use session::{Attempt, Connection, Login, Outcome};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{Manager, State};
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

/// Zeigt Computer, die sich per SSH mit diesem Rechner verbinden oder verbunden haben.
#[tauri::command(async)]
fn list_peers() -> Vec<peers::Peer> {
    peers::list()
}

#[tauri::command(async)]
fn load_data(app: tauri::AppHandle) -> Result<Data, String> {
    store::load(&app)
}

#[tauri::command(async)]
fn save_data(app: tauri::AppHandle, data: Data) -> Result<(), String> {
    store::save(&app, &data)
}

/// Offene Verbindungen bleiben bestehen, solange die App läuft.
#[derive(Default)]
struct Sessions {
    open: Mutex<HashMap<String, Arc<Connection>>>,
    cancel: AtomicBool,
    busy: tokio::sync::Mutex<()>,
}

impl Sessions {
    fn get(&self, id: &str) -> Result<Arc<Connection>, String> {
        let mut open = self.open.lock().unwrap();
        match open.get(id) {
            Some(c) if !c.handle.is_closed() => Ok(c.clone()),
            _ => {
                open.remove(id);
                Err("Die Verbindung ist getrennt. Wähle das Gerät nochmals aus.".into())
            }
        }
    }
}

fn dirs(app: &tauri::AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let config = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&config).map_err(|e| e.to_string())?;
    Ok((config, app.path().home_dir().map_err(|e| e.to_string())?))
}

#[tauri::command]
async fn connect(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    login: Login,
    password: Option<String>,
    trust: Option<String>,
) -> Result<Outcome, String> {
    if sessions.get(&login.id).is_ok_and(|c| c.login == login) {
        return Ok(Outcome::Ready);
    }
    let (config, home) = dirs(&app)?;
    match session::connect(&config, &home, login, password, trust).await? {
        Attempt::Connected(c) => {
            sessions.open.lock().unwrap().insert(c.login.id.clone(), Arc::new(*c));
            Ok(Outcome::Ready)
        }
        Attempt::Stopped(outcome) => Ok(outcome),
    }
}

#[tauri::command]
async fn setup_key(app: tauri::AppHandle, sessions: State<'_, Sessions>, id: String) -> Result<(), String> {
    let (config, home) = dirs(&app)?;
    session::setup_key(&config, &home, &*sessions.get(&id)?).await
}

#[tauri::command(async)]
fn list_local(app: tauri::AppHandle, path: Option<String>) -> Result<Listing, String> {
    files::list_local(path, &dirs(&app)?.1)
}

#[tauri::command]
async fn list_remote(sessions: State<'_, Sessions>, id: String, path: Option<String>) -> Result<Listing, String> {
    files::list_remote(&sessions.get(&id)?.sftp, path).await
}

#[tauri::command]
async fn transfer(
    sessions: State<'_, Sessions>,
    id: String,
    order: Order,
    progress: Channel<Progress>,
) -> Result<Report, String> {
    let _one = sessions.busy.try_lock().map_err(|_| "Es läuft schon eine Übertragung.")?;
    sessions.cancel.store(false, Ordering::Relaxed);
    let c = sessions.get(&id)?;
    files::transfer(&c.sftp, &order, &sessions.cancel, |p| {
        let _ = progress.send(p);
    })
    .await
}

#[tauri::command]
fn cancel_transfer(sessions: State<'_, Sessions>) {
    sessions.cancel.store(true, Ordering::Relaxed);
}

fn main() {
    tauri::Builder::default()
        .manage(Sessions::default())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            check_devices,
            search_computers,
            list_peers,
            load_data,
            save_data,
            connect,
            setup_key,
            list_local,
            list_remote,
            transfer,
            cancel_transfer
        ])
        .run(tauri::generate_context!())
        .expect("Visual Connect konnte nicht gestartet werden");
}
