#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod access;
mod check;
mod files;
#[cfg(test)]
mod live_tests;
mod own;
mod peers;
mod scan;
mod session;
mod ssh_config;
mod store;
mod system;
#[cfg(test)]
mod system_tests;

use check::{CheckResult, Target};
use files::{Found, Hit, Listing, Order, Progress, Query, Report};
use own::Own;
use scan::SearchResult;
use session::{Attempt, Connection, Login, Outcome};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    /// Nummer der laufenden Suche: [dieser Computer, anderer Computer]. Eine neue beendet die alte.
    search: [AtomicU64; 2],
    busy: tokio::sync::Mutex<()>,
}

impl Sessions {
    fn get(&self, id: &str) -> Result<Arc<Connection>, String> {
        let mut open = self.open.lock().unwrap();
        match open.get(id) {
            Some(c) if !c.handle.is_closed() => Ok(c.clone()),
            _ => {
                open.remove(id);
                Err("Die Verbindung ist getrennt. Öffne das Gerät nochmals.".into())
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

/// Sucht auf diesem Computer oder, mit `id`, auf einem anderen. Treffer kommen laufend.
#[tauri::command]
async fn search_files(
    app: tauri::AppHandle,
    id: Option<String>,
    path: String,
    text: String,
    hidden: bool,
    hits: Channel<Vec<Hit>>,
) -> Result<Found, String> {
    let sessions = app.state::<Sessions>();
    let side = usize::from(id.is_some());
    let mine = sessions.search[side].fetch_add(1, Ordering::Relaxed) + 1;
    let query = Query::new(&text, hidden);
    match id {
        Some(id) => {
            let c = sessions.get(&id)?;
            let go = || sessions.search[side].load(Ordering::Relaxed) == mine;
            Ok(files::search_remote(c, &path, &query, &go, |h| drop(hits.send(h))).await)
        }
        None => {
            let app = app.clone();
            tokio::task::spawn_blocking(move || {
                let sessions = app.state::<Sessions>();
                let go = || sessions.search[side].load(Ordering::Relaxed) == mine;
                files::search_local(&path, &query, &go, |h| drop(hits.send(h)))
            })
            .await
            .map_err(|e| e.to_string())
        }
    }
}

#[tauri::command]
fn stop_search(sessions: State<'_, Sessions>, remote: bool) {
    sessions.search[usize::from(remote)].fetch_add(1, Ordering::Relaxed);
}

#[tauri::command(async)]
fn own_info() -> Own {
    own::info()
}

/// Schaltet SSH auf diesem Computer. Nach Administratorrechten fragt das System selbst.
#[tauri::command(async)]
fn own_change(task: &str) -> Result<Own, String> {
    match task {
        "on" => own::switch(true),
        "off" => own::switch(false),
        "autostartOn" => own::autostart(true),
        "autostartOff" => own::autostart(false),
        "install" => own::install(),
        _ => Err("Unbekannte Aufgabe".into()),
    }?;
    Ok(own::info())
}

#[tauri::command]
async fn access_state(app: tauri::AppHandle, sessions: State<'_, Sessions>, id: String) -> Result<bool, String> {
    let (config, home) = dirs(&app)?;
    let c = sessions.get(&id).ok();
    Ok(access::is_allowed(&config, &home, &app.config().identifier, &id, c.as_deref()).await)
}

#[tauri::command]
async fn access_change(app: tauri::AppHandle, sessions: State<'_, Sessions>, id: String, allow: bool) -> Result<(), String> {
    let (config, home) = dirs(&app)?;
    if allow {
        access::allow(&config, &home, &app.config().identifier, &*sessions.get(&id)?).await
    } else {
        tokio::task::spawn_blocking(move || access::deny(&config, &home, &id)).await.map_err(|e| e.to_string())?
    }
}

#[tauri::command]
fn cancel_transfer(sessions: State<'_, Sessions>) {
    sessions.cancel.store(true, Ordering::Relaxed);
}

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--admin") {
            std::process::exit(own::admin(&args[1..]));
        }
    }
    tauri::Builder::default()
        .manage(Sessions::default())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Der öffentliche Schlüssel muss bereitliegen, bevor ein anderer Computer ihn holt.
            let handle = app.handle().clone();
            std::thread::spawn(move || dirs(&handle).and_then(|(config, _)| session::own_key_line(&config)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            check_devices,
            search_computers,
            load_data,
            save_data,
            connect,
            setup_key,
            list_local,
            list_remote,
            transfer,
            cancel_transfer,
            search_files,
            stop_search,
            own_info,
            own_change,
            access_state,
            access_change
        ])
        .run(tauri::generate_context!())
        .expect("Visual Connect konnte nicht gestartet werden");
}
