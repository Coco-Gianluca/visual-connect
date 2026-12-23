import { useEffect, useRef, useState, type FormEvent } from "react";
import { connect, ownInfo, setupKey, type Device, type Outcome } from "./api";
import { isWindows } from "./DeviceCard";

type Step = { kind: "connecting" } | { kind: "error"; text: string } | { kind: "done"; warning: string } | Outcome;
interface Props { device: Device; onUser: (d: Device) => void; onReady: (id: string) => void; onClose: () => void }

/** Richtet einmal den Zugriff auf ein Gerät ein. Danach fragt die App nicht mehr nach dem Passwort. */
export default function SetupDialog({ device: initial, onUser, onReady, onClose }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const run = useRef(0);
  const [device, setDevice] = useState(initial);
  const [step, setStep] = useState<Step>({ kind: "connecting" });
  const [user, setUser] = useState(initial.user);
  const [password, setPassword] = useState("");
  const [byPassword, setByPassword] = useState(false);
  const [checked, setChecked] = useState(false);
  const [ownName, setOwnName] = useState("");

  async function attempt(d: Device, pass: string | null, trust: string | null) {
    const mine = ++run.current;
    setStep({ kind: "connecting" });
    try {
      const outcome = await connect(d, pass, trust);
      if (mine !== run.current) return;
      if (outcome.kind !== "ready") return setStep(outcome);
      let warning = "";
      if (pass) {
        try { await setupKey(d.id); } catch (e) { warning = String(e); }
        if (mine !== run.current) return;
      }
      onReady(d.id);
      setStep({ kind: "done", warning });
    } catch (e) {
      if (mine === run.current) setStep({ kind: "error", text: String(e) });
    }
  }

  useEffect(() => {
    if (!ref.current?.open) ref.current?.showModal();
    ownInfo().then((o) => setOwnName(o.name), () => {});
    if (initial.user) attempt(initial, null, null);
    else setStep({ kind: "needPassword", wrong: false, allowed: true, lockedKey: false });
    return () => { run.current++; };
  }, []);

  function submit(e: FormEvent) {
    e.preventDefault();
    const d = { ...device, user: user.trim() };
    if (d.user !== device.user) { setDevice(d); onUser(d); }
    attempt(d, password || null, null);
    setPassword("");
  }

  const guide = step.kind === "needPassword" && isWindows(device) && !!device.user && !byPassword;
  return (
    <dialog ref={ref} className="setup" onClose={onClose} aria-labelledby="setup-title">
      <h2 id="setup-title">
        {step.kind === "done" ? `Verbunden mit ${device.name}`
          : guide ? `Erlaube es auf ${device.name}`
          : step.kind === "confirmHost" ? step.changed ? `${device.name} weist sich anders aus als beim letzten Mal` : `Zum ersten Mal mit ${device.name} verbinden?`
          : `Zugriff auf ${device.name} einrichten`}
      </h2>

      {step.kind === "connecting" && <p className="lead" role="status">Verbindung wird aufgebaut …</p>}

      {step.kind === "error" && <>
        <p className="warn" role="alert">{step.text}</p>
        <div className="row"><button className="primary" onClick={() => attempt(device, null, null)}>Nochmals versuchen</button><button onClick={onClose}>Schliessen</button></div>
      </>}

      {step.kind === "confirmHost" && <>
        <p>{step.changed
          ? "Das ist normal, wenn du den Computer neu installiert hast oder wenn der Router die Adresse an ein anderes Gerät vergeben hat. Wenn du keinen Grund dafür kennst, verbinde dich nicht."
          : "Die App merkt sich diesen Computer und warnt dich, falls sich später ein anderer dafür ausgibt."}</p>
        <details><summary>Kennung anzeigen</summary><code>{step.fingerprint}</code></details>
        <div className="row">
          <button className={step.changed ? "danger first" : "primary"} onClick={() => attempt(device, null, step.fingerprint)}>
            {step.changed ? "Ich kenne den Grund, trotzdem verbinden" : "Ja, das ist mein Computer"}
          </button>
          <button onClick={onClose}>Abbrechen</button>
        </div>
      </>}

      {guide && <>
        <p>Hat dein Windows-Konto kein Passwort, bestätigst du den Zugriff direkt am anderen Computer. Ein Microsoft-Konto brauchst du nicht.</p>
        {checked && <p className="warn" role="alert">Noch kein Zugriff. Stimmt der Benutzername «{device.user}», und hast du die Abfrage von Windows bestätigt?</p>}
        <ol>
          <li>Öffne Visual Connect ab Version 0.6 auf {device.name}.</li>
          <li>Setze bei {ownName || "diesem Computer"} das Häkchen «Darf auf diesen Computer zugreifen».</li>
          <li>Bestätige die Abfrage von Windows.</li>
        </ol>
        <div className="row">
          <button className="primary" onClick={() => { setChecked(true); attempt(device, null, null); }}>Erledigt, jetzt prüfen</button>
          <button onClick={onClose}>Später</button>
          <button className="link" onClick={() => setByPassword(true)}>Mein Konto hat ein Passwort</button>
        </div>
      </>}

      {step.kind === "needPassword" && !guide && (
        <form onSubmit={submit}>
          <p>Gefragt ist das Konto auf <b>{device.name}</b>, nicht das auf diesem Computer.</p>
          {step.wrong && <p className="warn" role="alert">Benutzername oder Passwort stimmt nicht.</p>}
          {!step.allowed && <p className="warn">{device.name} erlaubt keine Anmeldung mit Passwort, und keiner deiner Schlüssel hat gepasst. Prüfe den Benutzernamen.</p>}
          {step.lockedKey && <p className="muted">Auf diesem Computer liegt ein Schlüssel, der selbst mit einem Passwort geschützt ist. Die App kann ihn nur benutzen, wenn er im SSH-Agent geladen ist.</p>}
          <label>Dein Benutzername auf {device.name}
            <input required value={user} autoCapitalize="none" spellCheck={false} onChange={(e) => setUser(e.target.value)} />
          </label>
          {step.allowed && !(isWindows(device) && !byPassword) && <>
            <label>Das Passwort von {user.trim() || "diesem Konto"} auf {device.name}
              <input type="password" autoComplete="off" autoFocus={!!user} value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
            <p className="muted">Die App richtet damit einen Schlüssel ein und fragt danach nicht mehr. Dein Passwort speichert sie nicht.</p>
            <details>
              <summary>Ich weiss das nicht</summary>
              <p>Öffne auf {device.name} das Terminal{isWindows(device) ? " (PowerShell)" : ""} und tippe <b>whoami</b>. Die Antwort ist dein Benutzername{isWindows(device) ? ", bei Windows nur der Teil nach dem Schrägstrich" : ""}. Das Passwort ist dasselbe, das {device.name} beim Anmelden verlangt{isWindows(device) ? ", nicht die PIN" : " oder beim Installieren von Programmen"}.</p>
            </details>
          </>}
          <div className="row"><button className="primary">Einrichten</button><button type="button" onClick={onClose}>Abbrechen</button></div>
        </form>
      )}

      {step.kind === "done" && <>
        {step.warning
          ? <p className="warn">{step.warning} Bis du die App schliesst, funktioniert der Zugriff.</p>
          : <p className="lead">Fertig. Dateien kannst du ab jetzt ohne Passwort übertragen.</p>}
        <div className="row"><button className="primary" autoFocus onClick={onClose}>Schliessen</button></div>
      </>}
    </dialog>
  );
}
