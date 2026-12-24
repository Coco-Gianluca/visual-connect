//! Dateien ansehen und in beide Richtungen übertragen.
use crate::session::Connection;
use russh_sftp::client::{error::Error as SftpError, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt, SeekFrom};
use tokio::task::JoinSet;

/// Nicht jedes Stück einzeln melden, sonst bremst die Anzeige die Übertragung.
const REPORT_EVERY: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 120 });

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub hidden: bool,
    /// Letzte Änderung in Sekunden seit 1970.
    pub modified: Option<u64>,
}

#[derive(Serialize, Debug)]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    /// Wurde der Pfad einer Datei geöffnet, steht hier ihr Name.
    pub select: Option<String>,
    pub entries: Vec<Entry>,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Send,
    Fetch,
}

#[derive(Deserialize, Clone)]
pub struct Source {
    pub dir: String,
    pub name: String,
}

#[derive(Deserialize)]
pub struct Order {
    pub direction: Direction,
    pub sources: Vec<Source>,
    /// Ordner auf der anderen Seite.
    pub target: String,
    pub overwrite: bool,
    /// Setzt eine unterbrochene Übertragung fort: Was schon ganz angekommen ist, wird ausgelassen.
    #[serde(default)]
    pub resume: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub file: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Report {
    Done { files: usize, skipped: usize },
    /// Am Ziel gibt es diese Namen schon. Es wurde noch nichts verändert.
    Exists { names: Vec<String> },
    /// Abgebrochen oder unterbrochen. `rest` ist die angefangene Datei am Ziel, mit ihr geht es später weiter.
    Stopped { files: usize, error: Option<String>, rest: Option<String> },
}

struct Item {
    from: String,
    /// Weg ab dem Startordner, zum Beispiel ["Fotos", "Sommer", "1.jpg"].
    parts: Vec<String>,
    is_dir: bool,
    size: u64,
    /// Letzte Änderung in Sekunden seit 1970, soweit bekannt.
    modified: Option<u32>,
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
}

fn no_access(path: &str, e: impl std::fmt::Display) -> String {
    tr!("«{path}» lässt sich nicht öffnen: {e}", "“{path}” cannot be opened: {e}")
}

fn not_found() -> String {
    tr!("Diesen Ordner gibt es hier nicht. Prüfe die Schreibweise.", "This folder does not exist here. Check the spelling.")
}

// ---------- Dieser Computer ----------

/// Macht aus einer Eingabe wie «~/Downloads», «C:» oder «"C:\\Meine Dateien"» einen vollen Pfad.
fn local_input(text: &str, home: &Path) -> Result<PathBuf, String> {
    let text = text.trim().trim_matches('"').trim();
    if text == "~" {
        return Ok(home.to_path_buf());
    }
    if let Some(rest) = text.strip_prefix("~/").or(text.strip_prefix("~\\")) {
        return Ok(home.join(rest));
    }
    if cfg!(windows) && text.len() == 2 && text.ends_with(':') {
        return Ok(PathBuf::from(format!("{text}\\")));
    }
    let path = PathBuf::from(text);
    if path.is_absolute() { Ok(path) } else { Ok(home.join(path)) }
}

pub fn list_local(path: Option<String>, home: &Path) -> Result<Listing, String> {
    if cfg!(windows) && path.as_deref() == Some("") {
        let entries = ('A'..='Z')
            .map(|c| format!("{c}:\\"))
            .filter(|d| Path::new(d).exists())
            .map(|name| Entry { name, is_dir: true, size: 0, hidden: false, modified: None })
            .collect();
        return Ok(Listing { path: String::new(), parent: None, select: None, entries });
    }
    let wanted = path.map_or(Ok(home.to_path_buf()), |p| local_input(&p, home))?;
    // Unter Windows ergäbe `canonicalize` die ungewohnte Form «\\\\?\\C:\\…».
    let full = if cfg!(windows) { std::path::absolute(&wanted) } else { std::fs::canonicalize(&wanted) }
        .map_err(|_| not_found())?;
    let meta = std::fs::metadata(&full).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => not_found(),
        _ => no_access(&full.to_string_lossy(), e),
    })?;
    let (dir, select) = match (meta.is_dir(), full.parent(), full.file_name()) {
        (false, Some(dir), Some(name)) => (dir.to_path_buf(), Some(name.to_string_lossy().into_owned())),
        _ => (full, None),
    };
    let path = dir.to_string_lossy().into_owned();
    let mut entries: Vec<Entry> =
        std::fs::read_dir(&dir).map_err(|e| no_access(&path, e))?.filter_map(|e| local_entry(&e.ok()?)).collect();
    sort(&mut entries);
    let parent = match dir.parent() {
        Some(p) => Some(p.to_string_lossy().into_owned()),
        None => cfg!(windows).then(String::new),
    };
    Ok(Listing { path, parent, select, entries })
}

fn local_entry(e: &std::fs::DirEntry) -> Option<Entry> {
    // Namen, die sich nicht als Text darstellen lassen, würden später nicht gefunden.
    let name = e.file_name().into_string().ok()?;
    // Ob etwas versteckt ist, steht bei Windows-Verweisen wie «Anwendungsdaten» am Verweis selbst.
    let hidden = name.starts_with('.') || system_hidden(&e.metadata().ok()?);
    let meta = std::fs::metadata(e.path()).ok()?;
    Some(Entry {
        name,
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        hidden,
        modified: meta.modified().ok().and_then(|t| Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs())),
    })
}

#[cfg(windows)]
fn system_hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0
}
#[cfg(not(windows))]
fn system_hidden(_: &std::fs::Metadata) -> bool {
    false
}

// ---------- Anderer Computer ----------

fn remote_join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') { format!("{dir}{name}") } else { format!("{dir}/{name}") }
}

fn remote_parent(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    let (head, _) = trimmed.rsplit_once('/')?;
    Some(if head.is_empty() {
        "/".into()
    } else if head.ends_with(':') {
        // Windows: Aus «/C:/Users» wird «/C:/».
        format!("{head}/")
    } else {
        head.into()
    })
}

/// Macht aus einer Eingabe den Pfad, den der andere Computer versteht. Ohne vollen Pfad gilt der Startordner.
fn remote_input(text: &str) -> String {
    let text = text.trim().trim_matches('"').trim();
    let text = text.strip_prefix('~').map(|t| t.trim_start_matches('/')).unwrap_or(text);
    let bytes = text.as_bytes();
    // «C:\\Users» heisst über SFTP «/C:/Users».
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let path = text.replace('\\', "/");
        return format!("/{}", if path.len() == 2 { path + "/" } else { path });
    }
    if text.is_empty() { ".".into() } else { text.into() }
}

pub async fn list_remote(sftp: &SftpSession, path: Option<String>) -> Result<Listing, String> {
    let wanted = remote_input(path.as_deref().unwrap_or(""));
    let failed = |path: &str, e: SftpError| match &e {
        SftpError::Status(s) if s.status_code == StatusCode::NoSuchFile => not_found(),
        _ => no_access(path, e),
    };
    let mut path = sftp.canonicalize(wanted.as_str()).await.map_err(|e| failed(&wanted, e))?.to_string();
    let mut select = None;
    if !sftp.metadata(path.as_str()).await.map_err(|e| failed(&path, e))?.is_dir() {
        if let (Some(parent), Some((_, name))) = (remote_parent(&path), path.rsplit_once('/')) {
            select = Some(name.to_string());
            path = parent;
        }
    }
    let mut entries = remote_entries(sftp, &path, true).await.map_err(|e| failed(&path, e))?;
    sort(&mut entries);
    Ok(Listing { parent: remote_parent(&path), path, select, entries })
}

/// Verknüpfungen werden aufgelöst oder, bei der Suche, ausgelassen.
async fn remote_entries(sftp: &SftpSession, path: &str, links: bool) -> Result<Vec<Entry>, SftpError> {
    let mut entries = vec![];
    for e in sftp.read_dir(path).await? {
        let name = e.file_name().to_string();
        let mut meta = e.metadata();
        if meta.is_symlink() {
            if !links {
                continue;
            }
            match sftp.metadata(remote_join(path, &name)).await {
                Ok(m) => meta = m,
                Err(_) => continue,
            }
        }
        let is_dir = meta.is_dir();
        entries.push(Entry {
            hidden: name.starts_with('.'),
            is_dir,
            size: if is_dir { 0 } else { meta.size.unwrap_or(0) },
            modified: meta.mtime.map(u64::from),
            name,
        });
    }
    Ok(entries)
}

// ---------- Suchen ----------

/// Mehr Treffer helfen niemandem weiter und machen die Liste langsam.
const MAX_HITS: usize = 500;

#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub dir: String,
    #[serde(flatten)]
    pub entry: Entry,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Found {
    /// Es gab mehr Treffer, als angezeigt werden.
    pub capped: bool,
    /// So viele Ordner liessen sich nicht öffnen.
    pub denied: usize,
}

pub struct Query {
    text: String,
    hidden: bool,
}

impl Query {
    pub fn new(text: &str, hidden: bool) -> Self {
        Query { text: text.trim().to_lowercase(), hidden }
    }

    /// Trennt den Inhalt eines Ordners in Treffer und Unterordner.
    fn split(&self, dir: &str, entries: Vec<Entry>, join: impl Fn(&str, &str) -> String) -> (Vec<Hit>, Vec<String>) {
        let visible: Vec<Entry> = entries.into_iter().filter(|e| self.hidden || !e.hidden).collect();
        let dirs = visible.iter().filter(|e| e.is_dir).map(|e| join(dir, &e.name)).collect();
        let hits = visible
            .into_iter()
            .filter(|e| e.name.to_lowercase().contains(&self.text))
            .map(|entry| Hit { dir: dir.into(), entry })
            .collect();
        (hits, dirs)
    }
}

/// Durchsucht erst die nahen, dann die tiefen Ordner und meldet Treffer laufend.
pub fn search_local(root: &str, query: &Query, go: &dyn Fn() -> bool, mut report: impl FnMut(Vec<Hit>)) -> Found {
    let mut found = Found::default();
    let mut todo = VecDeque::from([root.to_string()]);
    let mut count = 0;
    while let Some(dir) = todo.pop_front() {
        if !go() {
            break;
        }
        let Ok(list) = std::fs::read_dir(&dir) else {
            found.denied += 1;
            continue;
        };
        let entries = list
            .filter_map(|e| {
                let e = e.ok()?;
                // Verknüpfungen auslassen, sonst drehte sich die Suche im Kreis.
                if e.file_type().ok()?.is_symlink() { None } else { local_entry(&e) }
            })
            .collect();
        let join = |a: &str, b: &str| Path::new(a).join(b).to_string_lossy().into_owned();
        let (mut hits, dirs) = query.split(&dir, entries, join);
        todo.extend(dirs);
        if count + hits.len() > MAX_HITS {
            hits.truncate(MAX_HITS - count);
            found.capped = true;
        }
        count += hits.len();
        if !hits.is_empty() {
            report(hits);
        }
        if found.capped {
            break;
        }
    }
    found
}

pub async fn search_remote(
    c: Arc<Connection>,
    root: &str,
    query: &Query,
    go: &(dyn Fn() -> bool + Sync),
    mut report: impl FnMut(Vec<Hit>),
) -> Found {
    let mut found = Found::default();
    let mut todo = VecDeque::from([root.to_string()]);
    let mut jobs = JoinSet::new();
    let mut count = 0;
    loop {
        // Mehrere Ordner gleichzeitig, sonst kostet jeder einzelne einen Weg durchs Netz.
        while jobs.len() < 8 {
            let Some(dir) = todo.pop_front() else { break };
            let c = c.clone();
            jobs.spawn(async move {
                let list = remote_entries(&c.sftp, &dir, false).await;
                (dir, list)
            });
        }
        let Some(done) = jobs.join_next().await else { break };
        if !go() {
            break;
        }
        let Ok((dir, Ok(entries))) = done else {
            found.denied += 1;
            continue;
        };
        let (mut hits, dirs) = query.split(&dir, entries, remote_join);
        todo.extend(dirs);
        if count + hits.len() > MAX_HITS {
            hits.truncate(MAX_HITS - count);
            found.capped = true;
        }
        count += hits.len();
        if !hits.is_empty() {
            report(hits);
        }
        if found.capped {
            break;
        }
    }
    found
}

// ---------- Übertragen ----------

/// Ein Name vom anderen Computer darf nie aus dem Zielordner hinausführen.
pub fn safe_name(name: &str, windows: bool) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return false;
    }
    if !windows {
        return true;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    !device
        && !name.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        && !name.chars().any(|c| c < ' ')
        && !name.ends_with(['.', ' '])
}

fn check_name(name: &str) -> Result<(), String> {
    if safe_name(name, cfg!(windows)) {
        Ok(())
    } else {
        Err(tr!("Der Name «{name}» ist auf diesem Computer nicht erlaubt. Benenne die Datei zuerst um.", "The name “{name}” is not allowed on this computer. Rename the file first."))
    }
}

fn seconds(meta: &std::fs::Metadata) -> Option<u32> {
    meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs().try_into().ok()
}

fn local_path(dir: &str, parts: &[String]) -> PathBuf {
    parts.iter().fold(PathBuf::from(dir), |p, n| p.join(n))
}

fn remote_path(dir: &str, parts: &[String]) -> String {
    parts.iter().fold(dir.to_string(), |p, n| remote_join(&p, n))
}

/// Listet alles auf, was übertragen wird. Verknüpfungen in Ordnern werden ausgelassen.
async fn collect(sftp: &SftpSession, o: &Order, cancel: &AtomicBool) -> Result<(Vec<Item>, usize), String> {
    let mut items = vec![];
    let mut skipped = 0;
    let mut todo: Vec<(String, Vec<String>)> =
        o.sources.iter().rev().map(|s| (s.dir.clone(), vec![s.name.clone()])).collect();
    while let Some((from, parts)) = todo.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = parts.last().unwrap();
        let top = parts.len() == 1;
        check_name(name)?;
        let (is_dir, is_file, size, modified, children) = if o.direction == Direction::Send {
            let path = local_path(&from, &parts);
            let shown = path.display().to_string();
            let meta = if top { std::fs::metadata(&path) } else { std::fs::symlink_metadata(&path) }
                .map_err(|e| no_access(&shown, e))?;
            let mut children = vec![];
            if meta.is_dir() {
                for e in std::fs::read_dir(&path).map_err(|e| no_access(&shown, e))? {
                    let e = e.map_err(|e| no_access(&shown, e))?;
                    children.push(e.file_name().into_string().map_err(|n| {
                        let n = n.to_string_lossy();
                        tr!("Der Name «{n}» enthält ungültige Zeichen.", "The name “{n}” contains invalid characters.")
                    })?);
                }
            }
            (meta.is_dir(), meta.is_file(), meta.len(), seconds(&meta), children)
        } else {
            let path = remote_path(&from, &parts);
            let meta = if top { sftp.metadata(path.as_str()).await } else { sftp.symlink_metadata(path.as_str()).await }
                .map_err(|e| no_access(&path, e))?;
            let mut children = vec![];
            if meta.is_dir() {
                let list = sftp.read_dir(path.as_str()).await.map_err(|e| no_access(&path, e))?;
                children.extend(list.map(|e| e.file_name().to_string()));
            }
            (meta.is_dir(), meta.is_regular(), meta.size.unwrap_or(0), meta.mtime, children)
        };
        if !is_dir && !is_file {
            skipped += 1;
            continue;
        }
        for child in children {
            let mut p = parts.clone();
            p.push(child);
            todo.push((from.clone(), p));
        }
        items.push(Item { from, parts, is_dir, size: if is_dir { 0 } else { size }, modified });
    }
    Ok((items, skipped))
}

pub async fn transfer(
    sftp: &SftpSession,
    o: &Order,
    cancel: &AtomicBool,
    mut report: impl FnMut(Progress),
) -> Result<Report, String> {
    let mut seen = HashSet::new();
    for s in &o.sources {
        check_name(&s.name)?;
        // Aus der Suche können gleiche Namen aus verschiedenen Ordnern kommen.
        if !seen.insert(s.name.to_lowercase()) {
            let name = &s.name;
            return Err(tr!("«{name}» ist zweimal ausgewählt, aus verschiedenen Ordnern. Übertrage sie einzeln.", "“{name}” is selected twice, from different folders. Transfer them one by one."));
        }
    }
    if !o.overwrite {
        let mut names = vec![];
        for Source { name, .. } in &o.sources {
            let there = match o.direction {
                Direction::Send => sftp
                    .try_exists(remote_join(&o.target, name))
                    .await
                    .map_err(|e| no_access(&o.target, e))?,
                Direction::Fetch => local_path(&o.target, std::slice::from_ref(name)).symlink_metadata().is_ok(),
            };
            if there {
                names.push(name.clone());
            }
        }
        if !names.is_empty() {
            return Ok(Report::Exists { names });
        }
    }

    let (items, skipped) = collect(sftp, o, cancel).await?;
    let total: u64 = items.iter().map(|i| i.size).sum();
    let mut done = 0;
    let mut files = 0;
    let mut last: Option<Instant> = None;
    for item in &items {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Report::Stopped { files, error: None, rest: None });
        }
        let name = item.parts.join("/");
        let (local, remote) = match o.direction {
            Direction::Send => (local_path(&item.from, &item.parts), remote_path(&o.target, &item.parts)),
            Direction::Fetch => (local_path(&o.target, &item.parts), remote_path(&item.from, &item.parts)),
        };
        if item.is_dir {
            make_dir(sftp, o.direction, &local, &remote).await.map_err(|e| tr!("Der Ordner «{name}» konnte nicht erstellt werden: {e}", "The folder “{name}” could not be created: {e}"))?;
            continue;
        }
        let mut tick = |n: u64| {
            done += n;
            if done == total || last.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
                last = Some(Instant::now());
                report(Progress { file: name.clone(), done_bytes: done, total_bytes: total });
            }
        };
        tick(0);
        if o.resume && already_there(sftp, o.direction, &local, &remote, item).await {
            tick(item.size);
            files += 1;
            continue;
        }
        let temp = temp_name(item.parts.last().unwrap(), item.size, item.modified);
        let (rest, result) = match o.direction {
            Direction::Send => {
                let temp = format!("{}/{temp}", remote.rsplit_once('/').map_or("", |(d, _)| d));
                let r = send(sftp, &local, &remote, &temp, item, cancel, &mut tick).await;
                (temp, r)
            }
            Direction::Fetch => {
                let temp = local.with_file_name(temp);
                let r = fetch(sftp, &remote, &local, &temp, item, cancel, &mut tick).await;
                (temp.to_string_lossy().into_owned(), r)
            }
        };
        match result {
            Ok(true) => {}
            Ok(false) => return Ok(Report::Stopped { files, error: None, rest: Some(rest) }),
            Err(e) => {
                let error = tr!("«{name}» konnte nicht übertragen werden: {e}.", "“{name}” could not be transferred: {e}.");
                return Ok(Report::Stopped { files, error: Some(error), rest: Some(rest) });
            }
        }
        files += 1;
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Report::Stopped { files, error: None, rest: None });
    }
    Ok(Report::Done { files, skipped })
}

async fn make_dir(sftp: &SftpSession, d: Direction, local: &Path, remote: &str) -> Result<(), String> {
    match d {
        Direction::Fetch if local.is_dir() => Ok(()),
        Direction::Fetch => std::fs::create_dir(local).map_err(|e| e.to_string()),
        Direction::Send => {
            if sftp.metadata(remote).await.is_ok_and(|m| m.is_dir()) {
                return Ok(());
            }
            sftp.create_dir(remote).await.map_err(|e| e.to_string())
        }
    }
}

const REST: (&str, &str) = (".visual-connect-", ".teil");

/// Während der Übertragung hat die Datei einen Zwischennamen. So bleibt nie eine halbe Datei
/// unter dem richtigen Namen liegen, und eine alte Datei bleibt bis zum Schluss erhalten.
/// Der Name hängt von der Quelle ab: Nur wenn sie unverändert ist, geht es später damit weiter.
fn temp_name(name: &str, size: u64, modified: Option<u32>) -> String {
    let id = format!("{name}\n{size}\n{modified:?}");
    // FNV-1a: Anders als der Hasher von Rust in jeder Version der App gleich.
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{}{hash:016x}{}", REST.0, REST.1)
}

fn is_rest(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("");
    name.strip_prefix(REST.0).and_then(|n| n.strip_suffix(REST.1)).is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Löscht eine angefangene Datei, die niemand mehr fortsetzen will.
pub async fn discard(sftp: Option<&SftpSession>, rest: &str) -> Result<(), String> {
    if !is_rest(rest) {
        return Err(tr!("Das ist keine angefangene Datei.", "This is not an unfinished file."));
    }
    match sftp {
        Some(sftp) => drop(sftp.remove_file(rest).await),
        None => drop(tokio::fs::remove_file(rest).await),
    }
    Ok(())
}

/// Grösse und Änderungsdatum stimmen überein: Diese Datei kam schon beim letzten Mal ganz an.
async fn already_there(sftp: &SftpSession, d: Direction, local: &Path, remote: &str, item: &Item) -> bool {
    let there = match d {
        Direction::Send => sftp.metadata(remote).await.ok().map(|m| (m.size.unwrap_or(0), m.mtime)),
        Direction::Fetch => std::fs::metadata(local).ok().map(|m| (m.len(), seconds(&m))),
    };
    item.modified.is_some() && there == Some((item.size, item.modified))
}

/// Das Ende einer angefangenen Datei kann nach einem Unterbruch unsicher sein. Darum etwas früher weitermachen.
fn continue_at(there: Option<u64>, size: u64) -> u64 {
    match there {
        Some(n) if n <= size => n.saturating_sub(1024 * 1024),
        _ => 0,
    }
}

async fn send(
    sftp: &SftpSession,
    from: &Path,
    to: &str,
    temp: &str,
    item: &Item,
    cancel: &AtomicBool,
    tick: &mut impl FnMut(u64),
) -> Result<bool, String> {
    let there = sftp.metadata(temp).await.ok().and_then(|m| m.size);
    let start = continue_at(there, item.size);
    let mut source = tokio::fs::File::open(from).await.map_err(text)?;
    let mut flags = OpenFlags::CREATE | OpenFlags::WRITE;
    if start == 0 {
        flags |= OpenFlags::TRUNCATE;
    }
    let mut target = sftp.open_with_flags(temp, flags).await.map_err(text)?;
    source.seek(SeekFrom::Start(start)).await.map_err(text)?;
    target.seek(SeekFrom::Start(start)).await.map_err(text)?;
    tick(start);
    let Some(size) = copy(&mut source, &mut target, cancel, tick).await? else { return Ok(false) };
    let there = sftp.metadata(temp).await.map_err(text)?.size;
    if there.is_some_and(|s| s != start + size) {
        let _ = sftp.remove_file(temp).await;
        return Err(tr!("Die Grösse stimmt am Ziel nicht", "the size at the destination is wrong"));
    }
    if item.modified.is_some() {
        let time = FileAttributes { atime: item.modified, mtime: item.modified, ..FileAttributes::empty() };
        let _ = sftp.set_metadata(temp, time).await;
    }
    // Ersetzt in einem Schritt, falls der Server das kann.
    if sftp.posix_rename(temp, to).await.unwrap_or(false) {
        return Ok(true);
    }
    if sftp.try_exists(to).await.map_err(text)? {
        sftp.remove_file(to).await.map_err(text)?;
    }
    sftp.rename(temp, to).await.map_err(text)?;
    Ok(true)
}

async fn fetch(
    sftp: &SftpSession,
    from: &str,
    to: &Path,
    temp: &Path,
    item: &Item,
    cancel: &AtomicBool,
    tick: &mut impl FnMut(u64),
) -> Result<bool, String> {
    let start = continue_at(tokio::fs::metadata(temp).await.ok().map(|m| m.len()), item.size);
    let mut source = sftp.open(from).await.map_err(text)?;
    let expected = source.metadata().await.ok().and_then(|m| m.size);
    let mut target =
        tokio::fs::OpenOptions::new().create(true).write(true).truncate(start == 0).open(temp).await.map_err(text)?;
    source.seek(SeekFrom::Start(start)).await.map_err(text)?;
    target.seek(SeekFrom::Start(start)).await.map_err(text)?;
    tick(start);
    let Some(size) = copy(&mut source, &mut target, cancel, tick).await? else { return Ok(false) };
    target.sync_all().await.map_err(text)?;
    let there = target.metadata().await.map_err(text)?.len();
    let target = target.into_std().await;
    if let Some(s) = item.modified {
        let _ = target.set_modified(UNIX_EPOCH + Duration::from_secs(s.into()));
    }
    drop(target);
    if there != start + size || expected.is_some_and(|s| s != there) {
        let _ = tokio::fs::remove_file(temp).await;
        return Err(tr!("Die Datei wurde nicht vollständig gelesen", "the file was not read completely"));
    }
    tokio::fs::rename(temp, to).await.map_err(text)?;
    Ok(true)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ---------- Ordner verwalten ----------

fn taken(name: &str) -> String {
    tr!("«{name}» gibt es hier schon.", "“{name}” already exists here.")
}

/// Ein neuer Name darf auch auf dem anderen Computer keinen Pfad enthalten.
fn check_new(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if safe_name(name, true) {
        Ok(name)
    } else {
        Err(tr!("Dieser Name geht nicht. Nimm keinen dieser: \\ / : * ? \" < > |", "This name does not work. Avoid: \\ / : * ? \" < > |"))
    }
}

pub async fn make_folder(sftp: Option<&SftpSession>, dir: &str, name: &str) -> Result<(), String> {
    let name = check_new(name)?;
    match sftp {
        Some(sftp) => {
            let path = remote_join(dir, name);
            if sftp.try_exists(path.as_str()).await.map_err(text)? {
                return Err(taken(name));
            }
            sftp.create_dir(path).await.map_err(|e| no_access(dir, e))
        }
        None => std::fs::create_dir(Path::new(dir).join(name)).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => taken(name),
            _ => no_access(dir, e),
        }),
    }
}

pub async fn rename(sftp: Option<&SftpSession>, dir: &str, old: &str, new: &str) -> Result<(), String> {
    let new = check_new(new)?;
    if old == new {
        return Ok(());
    }
    // Nur Gross und Klein zu ändern soll auch dort gehen, wo beides das Gleiche ist.
    let same = old.to_lowercase() == new.to_lowercase();
    match sftp {
        Some(sftp) => {
            let to = remote_join(dir, new);
            if !same && sftp.try_exists(to.as_str()).await.map_err(text)? {
                return Err(taken(new));
            }
            sftp.rename(remote_join(dir, old), to).await.map_err(|e| no_access(old, e))
        }
        None => {
            let to = Path::new(dir).join(new);
            if !same && to.symlink_metadata().is_ok() {
                return Err(taken(new));
            }
            std::fs::rename(Path::new(dir).join(old), to).map_err(|e| no_access(old, e))
        }
    }
}

/// Auf diesem Computer kommt alles in den Papierkorb.
pub fn trash_local(items: &[Source]) -> Result<(), String> {
    for s in items {
        if !safe_name(&s.name, false) {
            return Err(taken(&s.name));
        }
    }
    trash::delete_all(items.iter().map(|s| Path::new(&s.dir).join(&s.name)))
        .map_err(|e| tr!("Das liess sich nicht in den Papierkorb legen: {e}", "Could not move this to the trash: {e}"))
}

/// Auf dem anderen Computer gibt es über SSH keinen Papierkorb: Es wird endgültig gelöscht.
/// Verknüpfungen werden entfernt, aber nie verfolgt.
pub async fn delete_remote(sftp: &SftpSession, items: &[Source]) -> Result<(), String> {
    for s in items {
        if !safe_name(&s.name, false) {
            return Err(not_found());
        }
        let mut todo = vec![(remote_join(&s.dir, &s.name), false)];
        while let Some((path, emptied)) = todo.pop() {
            let failed = |e: SftpError| tr!("«{path}» liess sich nicht löschen: {e}", "“{path}” could not be deleted: {e}");
            if emptied {
                sftp.remove_dir(path.as_str()).await.map_err(failed)?;
            } else if sftp.symlink_metadata(path.as_str()).await.map_err(failed)?.is_dir() {
                let children: Vec<_> = sftp.read_dir(path.as_str()).await.map_err(failed)?.map(|e| e.file_name().to_string()).collect();
                todo.push((path.clone(), true));
                todo.extend(children.iter().map(|n| (remote_join(&path, n), false)));
            } else {
                sftp.remove_file(path.as_str()).await.map_err(failed)?;
            }
        }
    }
    Ok(())
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub dir: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Was in die App gezogen oder im Dateifenster ausgewählt wurde.
pub fn describe(paths: &[String]) -> Vec<Dropped> {
    let one = |p: &String| {
        let path = Path::new(p);
        let meta = std::fs::metadata(path).ok()?;
        Some(Dropped {
            dir: path.parent()?.to_str()?.into(),
            name: path.file_name()?.to_str()?.into(),
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        })
    };
    paths.iter().filter_map(one).collect()
}

/// Gibt die Anzahl Bytes zurück, oder nichts, wenn abgebrochen wurde.
async fn copy(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    cancel: &AtomicBool,
    tick: &mut impl FnMut(u64),
) -> Result<Option<u64>, String> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = to.shutdown().await;
            return Ok(None);
        }
        let n = from.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        size += n as u64;
        tick(n as u64);
    }
    to.shutdown().await.map_err(|e| e.to_string())?;
    Ok(Some(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_folder() {
        for bad in ["", ".", "..", "../x", "a/b", "a\0b"] {
            assert!(!safe_name(bad, false), "{bad:?}");
        }
        assert!(safe_name("Foto: 1?.jpg", false));
        for bad in ["a\\b", "C:", "x:y", "NUL", "com1.txt", "ende.", "a\nb"] {
            assert!(!safe_name(bad, true), "{bad:?}");
        }
        assert!(safe_name("Console.log", true));
        assert!(safe_name(".profile", true));
    }

    #[test]
    fn typed_paths() {
        assert_eq!(remote_input("~"), ".");
        assert_eq!(remote_input(" ~/Downloads "), "Downloads");
        assert_eq!(remote_input("/home/max"), "/home/max");
        assert_eq!(remote_input("C:\\Users\\max"), "/C:/Users/max");
        assert_eq!(remote_input("c:"), "/c:/");
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("Ordner")).unwrap();
        std::fs::write(d.path().join("Ordner/Datei.txt"), "x").unwrap();
        let l = list_local(Some("~/Ordner/Datei.txt".into()), d.path()).unwrap();
        assert!(l.path.ends_with("Ordner"));
        assert_eq!(l.select.as_deref(), Some("Datei.txt"));
        assert!(l.entries[0].modified.is_some());
        assert_eq!(list_local(Some("~/Nichts".into()), d.path()).unwrap_err(), not_found());
    }

    #[test]
    fn searches_subfolders() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a/Rechnung 1.pdf", "a/b/RECHNUNG 2.pdf", ".geheim/Rechnung 3.pdf", "a/b/Brief.txt"] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let run = |text, hidden, go: &dyn Fn() -> bool| {
            let mut hits = vec![];
            let f = search_local(d.path().to_str().unwrap(), &Query::new(text, hidden), go, |h| hits.extend(h));
            (hits, f)
        };
        let (hits, found) = run("rechnung", false, &|| true);
        assert_eq!(hits.iter().map(|h| h.entry.name.as_str()).collect::<Vec<_>>(), ["Rechnung 1.pdf", "RECHNUNG 2.pdf"]);
        assert!(Path::new(&hits[1].dir).ends_with("a/b"));
        assert_eq!(found, Found::default());
        assert_eq!(run("rechnung", true, &|| true).0.len(), 3);
        assert_eq!(run("rechnung", true, &|| false).0.len(), 0);
        for i in 0..MAX_HITS + 5 {
            std::fs::write(d.path().join(format!("viele{i}")), "").unwrap();
        }
        let (hits, found) = run("viele", false, &|| true);
        assert_eq!((hits.len(), found.capped), (MAX_HITS, true));
    }

    #[tokio::test]
    async fn manages_local_folders() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().to_str().unwrap();
        make_folder(None, dir, " Neu ").await.unwrap();
        assert!(make_folder(None, dir, "Neu").await.unwrap_err().contains("gibt es hier schon"));
        assert!(make_folder(None, dir, "../x").await.is_err());
        std::fs::write(d.path().join("a.txt"), "a").unwrap();
        assert!(rename(None, dir, "a.txt", "Neu").await.is_err());
        rename(None, dir, "a.txt", "A.txt").await.unwrap();
        assert_eq!(describe(&[d.path().join("A.txt").to_str().unwrap().into(), "/gibt/es/nicht".into()]).len(), 1);
        assert!(discard(None, d.path().join("A.txt").to_str().unwrap()).await.is_err());
        let rest = d.path().join(temp_name("x", 3, None));
        std::fs::write(&rest, "x").unwrap();
        discard(None, rest.to_str().unwrap()).await.unwrap();
        assert!(!rest.exists());
    }

    #[test]
    fn continues_only_unchanged_sources() {
        assert_eq!(temp_name("a", 1, Some(2)), temp_name("a", 1, Some(2)));
        assert_ne!(temp_name("a", 1, Some(2)), temp_name("a", 1, Some(3)));
        assert_eq!(continue_at(Some(5 << 20), 9 << 20), 4 << 20);
        assert_eq!(continue_at(Some(9), 5), 0);
        assert_eq!(continue_at(None, 5), 0);
    }

    #[test]
    fn remote_parents() {
        assert_eq!(remote_parent("/home/max").as_deref(), Some("/home"));
        assert_eq!(remote_parent("/home").as_deref(), Some("/"));
        assert_eq!(remote_parent("/"), None);
        assert_eq!(remote_parent("/C:/Users").as_deref(), Some("/C:/"));
        assert_eq!(remote_parent("/C:/").as_deref(), Some("/"));
    }
}
