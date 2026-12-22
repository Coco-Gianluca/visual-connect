//! Tests gegen einen echten SSH-Server. Sie laufen nur auf Wunsch:
//! VC_USER=… VC_PASS=… VC_PORT=… cargo test live -- --ignored --test-threads=1
use crate::files::{self, Direction, Order, Report};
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
    let order = |direction, local: &Path, overwrite| Order {
        direction,
        local_dir: local.to_str().unwrap().into(),
        remote_dir: home.clone(),
        names: vec!["Fotos".into()],
        overwrite,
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

    // Abbrechen: Die alte Datei bleibt ganz, und es bleibt kein Rest liegen.
    let r = files::transfer(&c.sftp, &order(Direction::Fetch, back.path(), true), &go, |p| {
        if p.done_bytes > 1_000_000 { go.store(true, Ordering::Relaxed) }
    }).await.unwrap();
    assert!(matches!(r, Report::Cancelled { .. }), "{r:?}");
    assert_eq!(std::fs::read(back.path().join("Fotos/Sommer Ü/gross.bin")).unwrap(), big);
    let rest = |l: files::Listing| l.entries.iter().any(|e| e.name.ends_with(".teil"));
    assert!(!rest(files::list_local(Some(back.path().join("Fotos/Sommer Ü").to_str().unwrap().into()), dir).unwrap()));
    go.store(false, Ordering::Relaxed);
    files::transfer(&c.sftp, &order(Direction::Send, from.path(), true), &go, |p| {
        if p.done_bytes > 1_000_000 { go.store(true, Ordering::Relaxed) }
    }).await.unwrap();
    assert!(!rest(files::list_remote(&c.sftp, Some(format!("{home}/Fotos/Sommer Ü"))).await.unwrap()));

    // Ein anderer Computer unter der gleichen Adresse.
    let l = login();
    let other = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    std::fs::write(dir.join("known_hosts"), format!("[{}]:{} ssh-ed25519 {other}\n", l.host, l.port)).unwrap();
    assert!(matches!(stopped(attempt(dir, None, None).await), Outcome::ConfirmHost { changed: true, .. }));
}
