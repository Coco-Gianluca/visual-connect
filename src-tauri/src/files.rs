//! Dateien ansehen und in beide Richtungen übertragen.
use crate::session::Connection;
use russh_sftp::client::{error::Error as SftpError, SftpSession};
use russh_sftp::protocol::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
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
    Cancelled { files: usize },
}

struct Item {
    from: String,
    /// Weg ab dem Startordner, zum Beispiel ["Fotos", "Sommer", "1.jpg"].
    parts: Vec<String>,
    is_dir: bool,
    size: u64,
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
}

fn no_access(path: &str, e: impl std::fmt::Display) -> String {
    format!("«{path}» lässt sich nicht öffnen: {e}")
}

const NOT_FOUND: &str = "Diesen Ordner gibt es hier nicht. Prüfe die Schreibweise.";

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
        .map_err(|_| NOT_FOUND.to_string())?;
    let meta = std::fs::metadata(&full).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => NOT_FOUND.to_string(),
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
        SftpError::Status(s) if s.status_code == StatusCode::NoSuchFile => NOT_FOUND.to_string(),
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
fn safe_name(name: &str, windows: bool) -> bool {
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
        Err(format!("Der Name «{name}» ist auf diesem Computer nicht erlaubt. Benenne die Datei zuerst um."))
    }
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
        let (is_dir, is_file, size, children) = if o.direction == Direction::Send {
            let path = local_path(&from, &parts);
            let shown = path.display().to_string();
            let meta = if top { std::fs::metadata(&path) } else { std::fs::symlink_metadata(&path) }
                .map_err(|e| no_access(&shown, e))?;
            let mut children = vec![];
            if meta.is_dir() {
                for e in std::fs::read_dir(&path).map_err(|e| no_access(&shown, e))? {
                    let e = e.map_err(|e| no_access(&shown, e))?;
                    children.push(e.file_name().into_string().map_err(|n| {
                        format!("Der Name «{}» enthält ungültige Zeichen.", n.to_string_lossy())
                    })?);
                }
            }
            (meta.is_dir(), meta.is_file(), meta.len(), children)
        } else {
            let path = remote_path(&from, &parts);
            let meta = if top { sftp.metadata(path.as_str()).await } else { sftp.symlink_metadata(path.as_str()).await }
                .map_err(|e| no_access(&path, e))?;
            let mut children = vec![];
            if meta.is_dir() {
                let list = sftp.read_dir(path.as_str()).await.map_err(|e| no_access(&path, e))?;
                children.extend(list.map(|e| e.file_name().to_string()));
            }
            (meta.is_dir(), meta.is_regular(), meta.size.unwrap_or(0), children)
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
        items.push(Item { from, parts, is_dir, size: if is_dir { 0 } else { size } });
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
            return Err(format!("«{}» ist zweimal ausgewählt, aus verschiedenen Ordnern. Übertrage sie einzeln.", s.name));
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
            return Ok(Report::Cancelled { files });
        }
        let name = item.parts.join("/");
        let (local, remote) = match o.direction {
            Direction::Send => (local_path(&item.from, &item.parts), remote_path(&o.target, &item.parts)),
            Direction::Fetch => (local_path(&o.target, &item.parts), remote_path(&item.from, &item.parts)),
        };
        if item.is_dir {
            make_dir(sftp, o.direction, &local, &remote).await.map_err(|e| format!("Der Ordner «{name}» konnte nicht erstellt werden: {e}"))?;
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
        let finished = match o.direction {
            Direction::Send => send(sftp, &local, &remote, cancel, &mut tick).await,
            Direction::Fetch => fetch(sftp, &remote, &local, cancel, &mut tick).await,
        }
        .map_err(|e| format!("«{name}» konnte nicht übertragen werden: {e}. Davor wurden {files} Dateien fertig übertragen."))?;
        if !finished {
            return Ok(Report::Cancelled { files });
        }
        files += 1;
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Report::Cancelled { files });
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

/// Während der Übertragung hat die Datei einen Zwischennamen. So bleibt nie eine halbe Datei
/// unter dem richtigen Namen liegen, und eine alte Datei bleibt bis zum Schluss erhalten.
fn temp_name() -> String {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!(".visual-connect-{n}.teil")
}

async fn send(
    sftp: &SftpSession,
    from: &Path,
    to: &str,
    cancel: &AtomicBool,
    tick: &mut impl FnMut(u64),
) -> Result<bool, String> {
    let dir = to.rsplit_once('/').map_or("", |(d, _)| d);
    let temp = format!("{dir}/{}", temp_name());
    let result = async {
        let mut source = tokio::fs::File::open(from).await.map_err(|e| e.to_string())?;
        let mut target = sftp.create(temp.as_str()).await.map_err(|e| e.to_string())?;
        let Some(size) = copy(&mut source, &mut target, cancel, tick).await? else { return Ok(false) };
        let there = sftp.metadata(temp.as_str()).await.map_err(|e| e.to_string())?.size;
        if there.is_some_and(|s| s != size) {
            return Err("Die Grösse stimmt am Ziel nicht".into());
        }
        // Ersetzt in einem Schritt, falls der Server das kann.
        if sftp.posix_rename(temp.as_str(), to).await.unwrap_or(false) {
            return Ok(true);
        }
        if sftp.try_exists(to).await.map_err(|e| e.to_string())? {
            sftp.remove_file(to).await.map_err(|e| e.to_string())?;
        }
        sftp.rename(temp.as_str(), to).await.map_err(|e| e.to_string())?;
        Ok(true)
    }
    .await;
    if !matches!(result, Ok(true)) {
        let _ = sftp.remove_file(temp.as_str()).await;
    }
    result
}

async fn fetch(
    sftp: &SftpSession,
    from: &str,
    to: &Path,
    cancel: &AtomicBool,
    tick: &mut impl FnMut(u64),
) -> Result<bool, String> {
    let temp = to.with_file_name(temp_name());
    let result = async {
        let mut source = sftp.open(from).await.map_err(|e| e.to_string())?;
        let expected = source.metadata().await.ok().and_then(|m| m.size);
        let mut target = tokio::fs::File::create(&temp).await.map_err(|e| e.to_string())?;
        let Some(size) = copy(&mut source, &mut target, cancel, tick).await? else { return Ok(false) };
        target.sync_all().await.map_err(|e| e.to_string())?;
        drop(target);
        if expected.is_some_and(|s| s != size) {
            return Err("Die Datei wurde nicht vollständig gelesen".into());
        }
        tokio::fs::rename(&temp, to).await.map_err(|e| e.to_string())?;
        Ok(true)
    }
    .await;
    if !matches!(result, Ok(true)) {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result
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
        assert_eq!(list_local(Some("~/Nichts".into()), d.path()).unwrap_err(), NOT_FOUND);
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

    #[test]
    fn remote_parents() {
        assert_eq!(remote_parent("/home/max").as_deref(), Some("/home"));
        assert_eq!(remote_parent("/home").as_deref(), Some("/"));
        assert_eq!(remote_parent("/"), None);
        assert_eq!(remote_parent("/C:/Users").as_deref(), Some("/C:/"));
        assert_eq!(remote_parent("/C:/").as_deref(), Some("/"));
    }
}
