//! Welche anderen Computer dürfen auf diesen zugreifen?
//! Erlaubt wird ein Computer über den öffentlichen Schlüssel seiner Visual-Connect-App.
use crate::session::{own_key_line, Connection, KEY_NAME};
use russh::keys::PublicKey;
use russh_sftp::client::SftpSession;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const RECORD: &str = "access.json";

type Record = BTreeMap<String, String>;

fn read_record(dir: &Path) -> Record {
    std::fs::read(dir.join(RECORD)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn write_record(dir: &Path, record: &Record) -> Result<(), String> {
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(RECORD), text).map_err(|e| e.to_string())
}

/// Nur Typ und Schlüssel, ohne Kommentar. Alles, was kein gültiger Schlüssel ist, wird abgelehnt.
fn clean(text: &str) -> Option<String> {
    let key = PublicKey::from_openssh(text.trim()).ok()?;
    let line = key.to_openssh().ok()?;
    let mut words = line.split_whitespace();
    Some(format!("{} {}", words.next()?, words.next()?))
}

/// Holt den öffentlichen Schlüssel der App auf dem anderen Computer.
async fn remote_key(sftp: &SftpSession, app_id: &str) -> Option<String> {
    let dir = remote_app_dir(sftp, app_id).await?;
    clean(&String::from_utf8_lossy(&sftp.read(format!("{dir}/{KEY_NAME}.pub")).await.ok()?))
}

/// Der Ordner, in dem die App auf dem anderen Computer ihre Daten hat.
pub async fn remote_app_dir(sftp: &SftpSession, app_id: &str) -> Option<String> {
    for base in [".config", "Library/Application Support", "AppData/Roaming"] {
        let dir = format!("{base}/{app_id}");
        if sftp.metadata(dir.as_str()).await.is_ok_and(|m| m.is_dir()) {
            return Some(dir);
        }
    }
    None
}

fn has(text: &str, key: &str) -> bool {
    let blob = key.split(' ').nth(1).unwrap_or(key);
    text.lines().any(|l| !l.trim_start().starts_with('#') && l.split_whitespace().any(|w| w == blob))
}

/// Ergänzt oder entfernt genau diesen Schlüssel. Alle anderen Zeilen bleiben, wie sie sind.
fn edit(text: &str, key: &str, options: &str, allow: bool) -> String {
    if allow && has(text, key) {
        return text.to_string();
    }
    let mut lines: Vec<String> = text.lines().filter(|l| allow || !has(l, key)).map(String::from).collect();
    if allow {
        lines.push(format!("{options}{key} visual-connect"));
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn user_file(home: &Path) -> PathBuf {
    home.join(".ssh").join("authorized_keys")
}

/// Ändert die Datei über eine Zwischendatei, damit sie bei einem Absturz nie halb geschrieben ist.
fn edit_file(path: &Path, key: &str, options: &str, allow: bool) -> Result<(), String> {
    let fail = |e: std::io::Error| {
        let path = path.display();
        tr!("{path} lässt sich nicht ändern: {e}", "{path} cannot be changed: {e}")
    };
    let old = match std::fs::read(path) {
        Ok(d) => String::from_utf8(d).map_err(|_| {
            let path = path.display();
            tr!("{path} hat ein unbekanntes Format und wurde nicht geändert.", "{path} has an unknown format and was not changed.")
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(fail(e)),
    };
    let new = edit(&old, key, options, allow);
    if new == old {
        return Ok(());
    }
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let temp = target.with_file_name("authorized_keys.visual-connect");
    let write = || -> std::io::Result<()> {
        let _ = std::fs::remove_file(&temp);
        std::fs::write(&temp, new.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temp, &target)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        fail(e)
    })
}

#[cfg(windows)]
fn admin_file() -> PathBuf {
    let base = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    PathBuf::from(base).join("ssh").join("administrators_authorized_keys")
}

/// Bei Administratoren liest Windows eine gemeinsame Datei statt der im Benutzerordner.
#[cfg(windows)]
fn uses_admin_file() -> bool {
    let config = std::fs::read_to_string(admin_file().with_file_name("sshd_config"));
    let configured = config.map_or(true, |c| {
        c.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("administrators_authorized_keys"))
    });
    // Die Gruppennummer ist in jeder Sprache gleich.
    configured && crate::system::output("whoami.exe", &["/groups", "/fo", "csv"]).contains("\"S-1-5-32-544\"")
}

/// Läuft mit Administratorrechten, siehe `own::admin`.
#[cfg(windows)]
pub fn edit_admin_file(kind: &str, blob: &str, allow: bool) -> i32 {
    let Some(key) = clean(&format!("{kind} {blob}")) else { return 5 };
    let path = admin_file();
    if edit_file(&path, &key, "", allow).is_err() {
        return 6;
    }
    if !path.exists() {
        return 0;
    }
    // SSH akzeptiert die Datei nur, wenn ausschliesslich System und Administratoren Zugriff haben.
    let file = path.to_string_lossy().into_owned();
    let args = [&file, "/inheritance:r", "/grant:r", "*S-1-5-18:F", "/grant:r", "*S-1-5-32-544:F"];
    if crate::system::code("icacls.exe", &args) == Some(0) { 0 } else { 7 }
}

fn apply(home: &Path, key: &str, allow: bool) -> Result<(), String> {
    #[cfg(windows)]
    if uses_admin_file() {
        let (kind, blob) = key.split_once(' ').ok_or_else(|| tr!("Der Schlüssel ist ungültig.", "The key is not valid."))?;
        return crate::system::as_admin(&[if allow { "allow" } else { "deny" }, kind, blob]);
    }
    apply_for_user(home, key, allow)
}

fn apply_for_user(home: &Path, key: &str, allow: bool) -> Result<(), String> {
    let path = user_file(home);
    let folder = path.parent().unwrap();
    if !folder.exists() {
        std::fs::create_dir(folder).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        }
    }
    // Der andere Computer bekommt nur Dateien, keine Befehlszeile. Unter Windows ist das nicht überall möglich.
    let options = if cfg!(unix) { "restrict,command=\"internal-sftp\" " } else { "" };
    edit_file(&path, key, options, allow)
}

pub async fn allow(dir: &Path, home: &Path, app_id: &str, c: &Connection) -> Result<(), String> {
    let key = remote_key(&c.sftp, app_id).await.ok_or_else(|| tr!(
        "Auf dem anderen Computer fehlt Visual Connect ab Version 0.6. Installiere und öffne es dort einmal, dann versuche es nochmals.",
        "The other computer does not have Visual Connect 0.6 or newer. Install it there, open it once and try again."
    ))?;
    if own_key_line(dir).ok().and_then(|own| clean(&own)).as_deref() == Some(key.as_str()) {
        return Err(tr!("Das ist dieser Computer selbst.", "That is this computer itself."));
    }
    let (home, k) = (home.to_path_buf(), key.clone());
    tokio::task::spawn_blocking(move || apply(&home, &k, true)).await.map_err(|e| e.to_string())??;
    let mut record = read_record(dir);
    record.insert(c.login.id.clone(), key);
    write_record(dir, &record)
}

pub fn deny(dir: &Path, home: &Path, id: &str) -> Result<(), String> {
    let mut record = read_record(dir);
    if let Some(key) = record.get(id) {
        apply(home, key, false)?;
        record.remove(id);
        write_record(dir, &record)?;
    }
    Ok(())
}

/// Darf dieser Computer zugreifen? Wo die Datei lesbar ist, zählt sie und nicht die eigene Notiz.
pub async fn is_allowed(dir: &Path, home: &Path, app_id: &str, id: &str, c: Option<&Connection>) -> bool {
    let known = read_record(dir).get(id).cloned();
    #[cfg(windows)]
    if uses_admin_file() {
        return known.is_some();
    }
    let key = match (known, c) {
        (Some(key), _) => Some(key),
        (None, Some(c)) => remote_key(&c.sftp, app_id).await,
        _ => None,
    };
    let Some(key) = key else { return false };
    let allowed = std::fs::read_to_string(user_file(home)).is_ok_and(|text| has(&text, &key));
    let mut record = read_record(dir);
    let changed = if allowed { record.insert(id.into(), key.clone()) != Some(key) } else { record.remove(id).is_some() };
    if changed {
        let _ = write_record(dir, &record);
    }
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    const OPT: &str = "restrict ";

    #[test]
    fn adds_once_and_removes_only_its_own_line() {
        let old = "# meine Schlüssel\nssh-rsa AAAAandere ich@pc";
        let new = edit(old, KEY, OPT, true);
        assert_eq!(new, format!("{old}\nrestrict {KEY} visual-connect\n"));
        assert_eq!(edit(&new, KEY, OPT, true), new);
        assert_eq!(edit(&new, KEY, OPT, false), format!("{old}\n"));
        assert!(has(&new, KEY) && !has(old, KEY));
    }

    #[test]
    fn a_comment_is_not_an_entry() {
        assert!(!has(&format!("# {KEY}"), KEY));
    }

    #[test]
    fn rejects_everything_but_keys() {
        assert_eq!(clean(&format!("{KEY} max@pc\n")).as_deref(), Some(KEY));
        for bad in ["", "hallo", "ssh-ed25519 '; rm -rf /'", "command=\"x\" ssh-ed25519 AAAA"] {
            assert_eq!(clean(bad), None, "{bad}");
        }
    }

    #[test]
    fn edits_the_file_safely() {
        let d = tempfile::tempdir().unwrap();
        apply_for_user(d.path(), KEY, true).unwrap();
        let path = user_file(d.path());
        assert!(has(&std::fs::read_to_string(&path).unwrap(), KEY));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        apply_for_user(d.path(), KEY, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(apply_for_user(d.path(), KEY, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe, 0x00]);
    }
}
