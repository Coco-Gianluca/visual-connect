//! Zeigt Computer, die sich per SSH mit diesem Rechner verbinden oder es waren.
//! Die reine Netzwerksuche findet nur Geräte, auf denen ein SSH-Server antwortet.
//! Diese Ansicht ergänzt alle, die sich hier einloggen – aus offenen Verbindungen
//! und dem Anmelde-Log. Beides wird nur gelesen.
use serde::Serialize;
use std::collections::HashMap;
use std::net::IpAddr;
use std::process::{Command, Stdio};

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub host: String,
    /// Name aus dem Heimnetz, falls der Router ihn kennt.
    pub name: String,
    /// Konto auf *diesem* Rechner, mit dem sich der Peer angemeldet hat.
    pub login: String,
    /// Hat gerade eine offene SSH-Verbindung zu diesem Rechner.
    pub active: bool,
    /// Zeit der letzten erfolgreichen Anmeldung, zum Beispiel «23.12.2026, 01:41».
    pub last_seen: Option<String>,
}

#[derive(Debug, PartialEq)]
struct Login {
    time: String,
    user: String,
    ip: IpAddr,
}

/// Alle Peers ohne die Adressen in `skip`: zuerst offene Verbindungen, dann die jüngsten.
pub fn list(skip: &[IpAddr]) -> Vec<Peer> {
    collect(active_connections(), logins(), skip)
}

/// `logins` muss von alt nach neu sortiert sein.
fn collect(active: Vec<IpAddr>, logins: Vec<Login>, skip: &[IpAddr]) -> Vec<Peer> {
    let mut found: HashMap<IpAddr, (Peer, usize)> = HashMap::new();
    let wanted = |ip: &IpAddr| !ip.is_loopback() && !ip.is_unspecified() && !skip.contains(ip);
    let new = |ip: &IpAddr, active| Peer {
        host: ip.to_string(),
        name: String::new(),
        login: String::new(),
        active,
        last_seen: None,
    };
    for ip in active.iter().filter(|ip| wanted(ip)) {
        found.entry(*ip).or_insert_with(|| (new(ip, true), 0));
    }
    for (n, l) in logins.into_iter().enumerate().filter(|(_, l)| wanted(&l.ip)) {
        let (peer, order) = found.entry(l.ip).or_insert_with(|| (new(&l.ip, false), 0));
        peer.login = l.user;
        peer.last_seen = Some(l.time);
        *order = n + 1;
    }
    let mut list: Vec<_> = found.into_values().collect();
    list.sort_by(|(a, x), (b, y)| b.active.cmp(&a.active).then(y.cmp(x)).then(a.host.cmp(&b.host)));
    list.into_iter().map(|(p, _)| p).collect()
}

/// Startet ein Hilfsprogramm des Systems und liefert seine Ausgabe.
fn output(program: &str, args: &[&str]) -> String {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    // Im AppImage zeigt diese Variable auf fremde Bibliotheken.
    cmd.env_remove("LD_LIBRARY_PATH");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Kein schwarzes Fenster aufblitzen lassen.
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Offene eingehende SSH-Verbindungen.
fn active_connections() -> Vec<IpAddr> {
    if cfg!(target_os = "linux") {
        let text = output("ss", &["-H", "-tn", "state", "established", "( sport = :22 )"]);
        text.lines().filter_map(parse_ss_line).collect()
    } else if cfg!(windows) {
        // `netstat` übersetzt den Zustand je nach Sprache von Windows, PowerShell nicht.
        let script = "Get-NetTCPConnection -LocalPort 22 -State Established -ErrorAction SilentlyContinue | ForEach-Object RemoteAddress";
        let text = output("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script]);
        text.lines().filter_map(parse_ip).collect()
    } else {
        output("netstat", &["-an", "-p", "tcp"]).lines().filter_map(parse_netstat_line).collect()
    }
}

/// Einheitliche Schreibweise: ohne Klammern und Zone, und «::ffff:1.2.3.4» wird «1.2.3.4».
fn parse_ip(text: &str) -> Option<IpAddr> {
    let text = text.trim().trim_start_matches('[').trim_end_matches(']');
    let text = text.split('%').next()?;
    text.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

/// «0 0 192.168.1.42:22 192.168.1.41:55960»
fn parse_ss_line(line: &str) -> Option<IpAddr> {
    let peer = line.split_whitespace().nth(3)?;
    parse_ip(peer.rsplit_once(':')?.0)
}

/// «tcp4 0 0 192.168.1.42.22 192.168.1.41.55960 ESTABLISHED», so auf macOS.
fn parse_netstat_line(line: &str) -> Option<IpAddr> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let [_, _, _, local, peer, "ESTABLISHED", ..] = parts[..] else { return None };
    if local.rsplit_once('.')?.1 != "22" {
        return None;
    }
    parse_ip(peer.rsplit_once('.')?.0)
}

/// Erfolgreiche Anmeldungen, von alt nach neu. Ohne Leserecht bleibt das Ergebnis leer.
fn logins() -> Vec<Login> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let mut found: Vec<Login> = Vec::new();
    for path in ["/var/log/secure", "/var/log/auth.log.1", "/var/log/auth.log"] {
        let Ok(data) = std::fs::read(path) else { continue };
        found.extend(String::from_utf8_lossy(&data).lines().filter_map(parse_login_line));
    }
    if found.is_empty() {
        // Fedora und andere führen nur das Journal von systemd.
        let args = [
            "-q", "--no-pager", "-o", "short-iso", "-S", "-90days", "-n", "20000",
            "SYSLOG_IDENTIFIER=sshd", "SYSLOG_IDENTIFIER=sshd-session",
        ];
        found.extend(output("journalctl", &args).lines().filter_map(parse_login_line));
    }
    found
}

/// Zerlegt eine Zeile wie
/// «2026-12-23T01:41:02+01:00 host sshd[1]: Accepted publickey for coco from 192.168.1.41 port 58591 ssh2».
/// «Accepted» muss am Anfang der Meldung stehen: Bei Fehlversuchen steht der Name, den der
/// Fremde eingibt, ebenfalls im Log und könnte sonst eine Anmeldung vortäuschen.
fn parse_login_line(line: &str) -> Option<Login> {
    let (head, message) = line.split_once("]: ")?;
    if !head.contains(" sshd") {
        return None;
    }
    let (_, rest) = message.strip_prefix("Accepted ")?.split_once(" for ")?;
    let (user, rest) = rest.rsplit_once(" from ")?;
    let ip = parse_ip(rest.split_whitespace().next()?)?;
    let user = user.trim();
    if user.is_empty() {
        return None;
    }
    Some(Login { time: readable_time(head)?, user: user.into(), ip })
}

/// Kennt «2026-12-23T01:41:02+01:00» und die ältere Form «Dec 23 01:41:02», die kein Jahr hat.
fn readable_time(head: &str) -> Option<String> {
    let mut words = head.split_whitespace();
    let first = words.next()?;
    if let Some((date, clock)) = first.split_once('T') {
        let [year, month, day] = date.split('-').collect::<Vec<_>>()[..] else { return None };
        return Some(format!("{day}.{month}.{year}, {}", clock.get(..5)?));
    }
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.iter().position(|m| *m == first)? + 1;
    let day: u8 = words.next()?.parse().ok()?;
    Some(format!("{day:02}.{month:02}., {}", words.next()?.get(..5)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn reads_peer_from_ss_line() {
        assert_eq!(parse_ss_line("0 0 192.168.1.42:22 192.168.1.41:55960"), Some(ip("192.168.1.41")));
        assert_eq!(
            parse_ss_line("0 0 [::ffff:192.168.1.42]:22 [::ffff:192.168.1.41]:55960"),
            Some(ip("192.168.1.41"))
        );
        assert_eq!(parse_ss_line("0 0 [fe80::1%eth0]:22 [fe80::2%eth0]:5"), Some(ip("fe80::2")));
    }

    #[test]
    fn reads_only_open_incoming_connections_from_netstat() {
        let read = parse_netstat_line;
        assert_eq!(read("tcp4 0 0 192.168.1.42.22 192.168.1.41.55960 ESTABLISHED"), Some(ip("192.168.1.41")));
        assert_eq!(read("tcp4 0 0 *.22 *.* LISTEN"), None);
        assert_eq!(read("tcp4 0 0 192.168.1.42.22 192.168.1.41.55960 TIME_WAIT"), None);
        // Ausgehend: Dieser Rechner verbindet sich mit einem anderen.
        assert_eq!(read("tcp4 0 0 192.168.1.42.55960 192.168.1.41.22 ESTABLISHED"), None);
    }

    #[test]
    fn reads_logins() {
        let line = "2026-12-23T01:41:02.086152+01:00 CocoOS sshd-session[103257]: Accepted publickey for coco from 192.168.1.41 port 58591 ssh2: ED25519";
        let login = |time: &str| Some(Login { time: time.into(), user: "coco".into(), ip: ip("192.168.1.41") });
        assert_eq!(parse_login_line(line), login("23.12.2026, 01:41"));
        let old = "Dec  3 01:41:02 CocoOS sshd[1]: Accepted password for coco from 192.168.1.41 port 5 ssh2";
        assert_eq!(parse_login_line(old), login("03.12., 01:41"));
    }

    #[test]
    fn ignores_other_and_forged_lines() {
        for line in [
            "2026-12-23T01:41:02+01:00 CocoOS sshd[1]: Connection closed by 192.168.1.41",
            "2026-12-23T01:41:02+01:00 CocoOS sshd[1]: Invalid user Accepted password for root from 1.2.3.4 from 5.6.7.8 port 9",
            "2026-12-23T01:41:02+01:00 CocoOS other[1]: Accepted password for coco from 192.168.1.41 port 5",
        ] {
            assert_eq!(parse_login_line(line), None, "{line}");
        }
    }

    #[test]
    fn merges_sorts_and_skips() {
        let login = |time: &str, host| Login { time: time.into(), user: "coco".into(), ip: ip(host) };
        let peers = collect(
            vec![ip("10.0.0.3"), ip("10.0.0.3"), ip("127.0.0.1"), ip("0.0.0.0")],
            vec![login("alt", "10.0.0.1"), login("mittel", "10.0.0.2"), login("neu", "10.0.0.1"), login("neu", "10.0.0.9")],
            &[ip("10.0.0.9")],
        );
        let short: Vec<_> = peers.iter().map(|p| (p.host.as_str(), p.active, p.last_seen.as_deref())).collect();
        assert_eq!(
            short,
            [("10.0.0.3", true, None), ("10.0.0.1", false, Some("neu")), ("10.0.0.2", false, Some("mittel"))]
        );
    }
}
