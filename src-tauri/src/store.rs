//! Geräteliste und Einstellungen als JSON-Datei. Passwörter werden hier nie gespeichert.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::{fs, io, path::PathBuf};
use tauri::Manager;

static WRITE: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub last_seen: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub struct Data {
    pub devices: Vec<Device>,
    pub agent: String,
    /// Schnellzugriff: Ordner je Gerät, «local» steht für diesen Computer.
    #[serde(default)]
    pub pins: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub settings: Settings,
    /// Was wann wohin übertragen wurde. Den Aufbau kennt nur die Oberfläche.
    #[serde(default)]
    pub history: Vec<serde_json::Value>,
}

/// «system» heisst: so, wie der Computer eingestellt ist.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub lang: String,
    pub look: String,
    pub large: bool,
    /// Beim Schliessen des Fensters im Hintergrund weiterlaufen.
    pub background: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lang: "system".into(), look: "system".into(), large: false, background: false }
    }
}

fn path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("data.json"))
}

pub fn load(app: &tauri::AppHandle) -> Result<Data, String> {
    let file = path(app)?;
    match fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| {
                let file = file.display();
                tr!("Die Geräteliste ist beschädigt ({file}): {e}", "The device list is damaged ({file}): {e}")
            }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(Data {
                devices: vec![],
                agent: String::new(),
                pins: BTreeMap::new(),
                settings: Settings::default(),
                history: vec![],
            })
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Schreibt zuerst eine Zwischendatei, damit ein Absturz die Liste nicht zerstört.
pub fn save(app: &tauri::AppHandle, data: &Data) -> Result<(), String> {
    let _guard = WRITE.lock().map_err(|e| e.to_string())?;
    let file = path(app)?;
    let tmp = file.with_extension("tmp");
    let text = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())
}
