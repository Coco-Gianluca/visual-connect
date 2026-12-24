//! Handys und Tablets im Heimnetz. Das Gerät öffnet im Browser eine Seite, die dieser Computer ausliefert.
//!
//! Die Seite selbst ist nicht geheim. Alles andere läuft über eine einzige Adresse und ist mit einem
//! Schlüssel verschlüsselt, der nur im QR-Code steht. Beim ersten Mal muss der Mensch am Computer das
//! Handy erlauben, danach bekommt es einen eigenen Schlüssel.
use crate::files::safe_name;
use crate::inbox;
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as B64};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Immer der gleiche Anschluss, damit das Handy die Seite später ohne QR-Code wiederfindet.
const PORT: u16 = 48215;
const PAIR_TIME: Duration = Duration::from_secs(5 * 60);
/// So lange nach der letzten Nachricht gilt ein Handy noch als verbunden. Es meldet sich alle drei Sekunden.
const ALIVE: Duration = Duration::from_secs(12);
const CHUNK: usize = 2 * 1024 * 1024;
const FOLDER: &str = "Visual Connect Mobile";
/// So hiess der Ordner in 0.7.0.
const OLD_FOLDER: &str = "Visual Connect Smartphone";
const REST: &str = ".visual-connect-";
const MAX_RECEIVED: usize = 100;

type Key = [u8; 32];
type Id = [u8; 16];

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("Zufallszahlen fehlen");
    b
}

#[derive(Serialize, Deserialize, Clone)]
struct Phone {
    id: String,
    key: String,
    name: String,
    #[serde(default)]
    last_seen: u64,
    /// «Android», «iPhone» oder «iPad», soweit der Browser es verrät.
    #[serde(default)]
    system: String,
    /// Liegt für das Handy bereit.
    #[serde(default)]
    items: Vec<Item>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Item {
    id: String,
    name: String,
    size: u64,
    /// Entweder eine Datei auf diesem Computer oder ein Text.
    path: Option<PathBuf>,
    text: Option<String>,
    #[serde(default)]
    taken: bool,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    pub id: String,
    phone: String,
    pub name: String,
    size: u64,
    path: Option<PathBuf>,
    text: Option<String>,
    time: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    phones: Vec<Phone>,
    received: VecDeque<Received>,
}

struct Pair {
    id: Id,
    key: Key,
    until: Instant,
    request: Option<Ask>,
    /// Nichts, solange der Mensch noch nicht entschieden hat. Danach das Handy oder die Ablehnung.
    answer: Option<Option<Phone>>,
}

struct Ask {
    /// Kennung des Browsers, der den Code zuerst benutzt hat. Alle anderen werden abgewiesen.
    client: String,
    code: String,
    system: String,
    known: Option<String>,
}

struct Upload {
    phone: String,
    key: (String, u64, u64),
    name: String,
    temp: PathBuf,
    size: u64,
    done: u64,
    modified: u64,
    last: Instant,
}

#[derive(Default)]
struct Session {
    tokens: VecDeque<String>,
    /// Schon gesehene Nachrichten. Eine Kopie davon wird nicht nochmals ausgeführt.
    seen: HashSet<[u8; 24]>,
    alive: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    saved: Saved,
    pair: Option<Pair>,
    sessions: HashMap<String, Session>,
    uploads: HashMap<String, Upload>,
    port: Option<u16>,
    notified: Option<Instant>,
}

pub enum Event {
    Changed,
    Received { phone: String, name: String, size: u64 },
}

type Assets = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

pub struct Phones {
    inner: Mutex<Inner>,
    file: PathBuf,
    folder: PathBuf,
    computer: String,
    assets: Assets,
    notify: Box<dyn Fn(Event) + Send + Sync>,
}

// ---------- Was die Oberfläche sieht ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    phones: Vec<PhoneInfo>,
    pairing: Option<Pairing>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PhoneInfo {
    id: String,
    name: String,
    system: String,
    connected: bool,
    last_seen: u64,
    folder: String,
    items: Vec<ItemInfo>,
    received: Vec<Received>,
    uploads: Vec<UploadInfo>,
}

#[derive(Serialize)]
struct ItemInfo {
    id: String,
    name: String,
    size: u64,
    text: Option<String>,
    taken: bool,
}

#[derive(Serialize)]
struct UploadInfo {
    name: String,
    size: u64,
    done: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pairing {
    /// Zeilen des QR-Codes, «1» ist dunkel.
    code: Vec<String>,
    url: String,
    seconds: u64,
    ask: Option<AskInfo>,
}

#[derive(Serialize)]
struct AskInfo {
    code: String,
    system: String,
    known: Option<String>,
}

// ---------- Verschlüsselung ----------

const TO_COMPUTER: u8 = 1;
const TO_PHONE: u8 = 2;

fn extra(direction: u8, id: &[u8], nonce: &[u8]) -> Vec<u8> {
    [&[direction], id, nonce].concat()
}

fn seal(key: &Key, id: &Id, question: &[u8], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; 24] = random();
    // Die Antwort gehört fest zu genau dieser Frage.
    let aad = extra(TO_PHONE, id, question);
    let text = XChaCha20Poly1305::new(key.into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &aad })
        .expect("Verschlüsseln geht immer");
    [&nonce[..], &text].concat()
}

/// Eine Nachricht besteht aus einem JSON-Kopf und, bei Dateien, einem Stück Inhalt.
fn pack(head: &Value, body: &[u8]) -> Vec<u8> {
    let head = head.to_string();
    [&(head.len() as u32).to_le_bytes()[..], head.as_bytes(), body].concat()
}

fn unpack(plain: &[u8]) -> Option<(Value, &[u8])> {
    let (len, rest) = plain.split_first_chunk::<4>()?;
    let (head, body) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    Some((serde_json::from_slice(head).ok()?, body))
}

fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    B64.decode(text).ok()?.try_into().ok()
}

// ---------- Namen ----------

/// Macht aus einem Dateinamen vom Handy einen, der auf jedem System geht und in seinem Ordner bleibt.
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String =
        last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    out = out.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    // Zu lange Namen kürzen, die Endung aber behalten.
    if out.len() > 180 {
        let (stem, end) = split_end(&out);
        let end = if end.len() > 20 { String::new() } else { end };
        let mut stem = stem;
        while stem.len() + end.len() > 180 {
            stem.pop();
        }
        out = stem + &end;
    }
    if safe_name(&out, true) { out } else { format!("Datei {out}").trim_end_matches(['.', ' ']).to_string() }
}

fn split_end(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].into(), name[i..].into()),
        _ => (name.into(), String::new()),
    }
}

/// Reserviert einen freien Namen: «Foto.jpg», sonst «Foto (2).jpg» und so weiter.
fn free_path(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, end) = split_end(name);
    for i in 1.. {
        let path = dir.join(if i == 1 { name.to_string() } else { format!("{stem} ({i}){end}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

impl Phones {
    pub fn new(
        config: &Path,
        downloads: &Path,
        computer: String,
        assets: Assets,
        notify: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Arc<Self> {
        let file = config.join("phones.json");
        let mut saved: Saved = std::fs::read(&file).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        let (old, new) = (downloads.join(OLD_FOLDER), downloads.join(FOLDER));
        // Ist gerade eine Datei daraus offen, klappt es unter Windows erst beim nächsten Start.
        let moved = old.is_dir() && !new.exists() && std::fs::rename(&old, &new).is_ok();
        let folder = if old.is_dir() && !new.exists() { old.clone() } else { new.clone() };
        if moved {
            let paths = saved.received.iter_mut().map(|r| &mut r.path);
            let paths = paths.chain(saved.phones.iter_mut().flat_map(|p| &mut p.items).map(|i| &mut i.path));
            for path in paths.flatten() {
                if let Ok(rest) = path.strip_prefix(&old) {
                    *path = new.join(rest);
                }
            }
        }
        let me = Phones {
            inner: Mutex::new(Inner { saved, ..Default::default() }),
            file,
            folder,
            computer,
            assets,
            notify,
        };
        if moved {
            me.save(&me.lock());
        }
        me.clean_up();
        Arc::new(me)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reste von Übertragungen, die beim letzten Mal nicht fertig wurden.
    fn clean_up(&self) {
        for p in &self.lock().saved.phones {
            for e in std::fs::read_dir(self.folder.join(&p.name)).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().starts_with(REST) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    /// Die Datei enthält die Schlüssel der Handys. Nur der eigene Benutzer darf sie lesen.
    fn save(&self, inner: &Inner) {
        let Ok(data) = serde_json::to_vec_pretty(&inner.saved) else { return };
        let temp = self.file.with_extension("tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        if options.open(&temp).and_then(|mut f| f.write_all(&data)).is_ok() {
            let _ = std::fs::rename(&temp, &self.file);
        }
    }

    pub fn has_phones(&self) -> bool {
        !self.lock().saved.phones.is_empty()
    }

    pub fn info(&self, address: Option<IpAddr>) -> Info {
        let inner = self.lock();
        let phones = inner
            .saved
            .phones
            .iter()
            .map(|p| PhoneInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                system: p.system.clone(),
                connected: inner.sessions.get(&p.id).and_then(|s| s.alive).is_some_and(|t| t.elapsed() < ALIVE),
                last_seen: p.last_seen,
                folder: self.folder.join(&p.name).to_string_lossy().into_owned(),
                items: p
                    .items
                    .iter()
                    .map(|i| ItemInfo { id: i.id.clone(), name: i.name.clone(), size: i.size, text: i.text.clone(), taken: i.taken })
                    .collect(),
                received: inner.saved.received.iter().filter(|r| r.phone == p.id).cloned().collect(),
                uploads: inner
                    .uploads
                    .values()
                    .filter(|u| u.phone == p.id && u.last.elapsed() < Duration::from_secs(60))
                    .map(|u| UploadInfo { name: u.name.clone(), size: u.size, done: u.done })
                    .collect(),
            })
            .collect();
        let pairing = inner.pair.as_ref().filter(|p| p.answer.is_none()).and_then(|p| {
            let left = p.until.saturating_duration_since(Instant::now());
            let (address, port) = (address?, inner.port?);
            let url = format!("http://{address}:{port}/#{}", B64.encode([&p.id[..], &p.key].concat()));
            let qr = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::L).ok()?;
            let code = qr
                .to_colors()
                .chunks(qr.width())
                .map(|row| row.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect())
                .collect();
            Some(Pairing {
                code,
                url,
                seconds: left.as_secs(),
                ask: p.request.as_ref().map(|r| AskInfo { code: r.code.clone(), system: r.system.clone(), known: r.known.clone() }),
            })
        });
        Info { phones, pairing }
    }

    // ---------- Vom Menschen am Computer ----------

    pub fn start_pairing(&self) {
        self.lock().pair =
            Some(Pair { id: random(), key: random(), until: Instant::now() + PAIR_TIME, request: None, answer: None });
    }

    pub fn stop_pairing(&self) {
        let mut inner = self.lock();
        // Hat das Handy schon eine Antwort, muss es sie noch abholen können.
        if inner.pair.as_ref().is_some_and(|p| p.answer.is_none()) {
            inner.pair = None;
        }
    }

    /// `known` ist ein Handy, das es schon gibt. Sonst entsteht mit `name` ein neues.
    pub fn answer(&self, allow: bool, known: Option<String>, name: &str) -> Result<Option<String>, String> {
        let mut inner = self.lock();
        let gone = || tr!("Das Gerät wartet nicht mehr. Zeige einen neuen Code.", "The device is no longer waiting. Show a new code.");
        if inner.pair.as_ref().is_none_or(|p| p.request.is_none() || p.answer.is_some()) {
            return Err(gone());
        }
        if !allow {
            inner.pair.as_mut().ok_or_else(gone)?.answer = Some(None);
            return Ok(None);
        }
        let key = B64.encode(random::<32>());
        let system = inner.pair.as_ref().and_then(|p| p.request.as_ref()).map(|r| r.system.clone()).unwrap_or_default();
        let phone = if let Some(id) = known {
            inner.sessions.remove(&id);
            let p = inner.saved.phones.iter_mut().find(|p| p.id == id).ok_or_else(gone)?;
            // Ein neuer Schlüssel. Der alte gilt ab jetzt nicht mehr.
            p.key = key;
            p.system = system;
            p.clone()
        } else {
            let name = name.trim();
            if !safe_name(name, true) || name.starts_with('.') || name.len() > 60 {
                return Err(tr!("Dieser Name geht nicht. Nimm einen kurzen Namen ohne Sonderzeichen.", "This name does not work. Choose a short name without special characters."));
            }
            if inner.saved.phones.iter().any(|p| p.name.to_lowercase() == name.to_lowercase()) {
                return Err(tr!("«{name}» gibt es schon. Nimm einen anderen Namen, oder klicke auf «Dieses Gerät war schon einmal verbunden».", "“{name}” already exists. Choose another name, or click “This device was connected before”."));
            }
            let p = Phone { id: B64.encode(random::<16>()), key, name: name.into(), last_seen: 0, system, items: vec![] };
            inner.saved.phones.push(p.clone());
            p
        };
        let id = phone.id.clone();
        inner.pair.as_mut().ok_or_else(gone)?.answer = Some(Some(phone));
        self.save(&inner);
        Ok(Some(id))
    }

    /// Der Ordner mit den Dateien bleibt, nur der Zugriff ist weg.
    pub fn remove(&self, id: &str) {
        let mut inner = self.lock();
        inner.saved.phones.retain(|p| p.id != id);
        inner.saved.received.retain(|r| r.phone != id);
        inner.sessions.remove(id);
        inner.uploads.retain(|_, u| {
            if u.phone == id {
                let _ = std::fs::remove_file(&u.temp);
            }
            u.phone != id
        });
        self.save(&inner);
    }

    pub fn offer(&self, id: &str, paths: &[String], text: Option<String>) -> Result<(), String> {
        let mut items = vec![];
        for p in paths {
            let path = PathBuf::from(p);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let meta = std::fs::metadata(&path).map_err(|e| tr!("«{name}» lässt sich nicht lesen: {e}", "“{name}” cannot be read: {e}"))?;
            if !meta.is_file() {
                return Err(tr!("«{name}» ist ein Ordner. An Mobilgeräte gehen nur einzelne Dateien.", "“{name}” is a folder. Only single files can be sent to a mobile device."));
            }
            items.push(Item { id: B64.encode(random::<9>()), name, size: meta.len(), path: Some(path), text: None, taken: false });
        }
        if let Some(text) = text {
            inbox::check(&text)?;
            items.push(Item { id: B64.encode(random::<9>()), name: String::new(), size: 0, path: None, text: Some(text), taken: false });
        }
        let mut inner = self.lock();
        if let Some(p) = inner.saved.phones.iter_mut().find(|p| p.id == id) {
            items.append(&mut p.items);
            p.items = items;
        }
        self.save(&inner);
        Ok(())
    }

    /// Nimmt etwas aus einer der beiden Listen. Dateien werden dabei nie gelöscht.
    pub fn forget(&self, item: &str) {
        let mut inner = self.lock();
        for p in &mut inner.saved.phones {
            p.items.retain(|i| i.id != item);
        }
        inner.saved.received.retain(|r| r.id != item);
        self.save(&inner);
    }

    /// Leert eine der beiden Listen eines Geräts.
    pub fn clear(&self, id: &str, received: bool) {
        let mut inner = self.lock();
        if received {
            inner.saved.received.retain(|r| r.phone != id);
        } else if let Some(p) = inner.saved.phones.iter_mut().find(|p| p.id == id) {
            p.items.clear();
        }
        self.save(&inner);
    }

    pub fn received_path(&self, item: &str) -> Option<PathBuf> {
        self.lock().saved.received.iter().find(|r| r.id == item)?.path.clone()
    }

    pub fn folder_of(&self, id: &str) -> Option<PathBuf> {
        let inner = self.lock();
        let dir = self.folder.join(&inner.saved.phones.iter().find(|p| p.id == id)?.name);
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    // ---------- Vom Handy ----------

    fn changed(&self) {
        (self.notify)(Event::Changed);
    }

    /// Bei laufenden Übertragungen nicht jedes Stück einzeln melden.
    fn progressed(&self) {
        let mut inner = self.lock();
        if inner.notified.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            return;
        }
        inner.notified = Some(Instant::now());
        drop(inner);
        self.changed();
    }

    /// Antwortet nur auf Nachrichten, die mit einem gültigen Schlüssel verschlüsselt sind.
    fn message(&self, data: &[u8]) -> Option<Vec<u8>> {
        let (id, rest) = data.split_first_chunk::<16>()?;
        let (nonce, text) = rest.split_first_chunk::<24>()?;
        let name = B64.encode(id);
        let (key, pairing) = {
            let inner = self.lock();
            match &inner.pair {
                Some(p) if p.id == *id => (p.key, true),
                _ => (decode(&inner.saved.phones.iter().find(|p| p.id == name)?.key)?, false),
            }
        };
        let aad = extra(TO_COMPUTER, id, &[]);
        let plain = XChaCha20Poly1305::new((&key).into())
            .decrypt(XNonce::from_slice(nonce), Payload { msg: text, aad: &aad })
            .ok()?;
        let (head, body) = unpack(&plain)?;
        let (head, body) = if pairing {
            (self.pair_message(&head), vec![])
        } else {
            match self.phone_message(&name, nonce, &head, body) {
                Ok(answer) => answer,
                Err(e) => (json!({ "error": e }), vec![]),
            }
        };
        Some(seal(&key, id, nonce, &pack(&head, &body)))
    }

    fn pair_message(&self, head: &Value) -> Value {
        let text = |k: &str| head[k].as_str().unwrap_or("").chars().take(60).collect::<String>();
        let client = text("client");
        let mut inner = self.lock();
        let known = head["phone"].as_str().and_then(|id| inner.saved.phones.iter().find(|p| p.id == id)).map(|p| p.id.clone());
        let Some(pair) = &mut inner.pair else { return json!({ "state": "used" }) };
        if pair.answer.is_none() && Instant::now() > pair.until {
            return json!({ "state": "old" });
        }
        let mut fresh = false;
        let ask = pair.request.get_or_insert_with(|| {
            fresh = true;
            let n = u32::from_le_bytes(random()) % 10_000;
            Ask { client: client.clone(), code: format!("{n:04}"), system: text("system"), known }
        });
        if ask.client != client {
            return json!({ "state": "used" });
        }
        let answer = match &pair.answer {
            None => json!({ "state": "waiting", "code": ask.code, "computer": self.computer }),
            Some(None) => json!({ "state": "denied" }),
            Some(Some(p)) => json!({ "state": "ok", "id": p.id, "key": p.key }),
        };
        drop(inner);
        if fresh {
            self.changed();
        }
        answer
    }

    fn phone_message(&self, id: &str, nonce: &[u8; 24], head: &Value, body: &[u8]) -> Result<(Value, Vec<u8>), String> {
        let op = head["op"].as_str().unwrap_or("");
        let text = |k: &str| head[k].as_str().unwrap_or("").to_string();
        let number = |k: &str| head[k].as_u64().unwrap_or(0);
        let woke = {
            let mut inner = self.lock();
            // Das Handy hat seinen Schlüssel bekommen, der QR-Code ist damit verbraucht.
            if inner.pair.as_ref().is_some_and(|p| matches!(&p.answer, Some(Some(x)) if x.id == id)) {
                inner.pair = None;
            }
            let session = inner.sessions.entry(id.to_string()).or_default();
            let woke = session.alive.is_none_or(|t| t.elapsed() >= ALIVE);
            if op == "open" {
                let system: String = text("system").chars().take(20).collect();
                let token = B64.encode(random::<16>());
                session.tokens.push_back(token.clone());
                if session.tokens.len() > 4 {
                    session.tokens.pop_front();
                }
                // Geräte aus 0.7.0 haben diese Angabe noch nicht.
                let phone = inner.saved.phones.iter_mut().find(|p| p.id == id);
                if let Some(p) = phone.filter(|p| !system.is_empty() && p.system != system) {
                    p.system = system;
                    self.save(&inner);
                }
                return Ok((json!({ "token": token, "computer": self.computer, "chunk": CHUNK }), vec![]));
            }
            if !session.tokens.contains(&text("token")) || !session.seen.insert(*nonce) {
                return Ok((json!({ "state": "reopen" }), vec![]));
            }
            // Kopien alter Nachrichten scheitern auch nach dem Leeren, weil dann ein neuer Token nötig ist.
            if session.seen.len() > 200_000 {
                session.seen.clear();
                session.tokens.clear();
            }
            session.alive = Some(Instant::now());
            let now = inbox::now();
            let mut keep = false;
            if let Some(p) = inner.saved.phones.iter_mut().find(|p| p.id == id) {
                keep = now / 60_000 != p.last_seen / 60_000;
                p.last_seen = now;
            }
            // Einmal pro Minute genügt, damit die Zeit auch nach einem Neustart stimmt.
            if keep {
                self.save(&inner);
            }
            woke
        };
        if woke {
            self.changed();
        }
        match op {
            "list" => {
                let inner = self.lock();
                let phone = inner.saved.phones.iter().find(|p| p.id == id);
                let items: Vec<Value> = phone
                    .into_iter()
                    .flat_map(|p| &p.items)
                    .map(|i| json!({ "id": i.id, "name": i.name, "size": i.size, "text": i.text, "taken": i.taken }))
                    .collect();
                Ok((json!({ "items": items }), vec![]))
            }
            "text" => {
                let text = text("text");
                inbox::check(&text)?;
                self.received(id, "", 0, None, Some(text));
                Ok((json!({}), vec![]))
            }
            "start" => self.upload_start(id, &text("name"), number("size"), number("modified")).map(|v| (v, vec![])),
            "chunk" => self.upload_chunk(id, &text("upload"), number("offset"), body).map(|v| (v, vec![])),
            "get" => self.read_item(id, &text("item"), number("offset")),
            // Ohne `item` alles, was schon abgeholt ist. Dateien werden dabei nie gelöscht.
            "forget" => {
                let mut inner = self.lock();
                if let Some(p) = inner.saved.phones.iter_mut().find(|p| p.id == id) {
                    match head["item"].as_str() {
                        Some(item) => p.items.retain(|i| i.id != item),
                        None => p.items.retain(|i| !i.taken),
                    }
                }
                self.save(&inner);
                drop(inner);
                self.changed();
                Ok((json!({}), vec![]))
            }
            "taken" => {
                let mut inner = self.lock();
                let phone = inner.saved.phones.iter_mut().find(|p| p.id == id);
                if let Some(i) = phone.and_then(|p| p.items.iter_mut().find(|i| i.id == text("item"))) {
                    i.taken = true;
                }
                self.save(&inner);
                drop(inner);
                self.changed();
                Ok((json!({}), vec![]))
            }
            _ => Err("?".into()),
        }
    }

    fn received(&self, phone: &str, name: &str, size: u64, path: Option<PathBuf>, text: Option<String>) {
        let mut inner = self.lock();
        let entry = Received { id: B64.encode(random::<9>()), phone: phone.into(), name: name.into(), size, path, text, time: inbox::now() };
        inner.saved.received.push_front(entry);
        inner.saved.received.truncate(MAX_RECEIVED);
        self.save(&inner);
        drop(inner);
        (self.notify)(Event::Received { phone: phone.into(), name: name.into(), size });
    }

    /// Kennt der Computer die Datei schon von einem Unterbruch her, geht es dort weiter.
    fn upload_start(&self, phone: &str, name: &str, size: u64, modified: u64) -> Result<Value, String> {
        let dir = self.folder_of(phone).ok_or_else(|| tr!("Der Ordner für dieses Gerät lässt sich nicht erstellen.", "The folder for this device cannot be created."))?;
        let name = clean_name(name);
        let key = (name.clone(), size, modified);
        let mut inner = self.lock();
        if let Some((id, u)) = inner.uploads.iter().find(|(_, u)| u.phone == phone && u.key == key) {
            return Ok(json!({ "upload": id, "offset": u.done }));
        }
        let id = B64.encode(random::<9>());
        let temp = dir.join(format!("{REST}{id}.teil"));
        std::fs::File::create(&temp).map_err(|e| e.to_string())?;
        inner.uploads.insert(id.clone(), Upload { phone: phone.into(), key, name, temp, size, done: 0, modified, last: Instant::now() });
        Ok(json!({ "upload": id, "offset": 0 }))
    }

    fn upload_chunk(&self, phone: &str, id: &str, offset: u64, body: &[u8]) -> Result<Value, String> {
        let lost = || tr!("Diese Übertragung gibt es nicht mehr. Bitte nochmals senden.", "This transfer no longer exists. Please send again.");
        let (temp, size, done) = {
            let inner = self.lock();
            let u = inner.uploads.get(id).filter(|u| u.phone == phone).ok_or_else(lost)?;
            (u.temp.clone(), u.size, u.done)
        };
        // Kam nur die Antwort nicht an, schickt das Handy das Stück nochmals. Dann gilt der Stand hier.
        if offset != done {
            return Ok(json!({ "offset": done }));
        }
        let next = done + body.len() as u64;
        if next > size || (body.is_empty() && size > 0) {
            return Err(lost());
        }
        let mut file = std::fs::OpenOptions::new().write(true).open(&temp).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        file.write_all(body).map_err(|e| tr!("Speichern hat nicht geklappt: {e}", "Saving did not work: {e}"))?;
        if next < size {
            if let Some(u) = self.lock().uploads.get_mut(id) {
                u.done = next;
                u.last = Instant::now();
            }
            self.progressed();
            return Ok(json!({ "offset": next }));
        }
        let u = self.lock().uploads.remove(id).ok_or_else(lost)?;
        if u.modified > 0 {
            let _ = file.set_modified(UNIX_EPOCH + Duration::from_millis(u.modified.min(1 << 44)));
        }
        drop(file);
        let path = free_path(temp.parent().unwrap_or(&self.folder), &u.name)
            .and_then(|p| std::fs::rename(&temp, &p).map(|()| p))
            .map_err(|e| e.to_string())?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.received(phone, &name, size, Some(path), None);
        Ok(json!({ "offset": next, "name": name }))
    }

    /// Das Handy kann nur holen, was ausdrücklich bereitgelegt wurde.
    fn read_item(&self, phone: &str, item: &str, offset: u64) -> Result<(Value, Vec<u8>), String> {
        let gone = || tr!("Diese Datei gibt es nicht mehr.", "This file no longer exists.");
        let path = {
            let inner = self.lock();
            let phone = inner.saved.phones.iter().find(|p| p.id == phone).ok_or_else(gone)?;
            phone.items.iter().find(|i| i.id == item).and_then(|i| i.path.clone()).ok_or_else(gone)?
        };
        let mut file = std::fs::File::open(path).map_err(|_| gone())?;
        let size = file.metadata().map_err(|_| gone())?.len();
        file.seek(SeekFrom::Start(offset)).map_err(|_| gone())?;
        let mut data = vec![];
        file.take(CHUNK as u64).read_to_end(&mut data).map_err(|e| e.to_string())?;
        Ok((json!({ "size": size }), data))
    }

    // ---------- Server ----------

    /// Beginnt zu lauschen, falls es noch nicht läuft.
    pub async fn listen(self: &Arc<Self>) -> Result<(), String> {
        if self.lock().port.is_some() {
            return Ok(());
        }
        let listener = match tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await {
            Ok(l) => l,
            Err(_) => tokio::net::TcpListener::bind(("0.0.0.0", 0))
                .await
                .map_err(|e| tr!("Die Seite für Mobilgeräte lässt sich nicht starten: {e}", "The page for mobile devices cannot be started: {e}"))?,
        };
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        {
            let mut inner = self.lock();
            if inner.port.is_some() {
                return Ok(());
            }
            inner.port = Some(port);
        }
        let me = self.clone();
        let slots = Arc::new(tokio::sync::Semaphore::new(64));
        tokio::spawn(async move {
            loop {
                let Ok(slot) = slots.clone().acquire_owned().await else { return };
                let Ok((stream, from)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                // Nur das Heimnetz. Aus dem Internet antwortet die Seite nie.
                if !matches!(from.ip(), IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() || ip.is_link_local()) {
                    continue;
                }
                let me = me.clone();
                tokio::spawn(async move {
                    let _slot = slot;
                    let service = hyper::service::service_fn(move |r| {
                        let me = me.clone();
                        async move { Ok::<_, std::convert::Infallible>(me.respond(r).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(30))
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(())
    }

    async fn respond(self: Arc<Self>, r: Request<Incoming>) -> Response<Full<Bytes>> {
        let answer = |status, kind: &str, body: Vec<u8>| {
            Response::builder()
                .status(status)
                .header("content-type", kind)
                .header("cache-control", "no-store")
                .header("referrer-policy", "no-referrer")
                .header("x-content-type-options", "nosniff")
                .header(
                    "content-security-policy",
                    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
                     img-src 'self' data: blob:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
                )
                .body(Full::new(Bytes::from(body)))
                .unwrap_or_default()
        };
        let path = r.uri().path().to_string();
        if r.method() == Method::POST && path == "/m" {
            let wait = Limited::new(r.into_body(), CHUNK + 64 * 1024).collect();
            let Ok(Ok(body)) = tokio::time::timeout(Duration::from_secs(60), wait).await else {
                return answer(StatusCode::BAD_REQUEST, "text/plain", vec![]);
            };
            let body = body.to_bytes();
            let me = self.clone();
            let done = tokio::task::spawn_blocking(move || me.message(&body)).await;
            return match done {
                Ok(Some(data)) => answer(StatusCode::OK, "application/octet-stream", data),
                _ => answer(StatusCode::FORBIDDEN, "text/plain", vec![]),
            };
        }
        let file = match path.as_str() {
            "/" => "phone.html",
            p if p.starts_with("/assets/") && !p.contains("..") => &path[1..],
            _ => "",
        };
        let kind = match file.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript",
            "css" => "text/css",
            "woff2" => "font/woff2",
            "svg" => "image/svg+xml",
            _ => return answer(StatusCode::NOT_FOUND, "text/plain", vec![]),
        };
        match (r.method() == Method::GET).then(|| (self.assets)(file)).flatten() {
            Some(data) => answer(StatusCode::OK, kind, data),
            None => answer(StatusCode::NOT_FOUND, "text/plain", vec![]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Client {
        id: Id,
        key: Key,
        token: String,
    }

    impl Client {
        fn raw(&self, head: Value, body: &[u8]) -> Vec<u8> {
            let nonce: [u8; 24] = random();
            let aad = extra(TO_COMPUTER, &self.id, &[]);
            let text = XChaCha20Poly1305::new((&self.key).into())
                .encrypt(XNonce::from_slice(&nonce), Payload { msg: &pack(&head, body), aad: &aad })
                .unwrap();
            [&self.id[..], &nonce, &text].concat()
        }
        fn read(&self, question: &[u8], answer: &[u8]) -> (Value, Vec<u8>) {
            let aad = extra(TO_PHONE, &self.id, &question[16..40]);
            let plain = XChaCha20Poly1305::new((&self.key).into())
                .decrypt(XNonce::from_slice(&answer[..24]), Payload { msg: &answer[24..], aad: &aad })
                .unwrap();
            let (h, b) = unpack(&plain).unwrap();
            (h, b.to_vec())
        }
        fn ask(&self, p: &Phones, mut head: Value, body: &[u8]) -> (Value, Vec<u8>) {
            head["token"] = json!(self.token);
            let q = self.raw(head, body);
            self.read(&q, &p.message(&q).unwrap())
        }
    }

    fn phones(d: &Path) -> Arc<Phones> {
        Phones::new(d, d, "PC".into(), Box::new(|f| (f == "phone.html").then(|| b"seite".to_vec())), Box::new(|_| {}))
    }

    fn pair_client(p: &Phones) -> Client {
        p.start_pairing();
        let inner = p.lock();
        let pair = inner.pair.as_ref().unwrap();
        Client { id: pair.id, key: pair.key, token: String::new() }
    }

    fn joined(p: &Phones, known: Option<String>, name: &str) -> Client {
        let c = pair_client(p);
        assert_eq!(c.ask(p, json!({ "client": "a", "system": "Android" }), &[]).0["state"], "waiting");
        p.answer(true, known, name).unwrap();
        let ok = c.ask(p, json!({ "client": "a" }), &[]).0;
        let mut c = Client { id: decode(ok["id"].as_str().unwrap()).unwrap(), key: decode(ok["key"].as_str().unwrap()).unwrap(), token: String::new() };
        c.token = c.ask(p, json!({ "op": "open" }), &[]).0["token"].as_str().unwrap().into();
        c
    }

    fn send(p: &Phones, c: &Client, name: &str, data: &[u8]) -> Value {
        let s = c.ask(p, json!({ "op": "start", "name": name, "size": data.len(), "modified": 1_700_000_000_000u64 }), &[]).0;
        c.ask(p, json!({ "op": "chunk", "upload": s["upload"], "offset": 0 }), data).0
    }

    #[test]
    fn pairing_needs_consent_and_works_once() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let c = pair_client(&p);
        let first = c.ask(&p, json!({ "client": "a", "system": "Android" }), &[]).0;
        assert_eq!(first["state"], "waiting");
        assert_eq!(first["code"].as_str().unwrap().len(), 4);
        // Ein zweites Gerät mit dem gleichen QR-Code wird abgewiesen.
        assert_eq!(c.ask(&p, json!({ "client": "b" }), &[]).0["state"], "used");
        assert!(p.answer(true, None, "../x").is_err());
        p.answer(false, None, "").unwrap();
        assert_eq!(c.ask(&p, json!({ "client": "a" }), &[]).0["state"], "denied");
        assert!(!p.has_phones());
        // Ein alter Code gilt nicht mehr.
        let c = pair_client(&p);
        p.lock().pair.as_mut().unwrap().until = Instant::now() - Duration::from_secs(1);
        assert_eq!(c.ask(&p, json!({ "client": "a" }), &[]).0["state"], "old");
        // Falscher Schlüssel: keine Antwort.
        let wrong = Client { id: c.id, key: [7; 32], token: String::new() };
        assert!(p.message(&wrong.raw(json!({}), &[])).is_none());
        assert!(p.message(b"kurz").is_none());
    }

    #[test]
    fn same_phone_keeps_its_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let c = joined(&p, None, "Fold6");
        let dir = d.path().join(FOLDER).join("Fold6");
        assert_eq!(send(&p, &c, "Foto.jpg", b"eins")["name"], "Foto.jpg");
        assert_eq!(send(&p, &c, "Foto.jpg", b"zwei!")["name"], "Foto (2).jpg");
        assert_eq!(send(&p, &c, "../../böse.txt", b"x")["name"], "böse.txt");
        assert_eq!(send(&p, &c, "leer", b"")["name"], "leer");
        assert_eq!(std::fs::read(dir.join("Foto.jpg")).unwrap(), b"eins");
        // Nach einem Neustart der App und mit einem neuen QR-Code: gleicher Ordner, alter Schlüssel ungültig.
        let p = phones(d.path());
        let id = p.info(None).phones[0].id.clone();
        let again = joined(&p, Some(id), "");
        assert!(p.message(&c.raw(json!({ "op": "open" }), &[])).is_none());
        assert_eq!(send(&p, &again, "Foto.jpg", b"drei")["name"], "Foto (3).jpg");
        assert_eq!(std::fs::read_dir(d.path().join(FOLDER)).unwrap().count(), 1);
        assert!(p.start_and_answer_twice("fold6").is_err());
        assert_eq!(p.info(None).phones[0].received.len(), 5);
        p.remove(&B64.encode(again.id));
        assert!(p.message(&again.raw(json!({ "op": "open" }), &[])).is_none());
        assert!(dir.join("Foto.jpg").exists());
    }

    impl Phones {
        fn start_and_answer_twice(&self, name: &str) -> Result<Option<String>, String> {
            let c = pair_client(self);
            c.ask(self, json!({ "client": "z" }), &[]);
            self.answer(true, None, name)
        }
    }

    #[test]
    fn uploads_continue_and_copies_are_ignored() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let c = joined(&p, None, "iPhone");
        let start = json!({ "op": "start", "name": "a.mov", "size": 6, "modified": 5 });
        let s = c.ask(&p, start.clone(), &[]).0;
        assert_eq!(c.ask(&p, json!({ "op": "chunk", "upload": s["upload"], "offset": 0 }), b"abc").0["offset"], 3);
        // Das gleiche Stück nochmals ändert nichts.
        assert_eq!(c.ask(&p, json!({ "op": "chunk", "upload": s["upload"], "offset": 0 }), b"abc").0["offset"], 3);
        assert_eq!(c.ask(&p, start, &[]).0["offset"], 3);
        assert_eq!(c.ask(&p, json!({ "op": "chunk", "upload": s["upload"], "offset": 3 }), b"def").0["name"], "a.mov");
        assert_eq!(std::fs::read(d.path().join(FOLDER).join("iPhone/a.mov")).unwrap(), b"abcdef");
        // Eine mitgeschnittene Nachricht wirkt kein zweites Mal.
        let q = c.raw(json!({ "op": "text", "text": "hallo", "token": c.token }), &[]);
        p.message(&q).unwrap();
        assert_eq!(c.read(&q, &p.message(&q).unwrap()).0["state"], "reopen");
        assert_eq!(p.info(None).phones[0].received.iter().filter(|r| r.text.is_some()).count(), 1);
    }

    #[test]
    fn phone_gets_only_what_is_offered() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let c = joined(&p, None, "Fold6");
        let id = B64.encode(c.id);
        let big: Vec<u8> = (0..CHUNK + 10).map(|i| i as u8).collect();
        std::fs::write(d.path().join("Plan.pdf"), &big).unwrap();
        p.offer(&id, &[d.path().join("Plan.pdf").to_str().unwrap().into()], Some("https://example.com".into())).unwrap();
        assert!(p.offer(&id, &[d.path().to_str().unwrap().into()], None).is_err());
        let list = c.ask(&p, json!({ "op": "list" }), &[]).0["items"].clone();
        assert_eq!(list[1]["text"], "https://example.com");
        assert!(list[0].get("path").is_none());
        let get = |offset| c.ask(&p, json!({ "op": "get", "item": list[0]["id"], "offset": offset }), &[]).1;
        assert_eq!([get(0), get(CHUNK)].concat(), big);
        assert!(c.ask(&p, json!({ "op": "get", "item": "/etc/passwd", "offset": 0 }), &[]).0["error"].is_string());
    }

    #[test]
    fn lists_can_be_tidied_from_both_sides() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let (a, b) = (joined(&p, None, "Fold6"), joined(&p, None, "iPad"));
        let (ida, idb) = (B64.encode(a.id), B64.encode(b.id));
        for text in ["eins", "zwei", "drei"] {
            p.offer(&ida, &[], Some(text.into())).unwrap();
        }
        p.offer(&idb, &[], Some("bleibt".into())).unwrap();
        let list = |c: &Client| c.ask(&p, json!({ "op": "list" }), &[]).0["items"].as_array().unwrap().clone();
        // Ein Gerät kommt nicht an die Liste eines anderen.
        b.ask(&p, json!({ "op": "forget", "item": list(&a)[0]["id"] }), &[]);
        assert_eq!(list(&a).len(), 3);
        a.ask(&p, json!({ "op": "forget", "item": list(&a)[0]["id"] }), &[]);
        a.ask(&p, json!({ "op": "taken", "item": list(&a)[0]["id"] }), &[]);
        a.ask(&p, json!({ "op": "forget" }), &[]);
        assert_eq!(list(&a).len(), 1);
        assert_eq!(list(&a)[0]["text"], "eins");
        send(&p, &a, "x.txt", b"x");
        send(&p, &b, "x.txt", b"x");
        p.clear(&ida, true);
        p.clear(&ida, false);
        let info = p.info(None);
        assert_eq!((info.phones[0].items.len(), info.phones[0].received.len()), (0, 0));
        assert_eq!((info.phones[1].items.len(), info.phones[1].received.len()), (1, 1));
        assert!(d.path().join(FOLDER).join("Fold6/x.txt").exists());
    }

    #[test]
    fn old_folder_is_renamed_once() {
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        let c = joined(&p, None, "Fold6");
        send(&p, &c, "Foto.jpg", b"x");
        assert_eq!(p.info(None).phones[0].system, "Android");
        // Zurück auf den Stand von 0.7.0.
        std::fs::rename(d.path().join(FOLDER), d.path().join(OLD_FOLDER)).unwrap();
        let json = std::fs::read_to_string(d.path().join("phones.json")).unwrap();
        let json = json.replace(FOLDER, OLD_FOLDER).replace("\"system\": \"Android\",", "");
        std::fs::write(d.path().join("phones.json"), json).unwrap();
        let p = phones(d.path());
        let item = p.info(None).phones[0].received[0].id.clone();
        assert_eq!(p.received_path(&item).unwrap(), d.path().join(FOLDER).join("Fold6/Foto.jpg"));
        assert!(p.received_path(&item).unwrap().exists() && !d.path().join(OLD_FOLDER).exists());
        assert_eq!(p.info(None).phones[0].system, "");
        c.ask(&p, json!({ "op": "open", "system": "Android" }), &[]);
        assert_eq!(p.info(None).phones[0].system, "Android");
    }

    #[test]
    fn names_from_phones() {
        assert_eq!(clean_name("IMG 1.jpg"), "IMG 1.jpg");
        assert_eq!(clean_name("C:\\x\\..\\a:b?.txt"), "a_b_.txt");
        assert_eq!(clean_name("..."), "Datei");
        assert_eq!(clean_name("NUL"), "Datei NUL");
        assert_eq!(clean_name(".htaccess"), "htaccess");
        let long = clean_name(&("ä".repeat(300) + ".jpeg"));
        assert!(long.len() <= 180 && long.ends_with("ä.jpeg"));
    }

    #[tokio::test]
    async fn serves_page_and_nothing_else() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let d = tempfile::tempdir().unwrap();
        let p = phones(d.path());
        p.listen().await.unwrap();
        let port = p.lock().port.unwrap();
        let get = |path: &'static str| async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(format!("{path} HTTP/1.1\r\nhost: x\r\nconnection: close\r\ncontent-length: 0\r\n\r\n").as_bytes()).await.unwrap();
            let mut t = String::new();
            s.read_to_string(&mut t).await.unwrap();
            t
        };
        assert!(get("GET /").await.contains("seite"));
        assert!(get("GET /index.html").await.starts_with("HTTP/1.1 404"));
        assert!(get("GET /assets/../index.html").await.starts_with("HTTP/1.1 404"));
        assert!(get("POST /m").await.starts_with("HTTP/1.1 403"));
    }
}
