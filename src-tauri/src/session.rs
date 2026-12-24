//! Anmeldung per SSH. Passwörter bleiben nur so lange im Speicher, wie die Anmeldung dauert.
use crate::ssh_config;
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::{client::AgentClient, AgentIdentity};
use russh::keys::{
    known_hosts, load_secret_key, ssh_key, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey,
};
use russh::keys::PublicKeyOrCertificate;
use russh::{MethodKind, MethodSet};
use russh_sftp::client::{error::Error as SftpError, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

pub const KEY_NAME: &str = "visual_connect_ed25519";
const KNOWN_NAME: &str = "known_hosts";

#[derive(Deserialize, Clone, PartialEq)]
pub struct Login {
    pub id: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

pub struct Connection {
    pub login: Login,
    pub handle: Handle<Client>,
    pub sftp: SftpSession,
}

/// Was die Oberfläche nach einem Verbindungsversuch anzeigen soll.
#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Outcome {
    Ready,
    /// Der Computer ist noch unbekannt, oder er weist sich anders aus als beim letzten Mal.
    ConfirmHost { fingerprint: String, changed: bool },
    /// Kein Schlüssel hat gepasst.
    NeedPassword { wrong: bool, allowed: bool, locked_key: bool },
}

pub enum Attempt {
    Connected(Box<Connection>),
    Stopped(Outcome),
}

pub struct Client {
    host: String,
    port: u16,
    files: [PathBuf; 2],
    trust: Option<String>,
    stopped: Arc<Mutex<Option<Outcome>>>,
}

#[derive(Debug, PartialEq)]
enum Known {
    Yes,
    No,
    Changed,
}

/// Zuerst zählt die eigene Liste der App, danach die von SSH auf diesem Computer.
fn lookup(host: &str, port: u16, key: &PublicKey, files: &[PathBuf]) -> Known {
    for file in files {
        let keys = known_hosts::known_host_keys_path(host, port, file).unwrap_or_default();
        if keys.iter().any(|(_, k)| k.key_data() == key.key_data()) {
            return Known::Yes;
        }
        if keys.iter().any(|(_, k)| k.algorithm() == key.algorithm()) {
            return Known::Changed;
        }
    }
    Known::No
}

fn remember(host: &str, port: u16, key: &PublicKey, file: &Path) -> std::io::Result<()> {
    let name = if port == 22 { host.to_string() } else { format!("[{host}]:{port}") };
    let line = key.to_openssh().map_err(std::io::Error::other)?;
    let mut lines: Vec<String> = std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split(' ').next() != Some(name.as_str()) && !l.is_empty())
        .map(String::from)
        .collect();
    lines.push(format!("{name} {line}"));
    std::fs::write(file, lines.join("\n") + "\n")
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let known = lookup(&self.host, self.port, key, &self.files);
        if known == Known::Yes {
            return Ok(true);
        }
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        // Nur genau der Fingerabdruck zählt, den der Mensch vorher bestätigt hat.
        if self.trust.as_deref() == Some(fingerprint.as_str()) {
            let _ = remember(&self.host, self.port, key, &self.files[0]);
            return Ok(true);
        }
        *self.stopped.lock().unwrap() =
            Some(Outcome::ConfirmHost { fingerprint, changed: known == Known::Changed });
        Ok(false)
    }
}

fn text(e: impl std::fmt::Display) -> String {
    tr!("Die Verbindung hat nicht geklappt: {e}", "The connection did not work: {e}")
}

/// Merkt sich nur, wie sich ein Computer ausweist, und bricht dann ab.
struct Peek(Arc<Mutex<Option<PublicKey>>>);

impl client::Handler for Peek {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        if let PublicKeyOrCertificate::PublicKey { key, .. } = key {
            *self.0.lock().unwrap() = Some(key.clone());
        }
        Ok(false)
    }
}

async fn host_key(host: &str, port: u16) -> Option<PublicKey> {
    let seen = Arc::new(Mutex::new(None));
    let look = async {
        let stream = tokio::net::TcpStream::connect((host, port)).await.ok()?;
        let _ = client::connect_stream(Arc::new(client::Config::default()), stream, Peek(seen.clone())).await;
        Some(())
    };
    let _ = timeout(Duration::from_secs(6), look).await;
    let key = seen.lock().unwrap().take();
    key
}

/// Sucht unter `hosts` den Computer, der früher unter `old` erreichbar war. Es zählt nur seine Kennung,
/// angemeldet wird nirgends. Gibt es keinen oder mehrere Treffer, bleibt alles, wie es ist.
pub async fn find_moved(dir: &Path, home: &Path, old: &str, port: u16, hosts: &[String]) -> Option<String> {
    let files = [dir.join(KNOWN_NAME), home.join(".ssh/known_hosts")];
    let known: Vec<PublicKey> = files
        .iter()
        .flat_map(|f| known_hosts::known_host_keys_path(old, port, f).unwrap_or_default())
        .map(|(_, k)| k)
        .collect();
    if known.is_empty() {
        return None;
    }
    let mut hits = vec![];
    for host in hosts {
        if let Some(key) = host_key(host, port).await {
            if known.iter().any(|k| k.key_data() == key.key_data()) {
                hits.push((host.clone(), key));
            }
        }
    }
    let [(host, key)] = &hits[..] else { return None };
    remember(host, port, key, &files[0]).ok()?;
    Some(host.clone())
}

/// Baut die verschlüsselte Verbindung auf, noch ohne Anmeldung.
async fn open(
    dir: &Path,
    home: &Path,
    login: &Login,
    trust: Option<String>,
) -> Result<Result<Handle<Client>, Outcome>, String> {
    let stopped = Arc::new(Mutex::new(None));
    let client = Client {
        host: login.host.clone(),
        port: login.port,
        files: [dir.join(KNOWN_NAME), home.join(".ssh/known_hosts")],
        trust,
        stopped: stopped.clone(),
    };
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        ..Default::default()
    };
    let stream = timeout(
        Duration::from_secs(8),
        tokio::net::TcpStream::connect((login.host.as_str(), login.port)),
    )
    .await
    .map_err(|_| tr!("Der Computer antwortet nicht. Ist er eingeschaltet und im gleichen Netzwerk?", "The computer does not answer. Is it switched on and on the same network?"))?
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::ConnectionRefused => {
            tr!("Der Computer ist erreichbar, aber SSH ist wahrscheinlich ausgeschaltet.", "The computer can be reached, but SSH is probably turned off.")
        }
        _ => tr!("Der Computer ist nicht erreichbar. Ist er eingeschaltet und im gleichen Netzwerk?", "The computer cannot be reached. Is it switched on and on the same network?"),
    })?;
    let _ = stream.set_nodelay(true);
    let result = timeout(
        Duration::from_secs(15),
        client::connect_stream(Arc::new(config), stream, client),
    )
    .await
    .map_err(|_| text(tr!("Zeit abgelaufen", "timed out")))?;
    match result {
        Ok(handle) => Ok(Ok(handle)),
        Err(e) => match stopped.lock().unwrap().take() {
            Some(outcome) => Ok(Err(outcome)),
            None => Err(text(e)),
        },
    }
}

pub async fn connect(
    dir: &Path,
    home: &Path,
    login: Login,
    password: Option<String>,
    trust: Option<String>,
) -> Result<Attempt, String> {
    let mut handle = match open(dir, home, &login, trust).await? {
        Ok(handle) => handle,
        Err(outcome) => return Ok(Attempt::Stopped(outcome)),
    };
    let user = login.user.clone();
    let mut locked_key = false;

    let methods = match handle.authenticate_none(user.as_str()).await.map_err(text)? {
        AuthResult::Success => None,
        AuthResult::Failure { remaining_methods, .. } => Some(remaining_methods),
    };
    if let Some(methods) = methods {
        let wrong = password.is_some();
        let ok = match password {
            Some(password) => with_password(&mut handle, &user, &password, &methods).await?,
            None => with_keys(&mut handle, dir, home, &login, &mut locked_key).await?,
        };
        if !ok {
            let allowed = accepts_password(&methods);
            return Ok(Attempt::Stopped(Outcome::NeedPassword { wrong, allowed, locked_key }));
        }
    }

    let channel = handle.channel_open_session().await.map_err(text)?;
    let no_sftp = |_| tr!("Dieser Computer erlaubt keine Dateiübertragung (SFTP ist ausgeschaltet).", "This computer does not allow file transfer (SFTP is turned off).");
    channel.request_subsystem(true, "sftp").await.map_err(|_| no_sftp(()))?;
    let config = russh_sftp::client::Config { request_timeout_secs: 30, ..Default::default() };
    let sftp = SftpSession::new_with_config(channel.into_stream(), config).await.map_err(|_| no_sftp(()))?;
    Ok(Attempt::Connected(Box::new(Connection { login, handle, sftp })))
}

fn accepts_password(methods: &MethodSet) -> bool {
    methods.contains(&MethodKind::Password) || methods.contains(&MethodKind::KeyboardInteractive)
}

async fn with_password(
    handle: &mut Handle<Client>,
    user: &str,
    password: &str,
    methods: &MethodSet,
) -> Result<bool, String> {
    if methods.contains(&MethodKind::Password) {
        return Ok(handle.authenticate_password(user, password).await.map_err(text)?.success());
    }
    // Manche Systeme fragen das Passwort als «Dialog» ab.
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await
        .map_err(text)?;
    for _ in 0..4 {
        let KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } = &reply else { break };
        // Nur eine einzelne verdeckte Frage ist das Passwort. Alles andere nicht beantworten.
        let answers = match prompts.as_slice() {
            [] => vec![],
            [p] if !p.echo => vec![password.to_string()],
            _ => return Ok(false),
        };
        reply = handle.authenticate_keyboard_interactive_respond(answers).await.map_err(text)?;
    }
    Ok(matches!(reply, KeyboardInteractiveAuthResponse::Success))
}

fn expand(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/").or(path.strip_prefix("%d/")) {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path),
    }
}

async fn try_key(handle: &mut Handle<Client>, user: &str, key: PrivateKey) -> Result<bool, String> {
    let hash = if key.algorithm().is_rsa() {
        handle.best_supported_rsa_hash().await.map_err(text)?.flatten()
    } else {
        None
    };
    let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
    Ok(handle.authenticate_publickey(user, key).await.map_err(text)?.success())
}

async fn with_keys(
    handle: &mut Handle<Client>,
    dir: &Path,
    home: &Path,
    login: &Login,
    locked: &mut bool,
) -> Result<bool, String> {
    let mut paths = vec![dir.join(KEY_NAME)];
    if let Ok(config) = std::fs::read_to_string(home.join(".ssh/config")) {
        for found in ssh_config::parse(&config, "") {
            if found.host.eq_ignore_ascii_case(&login.host) {
                paths.extend(found.identities.iter().map(|p| expand(p, home)));
            }
        }
    }
    paths.extend(["id_ed25519", "id_ecdsa", "id_rsa"].map(|n| home.join(".ssh").join(n)));

    // Server brechen nach etwa sechs Versuchen ab.
    let mut left = 5;
    let mut tried: Vec<PathBuf> = vec![];
    for path in paths {
        if left == 0 || tried.contains(&path) || !path.is_file() {
            continue;
        }
        match load_secret_key(&path, None) {
            Ok(key) => {
                left -= 1;
                if try_key(handle, &login.user, key).await? {
                    return Ok(true);
                }
            }
            Err(russh::keys::Error::KeyIsEncrypted) => *locked = true,
            Err(_) => {}
        }
        tried.push(path);
    }

    // Der Schlüsseldienst des Systems kennt auch Schlüssel mit eigenem Passwort.
    #[cfg(unix)]
    let agent = timeout(Duration::from_secs(2), AgentClient::connect_env()).await;
    #[cfg(windows)]
    let agent = timeout(
        Duration::from_secs(2),
        AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent"),
    )
    .await;
    let Ok(Ok(mut agent)) = agent else { return Ok(false) };
    let Ok(Ok(identities)) = timeout(Duration::from_secs(3), agent.request_identities()).await else {
        return Ok(false);
    };
    for identity in identities.into_iter().take(left) {
        let AgentIdentity::PublicKey { key, .. } = identity else { continue };
        let hash = if key.algorithm().is_rsa() {
            handle.best_supported_rsa_hash().await.map_err(text)?.flatten()
        } else {
            None
        };
        if let Ok(r) = handle.authenticate_publickey_with(login.user.as_str(), key, hash, &mut agent).await {
            if r.success() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Eigener Schlüssel der App. Der private Teil verlässt diesen Computer nie.
fn own_key(dir: &Path) -> Result<PrivateKey, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _guard = ONE.lock().map_err(|e| e.to_string())?;
    let path = dir.join(KEY_NAME);
    if path.exists() {
        return load_secret_key(&path, None).map_err(|e| tr!("Der Schlüssel der App ist nicht lesbar: {e}", "The key of the app cannot be read: {e}"));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    let key = PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&seed));
    seed.fill(0);
    let pem = key.to_openssh(ssh_key::LineEnding::LF).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(&path)
        .and_then(|mut f| f.write_all(pem.as_bytes()))
        .map_err(|e| e.to_string())?;
    Ok(key)
}

/// Öffentlicher Teil des eigenen Schlüssels. Er liegt auch als Datei daneben, damit ihn ein anderer
/// Computer lesen kann, der diesem hier den Zugriff erlauben will.
pub fn own_key_line(dir: &Path) -> Result<String, String> {
    let line = own_key(dir)?.public_key().to_openssh().map_err(|e| e.to_string())?;
    let path = dir.join(format!("{KEY_NAME}.pub"));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(line.as_str()) {
        std::fs::write(&path, &line).map_err(|e| e.to_string())?;
    }
    Ok(line)
}

fn missing(e: &SftpError) -> bool {
    matches!(e, SftpError::Status(s) if s.status_code == StatusCode::NoSuchFile)
}

/// Trägt den öffentlichen Schlüssel ein und prüft mit einer neuen Verbindung, ob er wirklich passt.
/// Bestehende Einträge werden nie überschrieben, nur ergänzt.
pub async fn setup_key(dir: &Path, home: &Path, c: &Connection) -> Result<(), String> {
    let fail = |e: SftpError| tr!("Der Schlüssel konnte nicht eingerichtet werden: {e}", "The key could not be set up: {e}");
    let key = own_key(dir)?;
    let line = key.public_key().to_openssh().map_err(|e| e.to_string())?;
    let rights = |mode| FileAttributes { permissions: Some(mode), ..FileAttributes::empty() };

    if let Err(e) = c.sftp.metadata(".ssh").await {
        if !missing(&e) {
            return Err(fail(e));
        }
        c.sftp.create_dir(".ssh").await.map_err(fail)?;
        c.sftp.set_metadata(".ssh", rights(0o700)).await.map_err(fail)?;
    }
    let path = ".ssh/authorized_keys";
    let (old, new_file) = match c.sftp.read(path).await {
        Ok(data) => (String::from_utf8_lossy(&data).into_owned(), false),
        Err(e) if missing(&e) => (String::new(), true),
        Err(e) => return Err(fail(e)),
    };
    if !old.contains(&line) {
        let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
        let mut file = c
            .sftp
            .open_with_flags(path, OpenFlags::CREATE | OpenFlags::APPEND | OpenFlags::WRITE)
            .await
            .map_err(fail)?;
        let entry = format!("{gap}{line} visual-connect\n");
        // Ohne diesen Sprung würden Server, die «Anhängen» ignorieren, am Anfang schreiben.
        tokio::io::AsyncSeekExt::seek(&mut file, std::io::SeekFrom::End(0)).await.map_err(|e| e.to_string())?;
        file.write_all(entry.as_bytes()).await.map_err(|e| e.to_string())?;
        file.shutdown().await.map_err(|e| e.to_string())?;
        if new_file {
            c.sftp.set_metadata(path, rights(0o600)).await.map_err(fail)?;
        }
    }

    let Ok(mut test) = open(dir, home, &c.login, None).await? else {
        return Err(tr!("Der Schlüssel konnte nicht geprüft werden.", "The key could not be checked."));
    };
    if try_key(&mut test, &c.login.user, key).await? {
        Ok(())
    } else {
        Err(tr!("Der Computer nimmt den neuen Schlüssel nicht an. Du kannst dich weiterhin mit dem Passwort anmelden.", "The computer does not accept the new key. You can still log in with the password."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> PublicKey {
        PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[n; 32])).public_key().clone()
    }

    #[test]
    fn remembers_and_notices_changes() {
        let d = tempfile::tempdir().unwrap();
        let files = [d.path().join("a"), d.path().join("b")];
        assert_eq!(lookup("pc", 22, &key(1), &files), Known::No);
        remember("pc", 22, &key(1), &files[1]).unwrap();
        assert_eq!(lookup("pc", 22, &key(1), &files), Known::Yes);
        assert_eq!(lookup("pc", 22, &key(2), &files), Known::Changed);
        assert_eq!(lookup("pc", 2222, &key(1), &files), Known::No);
        // Nach einer Bestätigung gilt die eigene Liste der App, ohne doppelte Einträge.
        remember("pc", 22, &key(2), &files[0]).unwrap();
        remember("pc", 22, &key(3), &files[0]).unwrap();
        assert_eq!(lookup("pc", 22, &key(3), &files), Known::Yes);
        assert_eq!(lookup("pc", 22, &key(2), &files), Known::Changed);
    }

    #[test]
    fn own_key_is_created_once() {
        let d = tempfile::tempdir().unwrap();
        let a = own_key(d.path()).unwrap();
        let b = own_key(d.path()).unwrap();
        assert_eq!(a.public_key().key_data(), b.public_key().key_data());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.path().join(KEY_NAME)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
