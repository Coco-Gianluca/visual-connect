//! Zeigt Computer, die sich per SSH mit diesem Rechner verbinden oder es waren.
//! Die reine Netzwerksuche findet nur Geräte, auf denen ein SSH-Server antwortet.
//! Diese Ansicht ergänzt alle, die sich hier einloggen – aus offenen Verbindungen
//! (`ss` bzw. `netstat`) und dem Anmelde-Log (`auth.log` bzw. `secure`).
use crate::scan;
use serde::Serialize;
use std::collections::HashMap;
use std::process::Command;

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub host: String,
    pub user: String,
    /// Hat gerade eine offene SSH-Verbindung zu diesem Rechner.
    pub active: bool,
    /// Zeit der letzten erfolgreichen Anmeldung, wie sie im Log steht.
    pub last_seen: Option<String>,
}

/// Alle bekannten Peers: zuerst die mit offener Verbindung, dann die jüngsten aus dem Log.
pub fn list() -> Vec<Peer> {
    let own: Vec<String> = scan::own_addresses().iter().map(ToString::to_string).collect();
    let mut peers: HashMap<String, Peer> = HashMap::new();
    for host in active_connections() {
        if own.contains(&host) || host.starts_with("127.") {
            continue;
        }
        peers.insert(host.clone(), Peer { host, user: String::new(), active: true, last_seen: None });
    }
    // Neueste Log-Datei zuletzt lesen, damit frischere Zeiten die älteren ersetzen.
    for (time, user, host) in logins() {
        if own.contains(&host) || host.starts_with("127.") {
            continue;
        }
        match peers.get_mut(&host) {
            Some(p) => {
                p.user = user;
                p.last_seen = Some(time);
            }
            None => {
                peers.insert(host.clone(), Peer { host, user, active: false, last_seen: Some(time) });
            }
        }
    }
    let mut result: Vec<_> = peers.into_values().collect();
    result.sort_by(|a, b| b.active.cmp(&a.active).then(b.last_seen.cmp(&a.last_seen)));
    result
}

/// Offene eingehende SSH-Verbindungen. Auf Linux liefert `ss` die Liste,
/// sonst `netstat`. Nur gelesen, nichts verändert.
fn active_connections() -> Vec<String> {
    let out = if cfg!(target_os = "linux") {
        Command::new("ss").args(["-H", "-tn", "state", "established", "( sport = :22 )"]).output()
    } else {
        Command::new("netstat").args(["-an", "-p", "tcp"]).output()
    };
    let Ok(out) = out else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(parse_connection_line)
        .collect()
}

/// Extrahiert die Peer-Adresse aus einer Zeile von `ss` oder `netstat`.
/// Gesucht wird die lokale Seite mit Port 22; die nächste Spalte ist der Peer.
fn parse_connection_line(line: &str) -> Option<String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let i = parts.iter().position(|p| p.ends_with(":22") || p.ends_with(".22"))?;
    let peer = parts.get(i + 1)?;
    let host = peer.rsplit_once([':', '.']).map(|(h, _)| h).unwrap_or(peer);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    // '*.*' oder leer ist kein nutzbarer Host.
    host.contains(|c: char| c.is_ascii_digit()).then(|| host.to_string())
}

/// Erfolgreiche Anmeldungen aus dem SSH-Log als (Zeit, Benutzer, IP).
/// Ohne Leserecht auf die Log-Dateien bleibt das Ergebnis leer.
fn logins() -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for path in ["/var/log/secure", "/var/log/auth.log.1", "/var/log/auth.log"] {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        found.extend(text.lines().filter_map(parse_login_line));
    }
    found
}

/// Zerlegt eine Zeile wie
/// «2026-12-23T01:41:02+01:00 host sshd[1]: Accepted publickey for coco from 192.168.1.41 port 58591 ssh2»
/// in (Zeit, Benutzer, IP). ISO-Zeiten werden auf Minuten gekürzt.
fn parse_login_line(line: &str) -> Option<(String, String, String)> {
    let (_, rest) = line.split_once("Accepted")?;
    let (_, rest) = rest.split_once(" for ")?;
    let (user, rest) = rest.split_once(" from ")?;
    let host = rest.split_whitespace().next()?.trim();
    let user = user.trim();
    if host.is_empty() || user.is_empty() {
        return None;
    }
    let stamp = line.split_whitespace().next().unwrap_or("");
    let time = match stamp.split_once('T') {
        Some((date, clock)) => format!("{date} {}", &clock.get(..5).unwrap_or(clock)),
        None => stamp.to_string(),
    };
    Some((time, user.to_string(), host.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_peer_from_ss_line() {
        assert_eq!(parse_connection_line("0 0 192.168.1.42:22 192.168.1.41:55960").as_deref(), Some("192.168.1.41"));
    }

    #[test]
    fn reads_peer_from_netstat_line() {
        assert_eq!(
            parse_connection_line("tcp4 0 0 192.168.1.42.22 192.168.1.41.55960 ESTABLISHED").as_deref(),
            Some("192.168.1.41")
        );
        // Ohne Zieladresse findet die App nichts, darum wird '*' übersprungen.
        assert!(parse_connection_line("tcp4 0 0 *.22 *.* ESTABLISHED").is_none());
    }

    #[test]
    fn reads_user_and_ip_from_log() {
        let line = "2026-12-23T01:41:02.086152+01:00 CocoOS sshd-session[103257]: Accepted publickey for coco from 192.168.1.41 port 58591 ssh2: ED25519";
        assert_eq!(
            parse_login_line(line),
            Some(("2026-12-23 01:41".into(), "coco".into(), "192.168.1.41".into()))
        );
    }

    #[test]
    fn ignores_lines_without_login() {
        assert!(parse_login_line("2026-12-23T01:41:02+01:00 CocoOS sshd[1]: Connection closed by 192.168.1.41").is_none());
    }
}