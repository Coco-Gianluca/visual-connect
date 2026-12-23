//! Hilfsprogramme des Systems starten, mit und ohne Administratorrechte.
use std::process::{Command, Stdio};

fn command(program: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    // Im AppImage zeigt diese Variable auf fremde Bibliotheken.
    cmd.env_remove("LD_LIBRARY_PATH");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Kein schwarzes Fenster aufblitzen lassen.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Ausgabe eines Programms. Fehlt es oder schlägt es fehl, kommt zurück, was es bis dahin ausgab.
pub fn output(program: &str, args: &[&str]) -> String {
    command(program, args)
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Exit-Code eines Programms, oder nichts, wenn es nicht startet.
pub fn code(program: &str, args: &[&str]) -> Option<i32> {
    command(program, args).stdout(Stdio::null()).stderr(Stdio::null()).status().ok()?.code()
}

const CANCELLED: &str = "Du hast die Abfrage abgebrochen. Es wurde nichts geändert.";

/// Führt ein festes Skript als root aus. Das Passwort fragt das System selbst ab.
#[cfg(target_os = "linux")]
pub fn as_root(script: &str) -> Result<(), String> {
    match code("pkexec", &["/bin/sh", "-c", script]) {
        Some(0) => Ok(()),
        Some(126) => Err(CANCELLED.into()),
        Some(127) | None => Err("Dieses System kann nicht nach Administratorrechten fragen (pkexec fehlt oder ist nicht eingerichtet).".into()),
        Some(n) => Err(format!("Das System hat die Änderung nicht ausgeführt (Code {n}).")),
    }
}

/// Startet diese App nochmals mit Administratorrechten für genau eine Aufgabe, siehe `own::admin`.
#[cfg(windows)]
pub fn as_admin(task: &[&str]) -> Result<(), String> {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args: Vec<String> = std::iter::once("--admin").chain(task.iter().copied()).map(quote).collect();
    let script = format!(
        "try {{ $p = Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait -PassThru -ErrorAction Stop; exit $p.ExitCode }} catch {{ exit 126 }}",
        quote(&exe.to_string_lossy()),
        args.join(",")
    );
    match powershell(&script) {
        Some(0) => Ok(()),
        Some(126) => Err(CANCELLED.into()),
        n => Err(format!("Windows hat die Änderung nicht ausgeführt (Code {}).", n.unwrap_or(-1))),
    }
}

#[cfg(windows)]
pub fn powershell(script: &str) -> Option<i32> {
    code("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script])
}
