//! Der Computer, auf dem die App läuft: Adresse, SSH-Status, Ein- und Ausschalten.
use crate::{scan, system};
use serde::Serialize;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Ssh {
    On,
    Off,
    /// Auf diesem Computer ist kein SSH-Server installiert.
    Missing,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Own {
    pub name: String,
    pub os: String,
    pub user: String,
    /// Die Adresse, über die andere diesen Computer normalerweise erreichen.
    pub address: Option<String>,
    pub more: Vec<String>,
    /// «WLAN» oder «LAN», falls bekannt.
    pub network: Option<&'static str>,
    pub ssh: Ssh,
    /// Nichts, wenn das System keinen getrennten Autostart kennt (macOS).
    pub autostart: Option<bool>,
    /// Falsch auf macOS: Dort schaltet man in den Systemeinstellungen um.
    pub can_switch: bool,
}

pub fn info() -> Own {
    let primary = primary_address();
    let service = service();
    let ssh = if answers() {
        Ssh::On
    } else if service.is_some() || cfg!(target_os = "macos") {
        Ssh::Off
    } else {
        Ssh::Missing
    };
    let all = scan::own_interfaces();
    Own {
        name: dns_lookup::get_hostname()
            .ok()
            .and_then(|n| n.split('.').next().map(String::from))
            .unwrap_or_default(),
        os: os_name(),
        user: std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default(),
        network: primary.and_then(|ip| all.iter().find(|(_, a)| IpAddr::V4(*a) == ip)).and_then(|(n, _)| kind(n)),
        more: all
            .iter()
            .map(|(_, ip)| IpAddr::V4(*ip))
            .filter(|ip| Some(*ip) != primary)
            .map(|ip| ip.to_string())
            .collect(),
        address: primary.map(|ip| ip.to_string()),
        ssh,
        autostart: service.map(|s| s.autostart),
        can_switch: !cfg!(target_os = "macos"),
    }
}

/// Fragt das System, welche eigene Adresse es für Verbindungen nach aussen nimmt.
/// Bei UDP wird dafür nichts gesendet.
pub fn primary_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback())
        .then_some(ip)
        .or_else(|| scan::own_interfaces().first().map(|(_, ip)| IpAddr::V4(*ip)))
}

fn kind(interface: &str) -> Option<&'static str> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let base = std::path::Path::new("/sys/class/net").join(interface);
    if base.join("wireless").exists() {
        Some("WLAN")
    } else if base.join("device").exists() {
        Some("LAN")
    } else {
        None
    }
}

fn os_name() -> String {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/etc/os-release").ok().and_then(|text| {
        let line = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
        Some(line.trim_matches('"').to_string())
    });
    #[cfg(target_os = "macos")]
    let name = Some(format!("macOS {}", system::output("sw_vers", &["-productVersion"]).trim()));
    // Windows 11 meldet sich weiterhin als Version 10, nur die Build-Nummer unterscheidet sie.
    #[cfg(windows)]
    let name = system::output("cmd.exe", &["/c", "ver"])
        .split("10.0.")
        .nth(1)
        .and_then(|v| v.split(['.', ']']).next()?.trim().parse::<u32>().ok())
        .map(|build| if build >= 22000 { "Windows 11" } else { "Windows 10" }.to_string());
    name.unwrap_or_else(|| std::env::consts::OS.to_string())
}

/// Antwortet auf diesem Computer ein SSH-Server?
fn answers() -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], 22)), Duration::from_secs(1)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut start = [0u8; 4];
    s.read_exact(&mut start).is_ok() && &start == b"SSH-"
}

struct Service {
    autostart: bool,
}

/// Der SSH-Dienst des Systems, falls er installiert ist.
#[cfg(target_os = "linux")]
fn service() -> Option<Service> {
    let text = system::output(
        "systemctl",
        &["list-unit-files", "--no-legend", "--no-pager", "ssh.service", "sshd.service", "ssh.socket", "sshd.socket"],
    );
    read_units(&text)
}

/// Zeilen wie «ssh.service enabled enabled». Neuere Ubuntu- und Mint-Versionen starten SSH über ssh.socket.
#[cfg(any(target_os = "linux", test))]
fn read_units(text: &str) -> Option<Service> {
    let units: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some((w.next()?, w.next()?))
        })
        .collect();
    units
        .iter()
        .any(|(name, _)| name.ends_with(".service"))
        .then(|| Service { autostart: units.iter().any(|(_, state)| *state == "enabled") })
}

#[cfg(windows)]
fn service() -> Option<Service> {
    let text = system::output("reg.exe", &["query", r"HKLM\SYSTEM\CurrentControlSet\Services\sshd", "/v", "Start"]);
    let start = text.split_whitespace().last()?;
    start.starts_with("0x").then(|| Service { autostart: start == "0x2" })
}

#[cfg(target_os = "macos")]
fn service() -> Option<Service> {
    None
}

/// Wartet kurz, bis der Dienst wirklich im gewünschten Zustand ist.
fn wait_until(on: bool) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        if answers() == on {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(if on {
        tr!("SSH wurde gestartet, antwortet aber nicht. Vielleicht benutzt es einen anderen Port als 22.", "SSH was started but does not answer. It may use a port other than 22.")
    } else {
        tr!("SSH antwortet immer noch. Vielleicht läuft ein zweiter SSH-Server.", "SSH still answers. A second SSH server may be running.")
    })
}

#[cfg(target_os = "linux")]
const UNIT: &str = "u=ssh; systemctl cat ssh.service >/dev/null 2>&1 || u=sshd; ";
#[cfg(target_os = "linux")]
const RESET: &str = "systemctl reset-failed $u.socket $u.service 2>/dev/null; ";

#[cfg(target_os = "linux")]
pub fn switch(on: bool) -> Result<(), String> {
    system::as_root(&if on {
        // Ist der Socket fürs Starten zuständig, gehört er zuerst gestartet.
        // `reset-failed` hebt die Sperre auf, die nach mehrmaligem schnellem Umschalten greift.
        format!("{UNIT}{RESET}if systemctl is-enabled --quiet $u.socket 2>/dev/null; then systemctl start $u.socket; else systemctl start $u.service; fi")
    } else {
        // Ohne den Socket zu stoppen, würde die nächste Anfrage SSH sofort wieder starten.
        format!("{UNIT}systemctl stop $u.socket 2>/dev/null; systemctl stop $u.service")
    })?;
    wait_until(on)
}

#[cfg(target_os = "linux")]
pub fn autostart(on: bool) -> Result<(), String> {
    let was_on = answers();
    let change = if on { "systemctl enable $u.service" } else { "systemctl disable $u.socket 2>/dev/null; systemctl disable $u.service" };
    // Ändert man das bei laufendem Dienst, verliert systemd ihn aus den Augen: SSH liefe weiter, liesse
    // sich aber nicht mehr stoppen. Darum vorher anhalten. Offene Verbindungen bleiben dabei bestehen.
    system::as_root(&format!(
        "{UNIT}r=; systemctl is-active --quiet $u.service && r=1; [ -z \"$r\" ] || systemctl stop $u.service; \
         {change}; c=$?; {RESET}[ -z \"$r\" ] || systemctl start $u.service; exit $c"
    ))?;
    if was_on { wait_until(true) } else { Ok(()) }
}

#[cfg(target_os = "linux")]
pub fn install() -> Result<(), String> {
    system::as_root(
        "if command -v apt-get >/dev/null; then apt-get update; DEBIAN_FRONTEND=noninteractive apt-get install -y openssh-server; \
         elif command -v dnf >/dev/null; then dnf install -y openssh-server; \
         elif command -v pacman >/dev/null; then pacman -S --noconfirm openssh; \
         elif command -v zypper >/dev/null; then zypper --non-interactive install openssh; else exit 9; fi",
    )
}

#[cfg(windows)]
pub fn switch(on: bool) -> Result<(), String> {
    system::as_admin(&[if on { "ssh-on" } else { "ssh-off" }])?;
    wait_until(on)
}

#[cfg(windows)]
pub fn autostart(on: bool) -> Result<(), String> {
    system::as_admin(&[if on { "autostart-on" } else { "autostart-off" }])
}

#[cfg(windows)]
pub fn install() -> Result<(), String> {
    system::as_admin(&["install"])?;
    service().map(|_| ()).ok_or_else(|| tr!("Windows hat den SSH-Server nicht installiert. Bist du mit dem Internet verbunden?", "Windows did not install the SSH server. Are you connected to the internet?"))
}

#[cfg(target_os = "macos")]
pub fn switch(_: bool) -> Result<(), String> {
    system::code("open", &["x-apple.systempreferences:com.apple.preferences.sharing?Services_RemoteLogin"]);
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn autostart(_: bool) -> Result<(), String> {
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn install() -> Result<(), String> {
    Ok(())
}

/// Läuft nur mit Administratorrechten in einem zweiten, kurzen Start der App.
/// Es gibt nur diese festen Aufgaben.
#[cfg(windows)]
pub fn admin(task: &[String]) -> i32 {
    let run = |script: &str| {
        system::powershell(&format!("$ErrorActionPreference='Stop'; try {{ {script}; exit 0 }} catch {{ exit 3 }}")).unwrap_or(4)
    };
    let words: Vec<&str> = task.iter().map(String::as_str).collect();
    match words[..] {
        // Ein deaktivierter Dienst lässt sich nicht starten. Ohne Firewall-Regel kommt niemand herein.
        ["ssh-on"] => run(
            "if ((Get-CimInstance Win32_Service -Filter \"Name='sshd'\").StartMode -eq 'Disabled') { Set-Service sshd -StartupType Manual }; \
             Start-Service sshd; \
             if (-not (Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -ErrorAction SilentlyContinue)) { \
             New-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -DisplayName 'OpenSSH Server (sshd)' -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22 -Profile Private | Out-Null }",
        ),
        ["ssh-off"] => run("Stop-Service sshd -Force"),
        ["autostart-on"] => run("Set-Service sshd -StartupType Automatic"),
        ["autostart-off"] => run("Set-Service sshd -StartupType Manual"),
        ["install"] => run("Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' | Out-Null"),
        ["allow", kind, blob] => crate::access::edit_admin_file(kind, blob, true),
        ["deny", kind, blob] => crate::access::edit_admin_file(kind, blob, false),
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_systemd_units() {
        let auto = |t: &str| read_units(t).map(|s| s.autostart);
        assert_eq!(auto(""), None);
        assert_eq!(auto("sshd.service disabled disabled\nsshd.socket disabled disabled"), Some(false));
        assert_eq!(auto("ssh.service disabled enabled\nssh.socket enabled enabled"), Some(true));
        assert_eq!(auto("ssh.service enabled enabled\nsshd.service alias -"), Some(true));
        // Nur der Socket allein ist noch kein SSH-Server.
        assert_eq!(auto("ssh.socket enabled enabled"), None);
    }

    #[test]
    fn info_works_everywhere() {
        let i = info();
        assert!(!i.os.is_empty());
    }
}
