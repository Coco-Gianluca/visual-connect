import { useEffect, useRef, useState } from "react";
import { cancelTransfer, connect, listLocal, listRemote, transfer, type Device, type Listing, type Pins, type Progress } from "./api";
import type { Access } from "./DeviceCard";
import FilePane, { pretty, samePick, size, type Pick, type Side } from "./FilePane";

interface Props {
  hidden: boolean; online: Device[]; deviceId: string; onDevice: (id: string) => void;
  access: Record<string, Access>; onAccess: (id: string, ready: boolean) => void; onSetup: (d: Device) => void;
  pins: Pins; onPins: (pins: Pins) => void; onBusy: (busy: boolean) => void;
}

const count = (n: number) => (n === 1 ? "1 Datei" : `${n} Dateien`);

export default function FilesView({ hidden, online, deviceId, onDevice, access, onAccess, onSetup, pins, onPins, onBusy }: Props) {
  const [lists, setLists] = useState<Record<Side, Listing | null>>({ local: null, remote: null });
  const [paneError, setPaneError] = useState<Record<Side, string>>({ local: "", remote: "" });
  const [picked, setPicked] = useState<{ side: Side; items: Pick[] }>({ side: "local", items: [] });
  const [showHidden, setShowHidden] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [busy, setBusy] = useState(false);
  const [exists, setExists] = useState<string[] | null>(null);
  const [message, setMessage] = useState("");
  const steps = useRef({ local: 0, remote: 0 });
  // Während einer Übertragung kann das Gerät aus der Online-Liste fallen.
  const last = useRef<Device | null>(null);

  const device = online.find((d) => d.id === deviceId) ?? (last.current?.id === deviceId ? last.current : null);
  useEffect(() => { if (device) last.current = device; }, [device]);
  const state = device ? access[device.id] ?? "checking" : null;
  const ready = state === "ready";

  useEffect(() => { onBusy(busy); }, [busy, onBusy]);
  useEffect(() => { browse("local", null); }, []);
  // Ohne Auswahl das erste Gerät nehmen, das bereit ist.
  useEffect(() => {
    if (hidden || deviceId) return;
    const first = online.find((d) => access[d.id] === "ready") ?? online[0];
    if (first) onDevice(first.id);
  }, [hidden, deviceId, online, access, onDevice]);
  useEffect(() => {
    steps.current.remote++;
    setLists((l) => ({ ...l, remote: null }));
    setPaneError((e) => ({ ...e, remote: "" }));
    setPicked({ side: "local", items: [] });
    setExists(null);
    setMessage("");
    if (ready) browse("remote", null);
  }, [deviceId, ready]);

  async function browse(side: Side, path: string | null) {
    const mine = ++steps.current[side];
    const d = device;
    try {
      let list: Listing;
      if (side === "local") list = await listLocal(path);
      else {
        if (!d) return;
        // Nach dem Ruhezustand ist die alte Verbindung weg: still neu verbinden.
        if ((await connect(d, null, null)).kind !== "ready") {
          if (mine === steps.current[side]) onAccess(d.id, false);
          return;
        }
        list = await listRemote(d.id, path);
      }
      if (mine !== steps.current[side]) return;
      setLists((l) => ({ ...l, [side]: list }));
      setPaneError((e) => ({ ...e, [side]: "" }));
      const chosen = list.select && list.entries.find((e) => e.name === list.select);
      if (chosen) setPicked({ side, items: [{ dir: list.path, name: chosen.name, isDir: false, size: chosen.size }] });
      else setPicked((p) => (p.side === side ? { side, items: [] } : p));
      setExists(null);
    } catch (e) {
      if (mine === steps.current[side]) setPaneError((x) => ({ ...x, [side]: String(e) }));
    }
  }

  async function start(overwrite: boolean) {
    if (!device || !lists.local || !lists.remote || !picked.items.length) return;
    const send = picked.side === "local";
    const target = send ? lists.remote.path : lists.local.path;
    setBusy(true);
    setExists(null);
    setMessage("");
    setProgress(null);
    let changed = true;
    try {
      const sources = picked.items.map(({ dir, name }) => ({ dir, name }));
      const r = await transfer(device.id, { direction: send ? "send" : "fetch", sources, target, overwrite }, setProgress);
      if (r.kind === "exists") {
        changed = false;
        setExists(r.names);
      } else if (r.kind === "cancelled") {
        setMessage(`Abgebrochen. Davor wurden ${count(r.files)} fertig übertragen.`);
      } else {
        const where = send ? `auf ${device.name}` : "auf diesen Computer";
        setMessage(`${count(r.files)} ${where} übertragen.${r.skipped ? ` ${r.skipped} Verknüpfungen oder Spezialdateien ausgelassen.` : ""}`);
      }
    } catch (e) {
      setMessage(String(e));
    }
    setBusy(false);
    setProgress(null);
    if (changed) {
      setPicked((p) => ({ ...p, items: [] }));
      browse(send ? "remote" : "local", target);
    }
  }

  function toggle(side: Side, item: Pick) {
    setExists(null);
    setMessage("");
    setPicked((p) => {
      const items = p.side === side ? p.items : [];
      return { side, items: items.some((i) => samePick(i, item)) ? items.filter((i) => !samePick(i, item)) : [...items, item] };
    });
  }

  const send = picked.side === "local";
  const target = send ? lists.remote : lists.local;
  const total = picked.items.reduce((n, i) => n + i.size, 0);
  const blocked = !picked.items.length || !target || target.path === "";
  const chips = device && !online.some((d) => d.id === device.id) ? [...online, device] : online;
  const pane = (side: Side) => {
    const key = side === "local" ? "local" : device?.id ?? "";
    return (
      <FilePane key={key} title={side === "local" ? "Dieser Computer" : device?.name ?? ""} side={side} deviceId={device?.id ?? ""} list={lists[side]} error={paneError[side]}
        picked={picked.side === side ? picked.items : []} pins={pins[key] ?? []} showHidden={showHidden} disabled={busy}
        onOpen={(path) => browse(side, path)} onPick={(item) => toggle(side, item)} onPins={(p) => onPins({ ...pins, [key]: p })} />
    );
  };

  return (
    <div className="files" hidden={hidden}>
      <main>
        <div className="title">
          <h1>Dateien übertragen</h1>
          {chips.length > 0 && <div className="chips" role="group" aria-label="Geräte, die online sind">
            {chips.map((d) => (
              <button key={d.id} aria-pressed={device?.id === d.id} disabled={busy} onClick={() => onDevice(d.id)}><i aria-hidden="true" />{d.name}</button>
            ))}
          </div>}
        </div>
        {!chips.length && <p className="lead">Im Moment ist kein Gerät online.</p>}
        {device && state === "checking" && <p className="lead" role="status">Verbindung mit {device.name} wird aufgebaut …</p>}
        {device && state === "missing" && (
          <div className="ask">
            <div><b>Für {device.name} fehlt noch der Zugriff.</b> Das richtest du einmal ein, danach öffnen sich die Dateien direkt.</div>
            <div className="row"><button className="primary" onClick={() => onSetup(device)}>Zugriff einrichten</button></div>
          </div>
        )}
        {ready && <>
          <div className="panes">{pane("local")}{pane("remote")}</div>
          <label className="check"><input type="checkbox" checked={showHidden} onChange={() => setShowHidden(!showHidden)} />Versteckte Dateien anzeigen</label>
        </>}
      </main>

      {ready && device && (
        <div className="bar">
          <div role="status">
            {busy ? <>
              {progress ? `${size(progress.doneBytes)} von ${size(progress.totalBytes)}` : "Wird vorbereitet …"}
              {progress && <><small>{progress.file}</small><progress aria-label="Fortschritt" max={progress.totalBytes || 1} value={progress.doneBytes} /></>}
            </> : exists ? `Gibt es dort schon: ${exists.slice(0, 4).join(", ")}${exists.length > 4 ? ` und ${exists.length - 4} weitere` : ""}. Ordner werden ergänzt, gleichnamige Dateien darin ersetzt.`
              : picked.items.length ? <>
                {picked.items.length} ausgewählt{total > 0 && `, ${size(total)}`}
                <small>{target && target.path !== "" ? `Kommt nach: ${send ? device.name : "Dieser Computer"}, ${pretty(target.path)}` : "Öffne auf der anderen Seite zuerst einen Ordner."}</small>
              </> : message || <>Noch nichts ausgewählt<small>Hake links oder rechts an, was du übertragen möchtest.</small></>}
          </div>
          {busy ? <button className="big" onClick={() => cancelTransfer()}>Abbrechen</button>
            : exists ? <><button className="big" onClick={() => start(true)}>Ersetzen</button><button onClick={() => setExists(null)}>Nicht ersetzen</button></>
              : <>
                {picked.items.length > 0 && <button className="clear" onClick={() => setPicked((p) => ({ ...p, items: [] }))}>Auswahl aufheben</button>}
                <button className="big" disabled={blocked} onClick={() => start(false)}>{send ? `An ${device.name} senden` : "Auf diesen Computer holen"}</button>
              </>}
        </div>
      )}
    </div>
  );
}
