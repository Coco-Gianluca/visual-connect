import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  cancelTransfer, connect, listLocal, listRemote, setupKey, transfer,
  type Device, type Listing, type Outcome, type Progress,
} from "./api";

type Side = "local" | "remote";
type State = { kind: "idle" } | { kind: "connecting" } | { kind: "error"; text: string } | Outcome;
interface Props { hidden: boolean; online: Device[]; onUser: (d: Device) => void; onBusy: (busy: boolean) => void }

export function size(bytes: number) {
  const units = ["Bytes", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (bytes >= 1000 && i < units.length - 1) { bytes /= 1000; i++; }
  return `${bytes.toLocaleString("de-CH", { maximumFractionDigits: i > 1 && bytes < 100 ? 1 : 0 })} ${units[i]}`;
}
const count = (n: number) => (n === 1 ? "1 Datei" : `${n} Dateien`);

export default function FilesView({ hidden, online, onUser, onBusy }: Props) {
  const [device, setDevice] = useState<Device | null>(null);
  const [state, setState] = useState<State>({ kind: "idle" });
  const [lists, setLists] = useState<Record<Side, Listing | null>>({ local: null, remote: null });
  const [paneError, setPaneError] = useState<Record<Side, string>>({ local: "", remote: "" });
  const [picked, setPicked] = useState<{ side: Side; names: string[] }>({ side: "local", names: [] });
  const [showHidden, setShowHidden] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [busy, setBusy] = useState(false);
  const [exists, setExists] = useState<string[] | null>(null);
  const [message, setMessage] = useState("");
  const run = useRef(0);
  const steps = useRef({ local: 0, remote: 0 });

  async function browse(side: Side, id: string, path: string | null) {
    const mine = ++steps.current[side];
    try {
      const list = side === "local" ? await listLocal(path) : await listRemote(id, path);
      if (mine !== steps.current[side]) return;
      setLists((l) => ({ ...l, [side]: list }));
      setPaneError((e) => ({ ...e, [side]: "" }));
      setPicked((p) => (p.side === side ? { side, names: [] } : p));
      setExists(null);
    } catch (e) {
      if (mine === steps.current[side]) setPaneError((x) => ({ ...x, [side]: String(e) }));
    }
  }
  useEffect(() => { onBusy(busy); }, [busy, onBusy]);
  useEffect(() => { browse("local", "", null); }, []);

  /** Gibt zurück, ob die Verbindung steht. */
  async function login(d: Device, password: string | null, trust: string | null) {
    const mine = ++run.current;
    setDevice(d);
    setMessage("");
    setExists(null);
    setPicked({ side: "local", names: [] });
    if (!d.user) {
      setState({ kind: "needPassword", wrong: false, allowed: true, lockedKey: false });
      return false;
    }
    setState({ kind: "connecting" });
    setLists((l) => ({ ...l, remote: null }));
    setPaneError((e) => ({ ...e, remote: "" }));
    try {
      const outcome = await connect(d, password, trust);
      if (mine !== run.current) return false;
      setState(outcome);
      if (outcome.kind !== "ready") return false;
      await browse("remote", d.id, null);
      return true;
    } catch (e) {
      if (mine === run.current) setState({ kind: "error", text: String(e) });
      return false;
    }
  }

  async function withPassword(user: string, password: string, keep: boolean) {
    if (!device) return;
    const d = { ...device, user };
    if (user !== device.user) onUser(d);
    // Ohne Passwort zuerst mit den vorhandenen Schlüsseln versuchen.
    if (!(await login(d, password || null, null)) || !keep || !password) return;
    try {
      await setupKey(d.id);
      setMessage(`Eingerichtet. Mit ${d.name} verbindest du dich in Zukunft ohne Passwort.`);
    } catch (e) {
      setMessage(String(e));
    }
  }

  async function start(overwrite: boolean) {
    if (!device || !lists.local || !lists.remote || !picked.names.length) return;
    const direction = picked.side === "local" ? "send" : "fetch";
    const [localDir, remoteDir] = [lists.local.path, lists.remote.path];
    setBusy(true);
    setExists(null);
    setMessage("");
    setProgress(null);
    let changed = true;
    try {
      const r = await transfer(device.id, { direction, localDir, remoteDir, names: picked.names, overwrite }, setProgress);
      if (r.kind === "exists") {
        changed = false;
        setExists(r.names);
      } else if (r.kind === "cancelled") {
        setMessage(`Abgebrochen. Davor wurden ${count(r.files)} fertig übertragen.`);
      } else {
        const where = direction === "send" ? `auf ${device.name}` : "auf diesen Computer";
        setMessage(`${count(r.files)} ${where} übertragen.${r.skipped ? ` ${r.skipped} Verknüpfungen oder Spezialdateien ausgelassen.` : ""}`);
      }
    } catch (e) {
      setMessage(String(e));
    }
    setBusy(false);
    setProgress(null);
    if (changed) {
      setPicked((p) => ({ ...p, names: [] }));
      if (direction === "send") browse("remote", device.id, remoteDir);
      else browse("local", "", localDir);
    }
  }

  function toggle(side: Side, name: string) {
    setExists(null);
    setMessage("");
    setPicked((p) => {
      const names = p.side === side ? p.names : [];
      return { side, names: names.includes(name) ? names.filter((n) => n !== name) : [...names, name] };
    });
  }

  const chips = device && !online.some((d) => d.id === device.id) ? [...online, device] : online;
  const pane = (side: Side) => (
    <Pane title={side === "local" ? "Dieser Computer" : device?.name ?? ""} side={side} list={lists[side]} error={paneError[side]}
      picked={picked.side === side ? picked.names : []} showHidden={showHidden} disabled={busy}
      onOpen={(path) => browse(side, device?.id ?? "", path)} onPick={(name) => toggle(side, name)} />
  );

  return (
    <div className="files" hidden={hidden}>
      <main>
        <div>
          <h1>Dateien übertragen</h1>
          <p>Wähle ein Gerät und dann links oder rechts die Dateien und Ordner aus.</p>
        </div>
        {chips.length ? (
          <div className="chips" role="group" aria-label="Geräte, die online sind">
            {chips.map((d) => (
              <button key={d.id} aria-pressed={device?.id === d.id} disabled={busy} onClick={() => login(d, null, null)}><i aria-hidden="true" />{d.name}</button>
            ))}
          </div>
        ) : <p className="lead">Im Moment ist kein Gerät online.</p>}

        {state.kind === "connecting" && <p className="lead" role="status">Verbindung mit {device?.name} wird aufgebaut …</p>}
        {state.kind === "error" && <div className="login alert" role="alert">
          <b>{state.text}</b>
          <div className="row"><button onClick={() => device && login(device, null, null)}>Nochmals versuchen</button></div>
        </div>}
        {state.kind === "confirmHost" && device && (
          <div className={state.changed ? "login alert" : "login"}>
            <h2>{state.changed ? `${device.name} weist sich anders aus als beim letzten Mal` : `Zum ersten Mal mit ${device.name} verbinden?`}</h2>
            <p>{state.changed
              ? "Das ist normal, wenn du den Computer neu installiert hast oder wenn der Router die Adresse an ein anderes Gerät vergeben hat. Wenn du keinen Grund dafür kennst, verbinde dich nicht."
              : "Die App merkt sich diesen Computer und warnt dich, falls sich später ein anderer dafür ausgibt."}</p>
            <details><summary>Kennung anzeigen</summary><code>{state.fingerprint}</code></details>
            <div className="row">
              <button className={state.changed ? "danger" : "primary"} style={{ marginLeft: 0 }} onClick={() => login(device, null, state.fingerprint)}>
                {state.changed ? "Ich kenne den Grund, trotzdem verbinden" : "Ja, das ist mein Computer"}
              </button>
              <button onClick={() => { setDevice(null); setState({ kind: "idle" }); }}>Abbrechen</button>
            </div>
          </div>
        )}
        {state.kind === "needPassword" && device && <Login key={device.id} device={device} {...state} onLogin={withPassword} />}
        {state.kind === "ready" && <>
          <div className="panes">{pane("local")}{pane("remote")}</div>
          <label className="check"><input type="checkbox" checked={showHidden} onChange={() => setShowHidden(!showHidden)} />Versteckte Dateien anzeigen</label>
        </>}
      </main>

      {state.kind === "ready" && device && (
        <div className="bar">
          <div role="status">
            {busy ? <>
              {progress ? `${size(progress.doneBytes)} von ${size(progress.totalBytes)}` : "Wird vorbereitet …"}
              {progress && <><small>{progress.file}</small><progress aria-label="Fortschritt" max={progress.totalBytes || 1} value={progress.doneBytes} /></>}
            </> : exists ? `Gibt es dort schon: ${exists.slice(0, 4).join(", ")}${exists.length > 4 ? ` und ${exists.length - 4} weitere` : ""}. Ordner werden ergänzt, gleichnamige Dateien darin ersetzt.`
              : message || (picked.names.length ? `${picked.names.length} ausgewählt` : "Noch nichts ausgewählt")}
          </div>
          {busy ? <button className="big" onClick={() => cancelTransfer()}>Abbrechen</button>
            : exists ? <><button className="big" onClick={() => start(true)}>Ersetzen</button><button onClick={() => setExists(null)}>Nicht ersetzen</button></>
              : <button className="big" disabled={!picked.names.length} onClick={() => start(false)}>
                {picked.side === "local" ? `An ${device.name} senden` : "Auf diesen Computer holen"}
              </button>}
        </div>
      )}
    </div>
  );
}

interface LoginProps { device: Device; wrong: boolean; allowed: boolean; lockedKey: boolean; onLogin: (user: string, password: string, keep: boolean) => void }

function Login({ device, wrong, allowed, lockedKey, onLogin }: LoginProps) {
  const [user, setUser] = useState(device.user);
  const [password, setPassword] = useState("");
  const [keep, setKeep] = useState(true);
  function submit(e: FormEvent) {
    e.preventDefault();
    onLogin(user.trim(), password, keep);
    setPassword("");
  }
  return (
    <form className="login" onSubmit={submit}>
      <h2>Bei {device.name} anmelden</h2>
      {wrong && <p className="warn" role="alert">Benutzername oder Passwort stimmt nicht.</p>}
      {!allowed && <p className="warn">{device.name} erlaubt keine Anmeldung mit Passwort, und keiner deiner Schlüssel hat gepasst. Prüfe den Benutzernamen.</p>}
      {lockedKey && <p className="muted">Auf diesem Computer liegt ein Schlüssel, der selbst mit einem Passwort geschützt ist. Die App kann ihn nur benutzen, wenn er im SSH-Agent geladen ist.</p>}
      <label>Benutzername auf {device.name}
        <input required value={user} autoCapitalize="none" spellCheck={false} onChange={(e) => setUser(e.target.value)} />
      </label>
      {allowed && <>
        <label>Passwort auf {device.name}
          <input type="password" autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
        </label>
        <p className="muted">Das ist das Passwort, mit dem du dich direkt an diesem Computer anmeldest. Bei Windows nicht die PIN. Die App speichert es nicht. Hast du schon einen Schlüssel, kannst du das Feld leer lassen.</p>
        <label className="check"><input type="checkbox" checked={keep} onChange={() => setKeep(!keep)} />In Zukunft ohne Passwort verbinden</label>
      </>}
      <div className="row"><button className="primary">Verbinden</button></div>
    </form>
  );
}

interface PaneProps {
  title: string; side: Side; list: Listing | null; error: string; picked: string[]; showHidden: boolean; disabled: boolean;
  onOpen: (path: string | null) => void; onPick: (name: string) => void;
}

function Pane({ title, side, list, error, picked, showHidden, disabled, onOpen, onPick }: PaneProps) {
  const entries = list?.entries.filter((e) => showHidden || !e.hidden || picked.includes(e.name)) ?? [];
  const drives = list?.path === "";
  function join(name: string) {
    if (!list || drives) return name;
    const sep = side === "local" && list.path.includes("\\") ? "\\" : "/";
    return list.path.endsWith(sep) ? list.path + name : list.path + sep + name;
  }
  return (
    <section className={side === "remote" ? "pane there" : "pane"} aria-label={title}>
      <h2>{title}</h2>
      <div className="path">
        <button disabled={disabled || list?.parent == null} onClick={() => onOpen(list!.parent)}>Zurück</button>
        <span>{!list ? "" : drives ? "Laufwerke" : side === "remote" ? list.path.replace(/^\/(?=[A-Za-z]:)/, "") : list.path}</span>
      </div>
      {error && <p className="warn" role="alert">{error} <button className="link" onClick={() => onOpen(null)}>Zum Startordner</button></p>}
      <ul className="list">
        {entries.map((e) => (
          <li key={e.name}>
            {e.isDir ? <>
              {!drives && <input type="checkbox" aria-label={`Ordner ${e.name} auswählen`} disabled={disabled} checked={picked.includes(e.name)} onChange={() => onPick(e.name)} />}
              <button className="folder" disabled={disabled} onClick={() => onOpen(join(e.name))}>
                <svg width="20" height="16" viewBox="0 0 20 16" aria-hidden="true"><path d="M1 3a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2z" fill="#0b5c4c" /></svg>
                {e.name}
              </button>
            </> : <>
              <label><input type="checkbox" disabled={disabled} checked={picked.includes(e.name)} onChange={() => onPick(e.name)} /><span>{e.name}</span></label>
              <span>{size(e.size)}</span>
            </>}
          </li>
        ))}
        {list && !entries.length && <li>Dieser Ordner ist leer.</li>}
      </ul>
    </section>
  );
}
