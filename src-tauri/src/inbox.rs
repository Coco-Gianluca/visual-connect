//! Texte und Links zwischen Computern. Der Absender legt sie über SSH in den Ordner der App auf dem
//! anderen Computer. Dort zeigt die App sie an, auch wenn sie erst später geöffnet wird.
use crate::access::remote_app_dir;
use crate::session::Connection;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const FOLDER: &str = "inbox";
pub const MAX_TEXT: usize = 100_000;
const MAX_MESSAGES: usize = 50;

#[derive(Serialize, Deserialize, Debug, Clone)]
struct Letter {
    from: String,
    text: String,
    /// Millisekunden seit 1970.
    time: u64,
}

#[derive(Serialize, Debug)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub text: String,
    pub time: u64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn check(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(tr!("Schreib zuerst etwas.", "Write something first."));
    }
    if text.len() > MAX_TEXT {
        return Err(tr!("Der Text ist zu lang. Schick ihn als Datei.", "The text is too long. Send it as a file."));
    }
    Ok(())
}

pub async fn send(c: &Connection, app_id: &str, from: &str, text: &str) -> Result<(), String> {
    check(text)?;
    let base = remote_app_dir(&c.sftp, app_id).await.ok_or_else(|| {
        tr!(
            "Auf dem anderen Computer fehlt Visual Connect. Installiere und öffne es dort einmal.",
            "The other computer does not have Visual Connect. Install it there and open it once."
        )
    })?;
    let failed = |e| tr!("Das Senden hat nicht geklappt: {e}", "Sending did not work: {e}");
    let dir = format!("{base}/{FOLDER}");
    if !c.sftp.try_exists(dir.as_str()).await.map_err(failed)? {
        c.sftp.create_dir(dir.as_str()).await.map_err(failed)?;
    }
    let letter = Letter { from: from.into(), text: text.into(), time: now() };
    let data = serde_json::to_vec(&letter).map_err(|e| e.to_string())?;
    let mut random = [0u8; 4];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let name = format!("{dir}/{}-{:08x}", letter.time, u32::from_le_bytes(random));
    // Erst unter dem richtigen Namen gilt die Nachricht als vollständig.
    let mut file = c.sftp.create(format!("{name}.tmp")).await.map_err(failed)?;
    tokio::io::AsyncWriteExt::write_all(&mut file, &data).await.map_err(|e| e.to_string())?;
    tokio::io::AsyncWriteExt::shutdown(&mut file).await.map_err(|e| e.to_string())?;
    c.sftp.rename(format!("{name}.tmp"), format!("{name}.json")).await.map_err(failed)
}

/// Was hier liegt, kann von jedem kommen, der auf diesen Computer zugreifen darf. Darum wird es nur angezeigt.
pub fn read(dir: &Path) -> Vec<Message> {
    let Ok(entries) = std::fs::read_dir(dir.join(FOLDER)) else { return vec![] };
    let mut all: Vec<Message> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?;
            let meta = e.metadata().ok()?;
            // Sonderzeichen brauchen in JSON bis zu sechsmal so viel Platz.
            if !valid(id) || !meta.is_file() || meta.len() > 6 * MAX_TEXT as u64 + 1000 {
                return None;
            }
            let l: Letter = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            Some(Message { id: id.into(), from: l.from.chars().take(80).collect(), text: l.text, time: l.time })
        })
        .collect();
    all.sort_by_key(|m| std::cmp::Reverse(m.time));
    all.truncate(MAX_MESSAGES);
    all
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn dismiss(dir: &Path, id: &str) {
    if valid(id) {
        let _ = std::fs::remove_file(dir.join(FOLDER).join(format!("{id}.json")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_complete_messages() {
        let d = tempfile::tempdir().unwrap();
        assert!(read(d.path()).is_empty());
        let dir = d.path().join(FOLDER);
        std::fs::create_dir(&dir).unwrap();
        let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        put("1-a.json", r#"{"from":"CocoOS","text":"eins","time":1}"#);
        put("2-b.json", r#"{"from":"CocoOS","text":"zwei","time":2}"#);
        put("3-c.tmp", r#"{"from":"CocoOS","text":"halb","time":3}"#);
        put("4-d.json", "kaputt");
        assert_eq!(read(d.path()).iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["zwei", "eins"]);
        std::fs::write(d.path().join("data.json"), "x").unwrap();
        dismiss(d.path(), "../data");
        assert!(d.path().join("data.json").exists());
        dismiss(d.path(), "2-b");
        assert_eq!(read(d.path()).len(), 1);
    }
}
