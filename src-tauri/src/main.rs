#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod lang;
mod access;
mod check;
mod files;
mod inbox;
#[cfg(test)]
mod live_tests;
mod own;
mod peers;
mod phone;
mod scan;
mod session;
mod ssh_config;
mod store;
mod system;
mod tray;
#[cfg(test)]
mod system_tests;

use check::{CheckResult, Target};
use files::{Dropped, Found, Hit, Listing, Order, Progress, Query, Report, Source};
use phone::Phones;
use own::Own;
use scan::SearchResult;
use session::{Attempt, Connection, Login, Outcome};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{Manager, State};
use store::{Data, Device};
use tauri::Emitter;
use tauri_plugin_opener::OpenerExt;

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
                Err(tr!("Die Verbindung ist getrennt. Öffne das Gerät nochmals.", "The connection was lost. Open the device again."))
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
    let _one = sessions.busy.try_lock().map_err(|_| tr!("Es läuft schon eine Übertragung.", "A transfer is already running."))?;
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
        _ => Err("?".into()),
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

/// Die Verbindung zu `id`, oder nichts für diesen Computer.
fn side(sessions: &Sessions, id: &Option<String>) -> Result<Option<Arc<Connection>>, String> {
    id.as_ref().map(|id| sessions.get(id)).transpose()
}

#[tauri::command]
async fn make_folder(sessions: State<'_, Sessions>, id: Option<String>, dir: String, name: String) -> Result<(), String> {
    files::make_folder(side(&sessions, &id)?.as_ref().map(|c| &c.sftp), &dir, &name).await
}

#[tauri::command]
async fn rename_file(sessions: State<'_, Sessions>, id: Option<String>, dir: String, old: String, new: String) -> Result<(), String> {
    files::rename(side(&sessions, &id)?.as_ref().map(|c| &c.sftp), &dir, &old, &new).await
}

#[tauri::command]
async fn delete_files(sessions: State<'_, Sessions>, id: Option<String>, items: Vec<Source>) -> Result<(), String> {
    match side(&sessions, &id)? {
        Some(c) => files::delete_remote(&c.sftp, &items).await,
        None => tokio::task::spawn_blocking(move || files::trash_local(&items)).await.map_err(|e| e.to_string())?,
    }
}

#[tauri::command]
async fn discard_rest(sessions: State<'_, Sessions>, id: Option<String>, rest: String) -> Result<(), String> {
    files::discard(side(&sessions, &id)?.as_ref().map(|c| &c.sftp), &rest).await
}

#[tauri::command(async)]
fn describe_files(paths: Vec<String>) -> Vec<Dropped> {
    files::describe(&paths)
}

/// Sucht einen Computer, der unter seiner alten Adresse nicht mehr antwortet, im Heimnetz.
#[tauri::command]
async fn find_moved(app: tauri::AppHandle, host: String, port: u16, used: Vec<String>) -> Result<Option<String>, String> {
    let (config, home) = dirs(&app)?;
    let hosts = tokio::task::spawn_blocking(move || scan::answering(port, &used)).await.map_err(|e| e.to_string())?;
    Ok(session::find_moved(&config, &home, &host, port, &hosts).await)
}

#[tauri::command]
async fn send_text(app: tauri::AppHandle, sessions: State<'_, Sessions>, id: String, text: String) -> Result<(), String> {
    let c = sessions.get(&id)?;
    inbox::send(&c, &app.config().identifier, &computer_name(), &text).await
}

#[tauri::command(async)]
fn messages(app: tauri::AppHandle) -> Result<Vec<inbox::Message>, String> {
    Ok(inbox::read(&dirs(&app)?.0))
}

#[tauri::command(async)]
fn dismiss_message(app: tauri::AppHandle, id: String) -> Result<(), String> {
    inbox::dismiss(&dirs(&app)?.0, &id);
    Ok(())
}

/// Die Geräteliste der App auf einem anderen Computer. Sie wird nur gelesen.
#[tauri::command]
async fn remote_devices(app: tauri::AppHandle, sessions: State<'_, Sessions>, id: String) -> Result<Vec<Device>, String> {
    let c = sessions.get(&id)?;
    let missing = || tr!("Auf dem anderen Computer gibt es keine Geräteliste von Visual Connect.", "The other computer has no Visual Connect device list.");
    let dir = access::remote_app_dir(&c.sftp, &app.config().identifier).await.ok_or_else(missing)?;
    let data = c.sftp.read(format!("{dir}/data.json")).await.map_err(|_| missing())?;
    serde_json::from_slice::<Data>(&data).map(|d| d.devices).map_err(|_| missing())
}

#[tauri::command]
fn apply_settings(english: bool, background: bool) {
    lang::set(english);
    tray::keep_running(background);
}

#[tauri::command]
fn tray_status(app: tauri::AppHandle, title: String, lines: Vec<String>) {
    tray::update(&app, &title, lines);
}

/// Nur Webadressen: Ein empfangener Text soll nie ein Programm starten können.
#[tauri::command]
fn open_link(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(char::is_whitespace) {
        return Err(tr!("Das ist keine Webadresse.", "This is not a web address."));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

fn computer_name() -> String {
    dns_lookup::get_hostname().ok().and_then(|n| n.split('.').next().map(String::from)).unwrap_or_default()
}

// ---------- Mobilgeräte ----------

type PhoneState<'a> = State<'a, Arc<Phones>>;

#[tauri::command(async)]
fn phone_info(phones: PhoneState<'_>) -> phone::Info {
    phones.info(own::primary_address())
}

#[tauri::command]
async fn phone_pair(phones: PhoneState<'_>, on: bool) -> Result<(), String> {
    if on {
        if own::primary_address().is_none() {
            return Err(tr!("Dieser Computer ist gerade mit keinem Netzwerk verbunden.", "This computer is not connected to a network right now."));
        }
        phones.listen().await?;
        phones.start_pairing();
    } else {
        phones.stop_pairing();
    }
    Ok(())
}

#[tauri::command]
fn phone_answer(phones: PhoneState<'_>, allow: bool, known: Option<String>, name: String) -> Result<Option<String>, String> {
    phones.answer(allow, known, &name)
}

#[tauri::command(async)]
fn phone_remove(phones: PhoneState<'_>, id: String) {
    phones.remove(&id);
}

#[tauri::command(async)]
fn phone_offer(phones: PhoneState<'_>, id: String, paths: Vec<String>, text: Option<String>) -> Result<(), String> {
    phones.offer(&id, &paths, text)
}

#[tauri::command(async)]
fn phone_forget(phones: PhoneState<'_>, item: String) {
    phones.forget(&item);
}

#[tauri::command(async)]
fn phone_clear(phones: PhoneState<'_>, id: String, received: bool) {
    phones.clear(&id, received);
}

/// Öffnet Bilder, Videos und Dokumente. Alles andere wird nur im Ordner gezeigt, damit nichts versehentlich startet.
#[tauri::command(async)]
fn phone_open(app: tauri::AppHandle, phones: PhoneState<'_>, id: String, item: Option<String>) -> Result<(), String> {
    const HARMLESS: [&str; 18] = [
        "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "mp4", "mov", "webm", "m4v", "mp3", "m4a", "wav", "pdf", "txt", "bmp",
    ];
    let opener = app.opener();
    let done = match item {
        None => {
            let dir = phones.folder_of(&id).ok_or("?")?;
            opener.open_path(dir.to_string_lossy(), None::<&str>)
        }
        Some(item) => {
            let path = phones.received_path(&item).filter(|p| p.exists()).ok_or_else(|| {
                tr!("Diese Datei wurde verschoben oder gelöscht.", "This file was moved or deleted.")
            })?;
            let end = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if HARMLESS.contains(&end.as_str()) {
                opener.open_path(path.to_string_lossy(), None::<&str>)
            } else {
                opener.reveal_item_in_dir(path)
            }
        }
    };
    done.map_err(|e| e.to_string())
}

fn phones(app: &tauri::AppHandle) -> Result<Arc<Phones>, String> {
    let (config, home) = dirs(app)?;
    let downloads = app.path().download_dir().unwrap_or_else(|_| home.join("Downloads"));
    let (assets, events) = (app.clone(), app.clone());
    Ok(Phones::new(
        &config,
        &downloads,
        computer_name(),
        Box::new(move |file| assets.asset_resolver().get(file.to_string()).map(|a| a.bytes)),
        Box::new(move |e| {
            if let phone::Event::Received { phone, name, size } = &e {
                let _ = events.emit("phone-received", serde_json::json!({ "phone": phone, "name": name, "size": size }));
            }
            let _ = events.emit("phones", ());
        }),
    ))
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
        // Ein zweiter Start holt nur das vorhandene Fenster nach vorne.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| tray::show_window(app)))
        .manage(Sessions::default())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::hides(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            // Der öffentliche Schlüssel muss bereitliegen, bevor ein anderer Computer ihn holt.
            let handle = app.handle().clone();
            std::thread::spawn(move || dirs(&handle).and_then(|(config, _)| session::own_key_line(&config)));
            let phones = phones(app.handle())?;
            app.manage(phones.clone());
            // Ohne gekoppeltes Handy bleibt der Anschluss zu.
            if phones.has_phones() {
                tauri::async_runtime::spawn(async move { phones.listen().await });
            }
            tray::create(app.handle());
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
            access_change,
            make_folder,
            rename_file,
            delete_files,
            discard_rest,
            describe_files,
            find_moved,
            send_text,
            messages,
            dismiss_message,
            remote_devices,
            apply_settings,
            tray_status,
            open_link,
            phone_info,
            phone_pair,
            phone_answer,
            phone_remove,
            phone_offer,
            phone_forget,
            phone_clear,
            phone_open
        ])
        .build(tauri::generate_context!())
        .expect("Visual Connect konnte nicht gestartet werden")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                tray::show_window(_app);
            }
        });
}
