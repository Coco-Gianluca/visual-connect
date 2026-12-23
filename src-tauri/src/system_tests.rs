//! Diese Tests verändern das System: Sie schalten den SSH-Server um und legen unter Windows ein Konto an.
//! Sie sind für die Wegwerf-Rechner von GitHub gedacht: cargo test system -- --ignored --test-threads=1
use crate::own::{self, Ssh};
use std::time::Duration;

fn wait_for(state: Ssh) {
    for _ in 0..40 {
        if own::info().ssh == state {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("SSH ist nicht {state:?}, sondern {:?}", own::info().ssh);
}

/// Als root gestartet, fragt pkexec nicht nach einem Passwort.
#[cfg(target_os = "linux")]
#[test]
#[ignore]
fn system_switches_ssh() {
    if own::info().ssh == Ssh::Missing {
        own::install().unwrap();
    }
    for _ in 0..2 {
        own::switch(true).unwrap();
        wait_for(Ssh::On);
        own::switch(false).unwrap();
        wait_for(Ssh::Off);
    }
    // Autostart bei laufendem und bei ausgeschaltetem SSH ändern. Danach muss Ausschalten noch wirken.
    for running in [true, false] {
        for auto in [false, true] {
            own::switch(running).unwrap();
            own::autostart(auto).unwrap();
            assert_eq!(own::info().autostart, Some(auto));
            wait_for(if running { Ssh::On } else { Ssh::Off });
            own::switch(false).unwrap();
            wait_for(Ssh::Off);
        }
    }
}

#[cfg(windows)]
#[tokio::test]
#[ignore]
async fn system_account_without_password() {
    use crate::session::{self, Attempt, Login, Outcome};
    let task = |words: &[&str]| own::admin(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());

    if own::info().ssh == Ssh::Missing {
        assert_eq!(task(&["install"]), 0, "Installation");
    }
    assert_eq!(task(&["ssh-on"]), 0, "Einschalten");
    wait_for(Ssh::On);
    assert_eq!(task(&["autostart-on"]), 0);
    assert_eq!(own::info().autostart, Some(true));
    assert_eq!(task(&["autostart-off"]), 0);
    assert_eq!(own::info().autostart, Some(false));

    // Lokales Administrator-Konto ohne Passwort, wie auf vielen privaten PCs.
    let script = "$ErrorActionPreference='Stop'; New-LocalUser -Name ohnepw -NoPassword | Out-Null; Add-LocalGroupMember -SID S-1-5-32-544 -Member ohnepw";
    assert_eq!(crate::system::powershell(script), Some(0), "Konto anlegen");

    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let login = || Login { id: "t".into(), host: "127.0.0.1".into(), port: 22, user: "ohnepw".into() };
    let connect = |pass: Option<&str>, trust| session::connect(dir, dir, login(), pass.map(String::from), trust);
    let line = session::own_key_line(dir).unwrap();
    let (kind, blob) = line.split_once(' ').unwrap();

    let Attempt::Stopped(Outcome::ConfirmHost { fingerprint, .. }) = connect(None, None).await.unwrap() else { panic!() };
    let Attempt::Stopped(Outcome::NeedPassword { .. }) = connect(None, Some(fingerprint)).await.unwrap() else { panic!() };
    let Attempt::Stopped(_) = connect(Some(""), None).await.unwrap() else { panic!("Leeres Passwort wurde angenommen") };

    assert_eq!(task(&["allow", kind, blob]), 0, "Erlauben");
    match connect(None, None).await.unwrap() {
        Attempt::Connected(c) => {
            let home = crate::files::list_remote(&c.sftp, None).await.unwrap();
            println!("Startordner {}", home.path);
            assert!(home.path.to_lowercase().contains("ohnepw"), "{}", home.path);
            let typed = crate::files::list_remote(&c.sftp, Some(r"C:\Windows".into())).await.unwrap();
            assert!(typed.path.eq_ignore_ascii_case("/C:/Windows"), "{}", typed.path);
        }
        Attempt::Stopped(o) => panic!("Schlüssel nicht angenommen: {o:?}"),
    }
    assert_eq!(task(&["deny", kind, blob]), 0, "Entziehen");
    assert!(matches!(connect(None, None).await.unwrap(), Attempt::Stopped(Outcome::NeedPassword { .. })));

    assert_eq!(task(&["ssh-off"]), 0, "Ausschalten");
    wait_for(Ssh::Off);
    // Alles andere lehnt der Start mit Administratorrechten ab.
    assert_eq!(task(&["allow", "ssh-ed25519", "'; calc"]), 5);
    assert_eq!(task(&["etwas"]), 2);
}
