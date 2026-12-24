import { useEffect, useRef, useState, type FormEvent } from "react";
import { connect, ownInfo, setupKey, type Device, type Outcome } from "./api";
import { isWindows } from "./DeviceCard";
import { t } from "./i18n";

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
    attempt(withUser(), password || null, null);
    setPassword("");
  }
  /** Ein geänderter Benutzername gilt ab jetzt auch auf der Karte. */
  function withUser() {
    const d = { ...device, user: user.trim() };
    if (d.user !== device.user) { setDevice(d); onUser(d); }
    return d;
  }

  const guide = step.kind === "needPassword" && isWindows(device) && !!device.user && !byPassword;
  return (
    <dialog ref={ref} className="setup" onClose={onClose} aria-labelledby="setup-title">
      <h2 id="setup-title">
        {step.kind === "done" ? t(`Verbunden mit ${device.name}`, `Connected to ${device.name}`)
          : guide ? t(`Erlaube es auf ${device.name}`, `Allow it on ${device.name}`)
          : step.kind === "confirmHost" ? step.changed ? t(`${device.name} weist sich anders aus als beim letzten Mal`, `${device.name} identifies itself differently than last time`) : t(`Zum ersten Mal mit ${device.name} verbinden?`, `Connect to ${device.name} for the first time?`)
          : t(`Zugriff auf ${device.name} einrichten`, `Set up access to ${device.name}`)}
      </h2>

      {step.kind === "connecting" && <p className="lead" role="status">{t("Verbindung wird aufgebaut …", "Connecting …")}</p>}

      {step.kind === "error" && <>
        <p className="warn" role="alert">{step.text}</p>
        <div className="row"><button className="primary" onClick={() => attempt(device, null, null)}>{t("Nochmals versuchen", "Try again")}</button><button onClick={onClose}>{t("Schliessen", "Close")}</button></div>
      </>}

      {step.kind === "confirmHost" && <>
        <p>{step.changed
          ? t("Das ist normal, wenn du den Computer neu installiert hast oder wenn der Router die Adresse an ein anderes Gerät vergeben hat. Wenn du keinen Grund dafür kennst, verbinde dich nicht.", "This is normal if you reinstalled the computer or the router gave its address to another device. If you know no reason for it, do not connect.")
          : t("Die App merkt sich diesen Computer und warnt dich, falls sich später ein anderer dafür ausgibt.", "The app remembers this computer and warns you if another one pretends to be it later.")}</p>
        <details><summary>{t("Kennung anzeigen", "Show identity")}</summary><code>{step.fingerprint}</code></details>
        <div className="row">
          <button className={step.changed ? "danger first" : "primary"} onClick={() => attempt(device, null, step.fingerprint)}>
            {step.changed ? t("Ich kenne den Grund, trotzdem verbinden", "I know why, connect anyway") : t("Ja, das ist mein Computer", "Yes, this is my computer")}
          </button>
          <button onClick={onClose}>{t("Abbrechen", "Cancel")}</button>
        </div>
      </>}

      {guide && <form onSubmit={(e) => { e.preventDefault(); setChecked(true); attempt(withUser(), null, null); }}>
        <p>{t("Hat dein Windows-Konto kein Passwort, bestätigst du den Zugriff direkt am anderen Computer. Ein Microsoft-Konto brauchst du nicht.", "If your Windows account has no password, you confirm access directly on the other computer. You do not need a Microsoft account.")}</p>
        {checked && <p className="warn" role="alert">{t("Noch kein Zugriff. Meistens stimmt der Benutzername nicht, oder die Abfrage von Windows wurde noch nicht bestätigt.", "No access yet. Usually the user name is wrong, or the Windows request has not been confirmed.")}</p>}
        <label>{t(`Dein Benutzername auf ${device.name}`, `Your user name on ${device.name}`)}
          <input required value={user} autoCapitalize="none" spellCheck={false} onChange={(e) => setUser(e.target.value)} />
          <small>{t(`Gemeint ist das Windows-Konto auf ${device.name}, nicht das auf diesem Computer. Du findest es dort in der PowerShell mit whoami, es ist der Teil nach dem Schrägstrich.`, `This is the Windows account on ${device.name}, not the one on this computer. Type whoami in PowerShell there, it is the part after the slash.`)}</small>
        </label>
        <ol>
          <li>{t(`Öffne Visual Connect ab Version 0.6 auf ${device.name}.`, `Open Visual Connect 0.6 or newer on ${device.name}.`)}</li>
          <li>{t(`Setze bei ${ownName || "diesem Computer"} das Häkchen «Darf auf diesen Computer zugreifen».`, `Tick “May access this computer” for ${ownName || "this computer"}.`)}</li>
          <li>{t("Bestätige die Abfrage von Windows.", "Confirm the Windows request.")}</li>
        </ol>
        <div className="row">
          <button className="primary">{t("Erledigt, jetzt prüfen", "Done, check now")}</button>
          <button type="button" onClick={onClose}>{t("Später", "Later")}</button>
          <button type="button" className="link" onClick={() => setByPassword(true)}>{t("Mein Konto hat ein Passwort", "My account has a password")}</button>
        </div>
      </form>}

      {step.kind === "needPassword" && !guide && (
        <form onSubmit={submit}>
          <p>{t(`Gefragt ist das Konto auf ${device.name}, nicht das auf diesem Computer.`, `This is about the account on ${device.name}, not the one on this computer.`)}</p>
          {step.wrong && <p className="warn" role="alert">{t("Benutzername oder Passwort stimmt nicht.", "User name or password is wrong.")}</p>}
          {!step.allowed && <p className="warn">{t(`${device.name} erlaubt keine Anmeldung mit Passwort, und keiner deiner Schlüssel hat gepasst. Prüfe den Benutzernamen.`, `${device.name} does not allow passwords, and none of your keys fitted. Check the user name.`)}</p>}
          {step.lockedKey && <p className="muted">{t("Auf diesem Computer liegt ein Schlüssel, der selbst mit einem Passwort geschützt ist. Die App kann ihn nur benutzen, wenn er im SSH-Agent geladen ist.", "This computer has a key that is itself protected by a password. The app can only use it when it is loaded in the SSH agent.")}</p>}
          <label>{t(`Dein Benutzername auf ${device.name}`, `Your user name on ${device.name}`)}
            <input required value={user} autoCapitalize="none" spellCheck={false} onChange={(e) => setUser(e.target.value)} />
          </label>
          {step.allowed && !(isWindows(device) && !byPassword) && <>
            <label>{t(`Das Passwort von ${user.trim() || "diesem Konto"} auf ${device.name}`, `The password of ${user.trim() || "this account"} on ${device.name}`)}
              <input type="password" autoComplete="off" autoFocus={!!user} value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
            <p className="muted">{t("Die App richtet damit einen Schlüssel ein und fragt danach nicht mehr. Dein Passwort speichert sie nicht.", "The app uses it to set up a key and does not ask again. It does not store your password.")}</p>
            <details>
              <summary>{t("Ich weiss das nicht", "I don’t know this")}</summary>
              <p>{isWindows(device)
                ? t(`Öffne auf ${device.name} die PowerShell und tippe whoami. Dein Benutzername ist der Teil nach dem Schrägstrich. Das Passwort ist dasselbe, das ${device.name} beim Anmelden verlangt, nicht die PIN.`, `Open PowerShell on ${device.name} and type whoami. Your user name is the part after the slash. The password is the one ${device.name} asks for when you sign in, not the PIN.`)
                : t(`Öffne auf ${device.name} das Terminal und tippe whoami. Die Antwort ist dein Benutzername. Das Passwort ist dasselbe, das ${device.name} beim Anmelden oder beim Installieren von Programmen verlangt.`, `Open the terminal on ${device.name} and type whoami. The answer is your user name. The password is the one ${device.name} asks for when you sign in or install programs.`)}</p>
            </details>
          </>}
          <div className="row"><button className="primary">{t("Einrichten", "Set up")}</button><button type="button" onClick={onClose}>{t("Abbrechen", "Cancel")}</button></div>
        </form>
      )}

      {step.kind === "done" && <>
        {step.warning
          ? <p className="warn">{step.warning} {t("Bis du die App schliesst, funktioniert der Zugriff.", "Access works until you close the app.")}</p>
          : <p className="lead">{t("Fertig. Dateien kannst du ab jetzt ohne Passwort übertragen.", "Done. From now on you can transfer files without a password.")}</p>}
        <div className="row"><button className="primary" autoFocus onClick={onClose}>{t("Schliessen", "Close")}</button></div>
      </>}
    </dialog>
  );
}
