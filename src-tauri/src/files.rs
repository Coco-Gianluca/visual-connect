//! Dateien ansehen und in beide Richtungen übertragen.
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Nicht jedes Stück einzeln melden, sonst bremst die Anzeige die Übertragung.
const REPORT_EVERY: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 120 });

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub hidden: bool,
}

#[derive(Serialize, Debug)]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Send,
    Fetch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub direction: Direction,
    pub local_dir: String,
    pub remote_dir: String,
    pub names: Vec<String>,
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

// ---------- Dieser Computer ----------

pub fn list_local(path: Option<String>, home: &Path) -> Result<Listing, String> {
    let path = path.unwrap_or_else(|| home.to_string_lossy().into_owned());
    if cfg!(windows) && path.is_empty() {
        let entries = ('A'..='Z')
            .map(|c| format!("{c}:\\"))
            .filter(|d| Path::new(d).exists())
            .map(|name| Entry { name, is_dir: true, size: 0, hidden: false })
            .collect();
        return Ok(Listing { path, parent: None, entries });
    }
    let mut entries: Vec<Entry> = std::fs::read_dir(&path)
        .map_err(|e| no_access(&path, e))?
        .filter_map(|e| {
            let e = e.ok()?;
            let meta = std::fs::metadata(e.path()).ok()?;
            // Namen, die sich nicht als Text darstellen lassen, würden später nicht gefunden.
            let name = e.file_name().into_string().ok()?;
            let hidden = name.starts_with('.') || system_hidden(&meta);
            Some(Entry { name, is_dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, hidden })
        })
        .collect();
    sort(&mut entries);
    let parent = match Path::new(&path).parent() {
        Some(p) => Some(p.to_string_lossy().into_owned()),
        None => cfg!(windows).then(String::new),
    };
    Ok(Listing { path, parent, entries })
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

pub async fn list_remote(sftp: &SftpSession, path: Option<String>) -> Result<Listing, String> {
    let wanted = path.unwrap_or_else(|| ".".into());
    let path = sftp.canonicalize(wanted.as_str()).await.map_err(|e| no_access(&wanted, e))?.to_string();
    let mut entries = vec![];
    for e in sftp.read_dir(path.as_str()).await.map_err(|e| no_access(&path, e))? {
        let name = e.file_name().to_string();
        let mut meta = e.metadata();
        if meta.is_symlink() {
            match sftp.metadata(remote_join(&path, &name)).await {
                Ok(m) => meta = m,
                Err(_) => continue,
            }
        }
        let is_dir = meta.is_dir();
        entries.push(Entry {
            hidden: name.starts_with('.'),
            is_dir,
            size: if is_dir { 0 } else { meta.size.unwrap_or(0) },
            name,
        });
    }
    sort(&mut entries);
    Ok(Listing { parent: remote_parent(&path), path, entries })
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
    let mut todo: Vec<Vec<String>> = o.names.iter().rev().map(|n| vec![n.clone()]).collect();
    while let Some(parts) = todo.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = parts.last().unwrap();
        let top = parts.len() == 1;
        check_name(name)?;
        let (is_dir, is_file, size, children) = if o.direction == Direction::Send {
            let path = local_path(&o.local_dir, &parts);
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
            let path = remote_path(&o.remote_dir, &parts);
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
            todo.push(p);
        }
        items.push(Item { parts, is_dir, size: if is_dir { 0 } else { size } });
    }
    Ok((items, skipped))
}

pub async fn transfer(
    sftp: &SftpSession,
    o: &Order,
    cancel: &AtomicBool,
    mut report: impl FnMut(Progress),
) -> Result<Report, String> {
    for name in &o.names {
        check_name(name)?;
    }
    if !o.overwrite {
        let mut names = vec![];
        for name in &o.names {
            let there = match o.direction {
                Direction::Send => sftp
                    .try_exists(remote_join(&o.remote_dir, name))
                    .await
                    .map_err(|e| no_access(&o.remote_dir, e))?,
                Direction::Fetch => local_path(&o.local_dir, std::slice::from_ref(name)).symlink_metadata().is_ok(),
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
        let local = local_path(&o.local_dir, &item.parts);
        let remote = remote_path(&o.remote_dir, &item.parts);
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
    fn remote_parents() {
        assert_eq!(remote_parent("/home/max").as_deref(), Some("/home"));
        assert_eq!(remote_parent("/home").as_deref(), Some("/"));
        assert_eq!(remote_parent("/"), None);
        assert_eq!(remote_parent("/C:/Users").as_deref(), Some("/C:/"));
        assert_eq!(remote_parent("/C:/").as_deref(), Some("/"));
    }
}
