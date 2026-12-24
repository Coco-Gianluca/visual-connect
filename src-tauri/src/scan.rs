//! Sucht im eigenen Heimnetz nach Computern, auf denen SSH antwortet.
//! Es wird nur die Begrüssung des SSH-Servers gelesen, nie eine Anmeldung versucht.
use crate::check::{guess_os, read_banner};
use crate::peers::{self, Peer};
use crate::ssh_config;
use serde::Serialize;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

const SSH: u16 = 22;
/// Laptops im WLAN brauchen manchmal etwas länger für die erste Antwort.
const TIMEOUT: Duration = Duration::from_secs(2);
const NAME_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub name: String,
    pub host: String,
    pub user: String,
    pub port: u16,
    pub os_guess: Option<&'static str>,
    /// Stammt aus ~/.ssh/config statt aus dem Heimnetz.
    pub saved: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub computers: Vec<Computer>,
    /// Haben sich hier angemeldet, antworten selbst aber nicht auf SSH.
    pub peers: Vec<Peer>,
    /// Falsch, wenn dieser Computer in keinem Heimnetz ist.
    pub network: bool,
}

pub fn search(known_hosts: &[String]) -> SearchResult {
    let own: Vec<Ipv4Addr> = own_interfaces().into_iter().map(|(_, ip)| ip).collect();
    let targets = neighbours(&own);
    let known_ips = resolve_all(known_hosts);

    let saved: Vec<_> = ssh_config::read_default()
        .into_iter()
        .filter(|f| !known_hosts.iter().any(|h| h.eq_ignore_ascii_case(&f.host)))
        .collect();
    let saved_ips = resolve_all(&saved.iter().map(|f| f.host.clone()).collect::<Vec<_>>());

    let mut computers: Vec<Computer> = saved
        .into_iter()
        .map(|f| Computer {
            name: f.name,
            host: f.host,
            user: f.user,
            port: f.port,
            os_guess: None,
            saved: true,
        })
        .collect();
    computers.extend(scan(&targets, SSH).into_iter().filter(|c| {
        c.host.parse::<IpAddr>().is_ok_and(|ip| !known_ips.contains(&ip) && !saved_ips.contains(&ip))
    }));

    // Was schon in der App, gespeichert oder eben gefunden ist, erscheint nicht nochmals.
    let mut skip: Vec<IpAddr> = known_ips.into_iter().chain(saved_ips).collect();
    skip.extend(computers.iter().filter_map(|c| c.host.parse::<IpAddr>().ok()));
    skip.extend(own.iter().map(|ip| IpAddr::V4(*ip)));
    let mut peers = peers::list(&skip);
    std::thread::scope(|scope| {
        for p in peers.iter_mut() {
            scope.spawn(|| p.name = p.host.parse().ok().and_then(name_of).unwrap_or_default());
        }
    });
    SearchResult { computers, peers, network: !targets.is_empty() }
}

/// Nur private Adressen: Fremde Netze im Internet werden nie durchsucht.
/// Docker und Bridges übersehen: ihre Netze liegen auf diesem Rechner selbst und
/// bringen keine Nachbarn hervor.
pub fn own_interfaces() -> Vec<(String, Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| {
            let n = i.name.to_ascii_lowercase();
            !n.starts_with("docker") && !n.starts_with("br-") && !n.starts_with("veth") && n != "lo"
        })
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if ip.is_private() => Some((i.name, ip)),
            _ => None,
        })
        .collect()
}

/// Alle Nachbarn mit den gleichen ersten drei Zahlen, zum Beispiel 192.168.1.1 bis 192.168.1.254.
fn neighbours(own: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let nets: BTreeSet<[u8; 3]> = own.iter().map(|ip| {
        let o = ip.octets();
        [o[0], o[1], o[2]]
    }).collect();
    nets.into_iter()
        .flat_map(|[a, b, c]| (1..=254).map(move |d| Ipv4Addr::new(a, b, c, d)))
        .filter(|ip| !own.contains(ip))
        .collect()
}

/// Adressen im Heimnetz, an denen auf diesem Port SSH antwortet, ohne die genannten.
pub fn answering(port: u16, except: &[String]) -> Vec<String> {
    let own: Vec<Ipv4Addr> = own_interfaces().into_iter().map(|(_, ip)| ip).collect();
    let used = resolve_all(except);
    let targets: Vec<Ipv4Addr> = neighbours(&own).into_iter().filter(|ip| !used.contains(&IpAddr::V4(*ip))).collect();
    scan(&targets, port).into_iter().map(|c| c.host).collect()
}

fn scan(targets: &[Ipv4Addr], port: u16) -> Vec<Computer> {
    let mut found = Vec::new();
    for group in targets.chunks(254) {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = group
                .iter()
                .filter_map(|&ip| {
                    std::thread::Builder::new()
                        .stack_size(256 * 1024)
                        .spawn_scoped(scope, move || probe(ip, port))
                        .ok()
                })
                .collect();
            found.extend(jobs.into_iter().filter_map(|j| j.join().ok().flatten()));
        });
    }
    found
}

fn probe(ip: Ipv4Addr, port: u16) -> Option<Computer> {
    let stream = TcpStream::connect_timeout(&SocketAddr::from((ip, port)), TIMEOUT).ok()?;
    let banner = read_banner(stream);
    if !banner.contains("SSH-") {
        return None;
    }
    Some(Computer {
        name: name_of(IpAddr::V4(ip)).unwrap_or_default(),
        host: ip.to_string(),
        user: String::new(),
        port,
        os_guess: guess_os(&banner),
        saved: false,
    })
}

/// Fragt den Router nach dem Namen. Ohne Antwort gibt es nach kurzer Zeit keinen Namen.
fn name_of(ip: IpAddr) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(dns_lookup::lookup_addr(&ip).ok());
    });
    short_name(&rx.recv_timeout(NAME_TIMEOUT).ok()??)
}

/// Macht aus «cettina.fritz.box» den Namen «cettina».
fn short_name(full: &str) -> Option<String> {
    if full.parse::<IpAddr>().is_ok() {
        return None;
    }
    let first = full.split('.').next()?.trim();
    (!first.is_empty()).then(|| first.to_string())
}

fn resolve_all(hosts: &[String]) -> Vec<IpAddr> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = hosts
            .iter()
            .map(|h| scope.spawn(move || (h.as_str(), SSH).to_socket_addrs().map(|a| a.collect::<Vec<_>>())))
            .collect();
        jobs.into_iter()
            .filter_map(|j| j.join().ok()?.ok())
            .flatten()
            .map(|a| a.ip().to_canonical())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn neighbours_skip_own_address_and_duplicates() {
        let own = [Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(192, 168, 1, 21)];
        let n = neighbours(&own);
        assert_eq!(n.len(), 252);
        assert!(!n.contains(&own[0]));
        assert!(n.contains(&Ipv4Addr::new(192, 168, 1, 254)));
        assert!(neighbours(&[]).is_empty());
    }

    #[test]
    fn finds_only_ssh_servers() {
        let serve = |text: &'static [u8]| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                s.write_all(text).unwrap();
            });
            port
        };
        let me = [Ipv4Addr::LOCALHOST];
        let ssh = scan(&me, serve(b"SSH-2.0-OpenSSH_10.0\r\n"));
        assert_eq!(ssh.len(), 1);
        assert_eq!(ssh[0].host, "127.0.0.1");
        assert!(scan(&me, serve(b"HTTP/1.1 400 Bad Request\r\n")).is_empty());
    }

    #[test]
    fn names_are_shortened() {
        assert_eq!(short_name("cettina.fritz.box").as_deref(), Some("cettina"));
        assert_eq!(short_name("CocoOS").as_deref(), Some("CocoOS"));
        assert_eq!(short_name("192.168.1.5"), None);
        assert_eq!(short_name(""), None);
    }
}
