//! Prüft, ob ein Computer erreichbar ist und ob dort SSH antwortet.
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Deserialize)]
pub struct Target {
    pub id: String,
    pub host: String,
    pub port: u16,
}

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// SSH antwortet.
    Online,
    /// Der Computer antwortet, SSH aber nicht.
    SshOff,
    /// Keine Antwort.
    Offline,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub id: String,
    pub status: Status,
    pub os_guess: Option<&'static str>,
}

pub fn check_all(targets: &[Target]) -> Vec<CheckResult> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = targets
            .iter()
            .map(|t| (t, scope.spawn(|| check(&t.host, t.port))))
            .collect();
        jobs.into_iter()
            .map(|(t, job)| {
                let (status, os_guess) = job.join().unwrap_or((Status::Offline, None));
                CheckResult { id: t.id.clone(), status, os_guess }
            })
            .collect()
    })
}

pub fn check(host: &str, port: u16) -> (Status, Option<&'static str>) {
    let Ok(addrs) = (host, port).to_socket_addrs() else {
        return (Status::Offline, None);
    };
    let mut answered = false;
    for addr in addrs.take(3) {
        match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(stream) => {
                answered = true;
                let banner = read_banner(stream);
                if banner.contains("SSH-") {
                    return (Status::Online, guess_os(&banner));
                }
            }
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => answered = true,
            Err(_) => {}
        }
    }
    if answered || ping(host) {
        (Status::SshOff, None)
    } else {
        (Status::Offline, None)
    }
}

/// Ein SSH-Server stellt sich mit einer Zeile wie «SSH-2.0-OpenSSH_9.6p1 Ubuntu» vor.
pub fn read_banner(mut stream: TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let mut data = Vec::new();
    let mut buf = [0u8; 256];
    while data.len() < 1024 {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => data.extend_from_slice(&buf[..n]),
            _ => break,
        }
        let text = String::from_utf8_lossy(&data);
        if text.find("SSH-").is_some_and(|i| text[i..].contains('\n')) {
            break;
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

pub fn guess_os(banner: &str) -> Option<&'static str> {
    [
        ("Windows", "Windows"),
        ("Ubuntu", "Ubuntu Linux"),
        ("Raspbian", "Raspberry Pi OS"),
        ("Debian", "Debian Linux"),
    ]
    .into_iter()
    .find(|(needle, _)| banner.contains(needle))
    .map(|(_, os)| os)
}

fn ping(host: &str) -> bool {
    // Nie etwas an den Befehl geben, das wie eine Option aussieht.
    if host.starts_with(['-', '/']) {
        return false;
    }
    let mut cmd = Command::new("ping");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.args(["-n", "1", "-w", "1500"]).creation_flags(0x0800_0000);
    }
    #[cfg(target_os = "macos")]
    cmd.args(["-c", "1", "-t", "2"]);
    #[cfg(all(unix, not(target_os = "macos")))]
    cmd.args(["-c", "1", "-W", "2"]);
    let Ok(out) = cmd.arg(host).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
        return false;
    };
    // Windows meldet auch bei «Zielhost nicht erreichbar» Erfolg, darum zusätzlich TTL suchen.
    out.status.success() && String::from_utf8_lossy(&out.stdout).to_lowercase().contains("ttl")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn ssh_answers() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.write_all(b"SSH-2.0-OpenSSH_for_Windows_9.5\r\n").unwrap();
        });
        assert_eq!(check("127.0.0.1", port), (Status::Online, Some("Windows")));
    }

    #[test]
    fn closed_port_is_ssh_off() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(check("127.0.0.1", port).0, Status::SshOff);
    }

    #[test]
    fn unknown_name_is_offline() {
        assert_eq!(check("gibt-es-nicht.invalid", 22).0, Status::Offline);
    }

    #[test]
    fn every_device_gets_a_result() {
        let targets: Vec<_> = (0..20)
            .map(|i| Target { id: i.to_string(), host: "gibt-es-nicht.invalid".into(), port: 22 })
            .collect();
        assert_eq!(check_all(&targets).len(), 20);
    }

    #[test]
    fn options_are_not_passed_to_ping() {
        assert!(!ping("-c100"));
    }
}
