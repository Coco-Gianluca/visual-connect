//! Tests gegen einen echten SSH-Server. Sie laufen nur auf Wunsch:
//! VC_USER=… VC_PASS=… VC_PORT=… cargo test live -- --ignored --test-threads=1
use crate::files::{self, Direction, Order, Report, Source};
use crate::access;
use crate::session::{self, Attempt, Connection, Login, Outcome};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

fn login() -> Login {
    Login {
        id: "t".into(),
        host: "127.0.0.1".into(),
        port: std::env::var("VC_PORT").unwrap().parse().unwrap(),
        user: std::env::var("VC_USER").unwrap(),
    }
}

async fn attempt(dir: &Path, pass: Option<&str>, trust: Option<String>) -> Attempt {
    session::connect(dir, dir, login(), pass.map(String::from), trust).await.unwrap()
}

fn stopped(a: Attempt) -> Outcome {
    match a {
        Attempt::Stopped(o) => o,
        Attempt::Connected(_) => panic!("unerwartet verbunden"),
    }
}

fn connected(a: Attempt) -> Box<Connection> {
    match a {
        Attempt::Connected(c) => c,
        Attempt::Stopped(o) => panic!("nicht verbunden: {o:?}"),
    }
}

#[tokio::test]
#[ignore]
async fn live_login_key_and_files() {
    let pass = std::env::var("VC_PASS").unwrap();
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();

    // Unbekannter Computer, dann falsche Bestätigung, dann richtige.
    let Outcome::ConfirmHost { fingerprint, changed: false } = stopped(attempt(dir, None, None).await) else { panic!() };
    assert!(matches!(stopped(attempt(dir, None, Some("SHA256:falsch".into())).await), Outcome::ConfirmHost { .. }));
    assert_eq!(
        stopped(attempt(dir, None, Some(fingerprint)).await),
        Outcome::NeedPassword { wrong: false, allowed: true, locked_key: false }
    );
    assert!(matches!(stopped(attempt(dir, Some("falsch"), None).await), Outcome::NeedPassword { wrong: true, .. }));
    let c = connected(attempt(dir, Some(&pass), None).await);

    // Schlüssel einrichten, zweimal, ohne doppelten Eintrag und ohne alte Einträge zu verlieren.
    c.sftp.create_dir(".ssh").await.unwrap();
    c.sftp.write(".ssh/authorized_keys", b"").await.ok();
    let mut f = c.sftp.create(".ssh/authorized_keys").await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut f, b"# alter Eintrag ohne Zeilenende").await.unwrap();
    f.close().await.unwrap();
    session::setup_key(dir, dir, &c).await.unwrap();
    session::setup_key(dir, dir, &c).await.unwrap();
    let keys = String::from_utf8(c.sftp.read(".ssh/authorized_keys").await.unwrap()).unwrap();
    assert!(keys.starts_with("# alter Eintrag ohne Zeilenende\nssh-ed25519 "), "{keys}");
    assert_eq!(keys.lines().count(), 2);
    let c = connected(attempt(dir, None, None).await);

    // Ordner hinschicken und wieder holen.
    let (from, back) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let big: Vec<u8> = (0..5_000_000u32).map(|i| (i * 31 % 251) as u8).collect();
    std::fs::create_dir_all(from.path().join("Fotos/Sommer Ü/leer")).unwrap();
    std::fs::write(from.path().join("Fotos/Sommer Ü/gross.bin"), &big).unwrap();
    std::fs::write(from.path().join("Fotos/null.txt"), b"").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", from.path().join("Fotos/verknuepfung")).unwrap();
    let home = files::list_remote(&c.sftp, None).await.unwrap().path;
    let order = |direction, local: &Path, overwrite| {
        let local = local.to_str().unwrap().to_string();
        let (dir, target) = if direction == Direction::Send { (local, home.clone()) } else { (home.clone(), local) };
        Order { direction, sources: vec![Source { dir, name: "Fotos".into() }], target, overwrite, resume: false }
    };
    let go = AtomicBool::new(false);
    let mut last = 0;
    let r = files::transfer(&c.sftp, &order(Direction::Send, from.path(), false), &go, |p| {
        assert!(p.done_bytes <= p.total_bytes && p.total_bytes == 5_000_000);
        last = p.done_bytes;
    }).await.unwrap();
    assert_eq!(r, Report::Done { files: 2, skipped: 1 });
    assert!(last > 0);
    assert_eq!(
        files::transfer(&c.sftp, &order(Direction::Send, from.path(), false), &go, |_| {}).await.unwrap(),
        Report::Exists { names: vec!["Fotos".into()] }
    );
    std::fs::write(from.path().join("Fotos/null.txt"), b"neu").unwrap();
    files::transfer(&c.sftp, &order(Direction::Send, from.path(), true), &go, |_| {}).await.unwrap();
    files::transfer(&c.sftp, &order(Direction::Fetch, back.path(), false), &go, |_| {}).await.unwrap();
    assert_eq!(std::fs::read(back.path().join("Fotos/Sommer Ü/gross.bin")).unwrap(), big);
    assert_eq!(std::fs::read(back.path().join("Fotos/null.txt")).unwrap(), b"neu");
    assert!(back.path().join("Fotos/Sommer Ü/leer").is_dir());

    // Pfad einer Datei öffnen, falsche Pfade, Suche in Unterordnern.
    let l = files::list_remote(&c.sftp, Some("~/Fotos/null.txt".into())).await.unwrap();
    assert_eq!((l.path, l.select.as_deref()), (format!("{home}/Fotos"), Some("null.txt")));
    assert!(l.entries.iter().all(|e| e.modified.is_some()));
    assert!(files::list_remote(&c.sftp, Some("/gibt/es/nicht".into())).await.unwrap_err().contains("gibt es hier nicht"));
    let c: std::sync::Arc<Connection> = c.into();
    let mut hits = vec![];
    let q = files::Query::new("GROSS", false);
    let found = files::search_remote(c.clone(), &home, &q, &|| true, |h| hits.extend(h)).await;
    assert_eq!(found, files::Found::default());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].dir, format!("{home}/Fotos/Sommer Ü"));

    // Dem anderen Computer den Zugriff erlauben und wieder entziehen.
    let (own, app_id) = (tempfile::tempdir().unwrap(), "test.app");
    assert!(access::allow(own.path(), own.path(), app_id, &c).await.unwrap_err().contains("0.6"));
    let other = tempfile::tempdir().unwrap();
    let line = session::own_key_line(other.path()).unwrap();
    for d in [".config", ".config/test.app"] {
        let _ = c.sftp.create_dir(d).await;
    }
    let mut f = c.sftp.create(format!(".config/{app_id}/{}.pub", session::KEY_NAME)).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut f, line.as_bytes()).await.unwrap();
    f.close().await.unwrap();
    access::allow(own.path(), own.path(), app_id, &c).await.unwrap();
    assert!(access::is_allowed(own.path(), own.path(), app_id, "t", None).await);
    let entry = std::fs::read_to_string(own.path().join(".ssh/authorized_keys")).unwrap();
    access::deny(own.path(), own.path(), "t").unwrap();
    assert!(!access::is_allowed(own.path(), own.path(), app_id, "t", Some(&c)).await);

    // Mit genau diesem Eintrag gehen Dateien, aber keine Befehle.
    #[cfg(unix)]
    {
        let mut f = c.sftp.create(".ssh/authorized_keys").await.unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut f, format!("{keys}{entry}").as_bytes()).await.unwrap();
        f.close().await.unwrap();
        std::fs::copy(dir.join("known_hosts"), other.path().join("known_hosts")).unwrap();
        let limited = connected(attempt(other.path(), None, None).await);
        assert_eq!(files::list_remote(&limited.sftp, None).await.unwrap().path, home);
        let mut ch = limited.handle.channel_open_session().await.unwrap();
        ch.exec(true, "echo offen").await.unwrap();
        ch.eof().await.unwrap();
        while let Some(m) = ch.wait().await {
            if let russh::ChannelMsg::Data { data } = m {
                assert!(!String::from_utf8_lossy(&data).contains("offen"));
            }
        }
    }

    // Abbrechen und fortsetzen: Die alte Datei bleibt ganz, und es geht nicht von vorne los.
    for d in [Direction::Fetch, Direction::Send] {
        let changed: Vec<u8> = big.iter().map(|b| b ^ d as u8 ^ 0x55).collect();
        let source = if d == Direction::Send { from.path() } else { back.path() };
        std::fs::write(source.join("Fotos/Sommer Ü/gross.bin"), &changed).unwrap();
        let local = if d == Direction::Send { from.path() } else { back.path() };
        go.store(false, Ordering::Relaxed);
        let r = files::transfer(&c.sftp, &order(d, local, true), &go, |p| {
            if p.done_bytes > 3_000_000 { go.store(true, Ordering::Relaxed) }
        }).await.unwrap();
        let Report::Stopped { error: None, rest: Some(rest), .. } = r else { panic!("{r:?}") };
        go.store(false, Ordering::Relaxed);
        let mut first = None;
        let again = Order { resume: true, ..order(d, local, true) };
        let r = files::transfer(&c.sftp, &again, &go, |p| {
            if p.done_bytes > 3 { first.get_or_insert(p.done_bytes); }
        }).await.unwrap();
        assert!(matches!(r, Report::Done { .. }), "{r:?}");
        assert!(first.unwrap() > 1_500_000, "{first:?}");
        // Nochmals fortsetzen überträgt nichts mehr, und der Rest ist weg.
        files::transfer(&c.sftp, &again, &go, |_| {}).await.unwrap();
        let side = (d == Direction::Send).then_some(&c.sftp);
        files::discard(side, &rest).await.unwrap();
        assert!(files::discard(side, "/etc/passwd").await.is_err());
    }
    let there = c.sftp.read(format!("{home}/Fotos/Sommer Ü/gross.bin")).await.unwrap();
    assert_eq!(there, std::fs::read(from.path().join("Fotos/Sommer Ü/gross.bin")).unwrap());
    let l = files::list_remote(&c.sftp, Some(format!("{home}/Fotos/Sommer Ü"))).await.unwrap();
    assert!(!l.entries.iter().any(|e| e.name.ends_with(".teil")));

    // Ordner verwalten. Eine Verknüpfung wird entfernt, ihr Ziel bleibt.
    let ftp = Some(&c.sftp);
    files::make_folder(ftp, &home, "Neu").await.unwrap();
    assert!(files::make_folder(ftp, &home, "Neu").await.is_err());
    assert!(files::rename(ftp, &home, "Neu", "Fotos").await.is_err());
    files::rename(ftp, &home, "Neu", "Alt").await.unwrap();
    // OpenSSH erwartet hier zuerst das Ziel.
    c.sftp.symlink(format!("{home}/Fotos"), format!("{home}/Alt/link")).await.unwrap();
    c.sftp.create_dir(format!("{home}/Alt/tief")).await.unwrap();
    files::delete_remote(&c.sftp, &[Source { dir: home.clone(), name: "Alt".into() }]).await.unwrap();
    assert!(!c.sftp.try_exists(format!("{home}/Alt")).await.unwrap());
    assert!(c.sftp.try_exists(format!("{home}/Fotos/null.txt")).await.unwrap());

    // Text schicken.
    crate::inbox::send(&c, app_id, "Test", "https://example.com ü").await.unwrap();
    let box_ = format!("{home}/.config/{app_id}/inbox");
    let name = files::list_remote(&c.sftp, Some(box_.clone())).await.unwrap().entries[0].name.clone();
    assert!(name.ends_with(".json"));
    assert!(String::from_utf8(c.sftp.read(format!("{box_}/{name}")).await.unwrap()).unwrap().contains("example.com ü"));

    // Neue Adresse: nur der Computer mit der gleichen Kennung zählt.
    let old = std::fs::read_to_string(dir.join("known_hosts")).unwrap().replace("127.0.0.1", "10.9.9.9");
    std::fs::write(dir.join("known_hosts"), &old).unwrap();
    let port = login().port;
    assert_eq!(session::find_moved(dir, dir, "10.9.9.8", port, &["127.0.0.1".into()]).await, None);
    assert_eq!(session::find_moved(dir, dir, "10.9.9.9", port, &["127.0.0.1".into()]).await.as_deref(), Some("127.0.0.1"));
    connected(attempt(dir, None, None).await);

    // Ein anderer Computer unter der gleichen Adresse.
    let l = login();
    let other = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    std::fs::write(dir.join("known_hosts"), format!("[{}]:{} ssh-ed25519 {other}\n", l.host, l.port)).unwrap();
    assert!(matches!(stopped(attempt(dir, None, None).await), Outcome::ConfirmHost { changed: true, .. }));
}
