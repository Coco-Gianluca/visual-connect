//! Symbol in der Taskleiste. Nicht jedes Linux zeigt solche Symbole, darum darf es fehlen.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const ID: &str = "main";
/// Beim Schliessen des Fensters weiterlaufen?
static BACKGROUND: AtomicBool = AtomicBool::new(false);
static SHOWN: Mutex<Vec<String>> = Mutex::new(vec![]);

pub fn keep_running(on: bool) {
    BACKGROUND.store(on, Ordering::Relaxed);
}

/// Ohne Symbol käme man an ein verstecktes Fenster nur noch über einen neuen Start der App.
pub fn hides(app: &AppHandle) -> bool {
    BACKGROUND.load(Ordering::Relaxed) && app.tray_by_id(ID).is_some()
}

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn menu(app: &AppHandle, lines: &[String]) -> tauri::Result<Menu<Wry>> {
    let mut m = MenuBuilder::new(app);
    for line in lines {
        m = m.item(&MenuItemBuilder::new(line).enabled(false).build(app)?);
    }
    if !lines.is_empty() {
        m = m.separator();
    }
    m.text("open", tr!("Visual Connect öffnen", "Open Visual Connect")).text("quit", tr!("Beenden", "Quit")).build()
}

pub fn create(app: &AppHandle) {
    let build = || -> tauri::Result<()> {
        let mut tray = TrayIconBuilder::with_id(ID)
            .tooltip("Visual Connect")
            .menu(&menu(app, &[])?)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, e| match e.id().as_ref() {
                "open" => show_window(app),
                "quit" => app.exit(0),
                _ => {}
            })
            .on_tray_icon_event(|tray, e| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    show_window(tray.app_handle());
                }
            });
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(app).map(drop)
    };
    // Fehlt unter Linux die Bibliothek für solche Symbole, bricht sie hart ab statt einen Fehler zu melden.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build));
}

/// Zeigt im Menü, welche Computer online sind. Nur bei Änderungen, sonst klappt ein offenes Menü zu.
pub fn update(app: &AppHandle, title: &str, lines: Vec<String>) {
    let mut key = lines.clone();
    key.push(format!("{title}{}", crate::lang::en()));
    let mut shown = SHOWN.lock().unwrap();
    let Some(tray) = app.tray_by_id(ID) else { return };
    if *shown == key {
        return;
    }
    if let Ok(m) = menu(app, &lines) {
        let _ = tray.set_menu(Some(m));
        let _ = tray.set_tooltip(Some(title));
        *shown = key;
    }
}
