import { useEffect, useRef, useState } from "react";
import { cancelTransfer, connect, discardRest, listLocal, listRemote, transfer, type Device, type Dropped, type Listing, type Order, type Past, type Pins, type Progress } from "./api";
import type { Access } from "./DeviceCard";
import FilePane, { pretty, samePick, type Pick, type Side } from "./FilePane";
import HistoryDialog, { names } from "./HistoryDialog";
import { size, t } from "./i18n";

interface Props {
  hidden: boolean; online: Device[]; deviceId: string; onDevice: (id: string) => void;
  access: Record<string, Access>; onAccess: (id: string, ready: boolean) => void; onSetup: (d: Device) => void;
  pins: Pins; onPins: (pins: Pins) => void; onBusy: (busy: boolean) => void;
  history: Past[]; onHistory: (change: (h: Past[]) => Past[]) => void;
  dropped: { items: Dropped[] } | null; dropping: boolean;
}

interface Job { device: Device; order: Order; past?: Past }

const count = (n: number) => (n === 1 ? t("1 Datei", "1 file") : t(`${n} Dateien`, `${n} files`));

export default function FilesView({ hidden, online, deviceId, onDevice, access, onAccess, onSetup, pins, onPins, onBusy, history, onHistory, dropped, dropping }: Props) {
  const [lists, setLists] = useState<Record<Side, Listing | null>>({ local: null, remote: null });
  const [paneError, setPaneError] = useState<Record<Side, string>>({ local: "", remote: "" });
  const [picked, setPicked] = useState<{ side: Side; items: Pick[] }>({ side: "local", items: [] });
  const [showHidden, setShowHidden] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [busy, setBusy] = useState(false);
  const [exists, setExists] = useState<{ names: string[]; jobs: Job[] } | null>(null);
  const [also, setAlso] = useState<string[]>([]);
  const [now, setNow] = useState("");
  const [stopped, setStopped] = useState<string | null>(null);
  const [showHistory, setShowHistory] = useState(false);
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

  // Von ausserhalb in die App gezogen.
  useEffect(() => {
    if (!dropped?.items.length || busy) return;
    setPicked({ side: "local", items: dropped.items });
    setExists(null);
    setMessage("");
    setStopped(null);
  }, [dropped]);

  /** Bei weiteren Computern ist kein Ordner offen, darum kommt es dort in die Downloads. */
  async function downloads(d: Device) {
    if ((await connect(d, null, null)).kind !== "ready") throw t("Der Zugriff ist nicht mehr eingerichtet.", "Access is no longer set up.");
    const home = (await listRemote(d.id, null)).path;
    const folder = home.replace(/\/$/, "") + "/Downloads";
    return listRemote(d.id, folder).then((l) => l.path, () => home);
  }

  async function start() {
    if (!device || !lists.local || !lists.remote || !picked.items.length) return;
    const send = picked.side === "local";
    const order = (target: string): Order => ({ direction: send ? "send" : "fetch", sources: picked.items.map(({ dir, name }) => ({ dir, name })), target, overwrite: false });
    const jobs: Job[] = [{ device, order: order(send ? lists.remote.path : lists.local.path) }];
    const failed: string[] = [];
    if (send) for (const d of others.filter((d) => also.includes(d.id))) {
      try { jobs.push({ device: d, order: order(await downloads(d)) }); } catch (e) { failed.push(`${d.name}: ${e}`); }
    }
    run(jobs, failed);
  }

  /** Erledigt eine Übertragung nach der anderen. */
  async function run(jobs: Job[], failed: string[] = []) {
    setBusy(true);
    setExists(null);
    setMessage("");
    setStopped(null);
    const lines = [...failed];
    const there: { names: string[]; jobs: Job[] } = { names: [], jobs: [] };
    let last: string | null = null;
    for (const { device: d, order, past } of jobs) {
      const send = order.direction === "send";
      setProgress(null);
      setNow(jobs.length > 1 ? d.name : "");
      const entry: Past = { id: past?.id ?? crypto.randomUUID(), time: Date.now(), kind: order.direction, device: d.name, deviceId: d.id,
        names: order.sources.slice(0, 50).map((s) => s.name), files: 0, target: pretty(order.target), state: "stopped", order: { ...order, overwrite: true, resume: true } };
      let cancelled = false;
      try {
        // Nach einem Unterbruch ist die alte Verbindung meist weg.
        if ((await connect(d, null, null)).kind !== "ready") throw t("Der Zugriff ist nicht mehr eingerichtet.", "Access is no longer set up.");
        const r = await transfer(d.id, order, setProgress);
        if (r.kind === "exists") {
          there.names.push(...r.names.map((n) => (jobs.length > 1 ? `${n} (${d.name})` : n)));
          there.jobs.push({ device: d, order: { ...order, overwrite: true } });
          continue;
        }
        entry.files = r.files;
        if (r.kind === "stopped") {
          entry.error = r.error ?? "";
          entry.rest = r.rest;
          cancelled = !r.error;
          lines.push(r.error ? `${jobs.length > 1 ? `${d.name}: ` : ""}${r.error}` : t(`Abgebrochen. Vorher fertig übertragen: ${count(r.files)}.`, `Cancelled. Finished before: ${count(r.files)}.`));
        } else {
          entry.state = "done";
          delete entry.order;
          const where = send ? t(`auf ${d.name}`, `to ${d.name}`) : t("auf diesen Computer", "to this computer");
          lines.push(t(`${count(r.files)} ${where} übertragen.`, `${count(r.files)} transferred ${where}.`) + (r.skipped ? t(` ${r.skipped} Verknüpfungen oder Spezialdateien ausgelassen.`, ` ${r.skipped} links or special files left out.`) : ""));
        }
      } catch (e) {
        entry.error = String(e);
        lines.push(jobs.length > 1 ? `${d.name}: ${e}` : String(e));
      }
      if (entry.state === "stopped") last = entry.id;
      onHistory((h) => [entry, ...h.filter((x) => x.id !== entry.id)]);
      if (d.id === device?.id || !send) browse(send ? "remote" : "local", send ? lists.remote?.path ?? null : lists.local?.path ?? null);
      if (cancelled) {
        const rest = jobs.slice(jobs.findIndex((j) => j.device.id === d.id) + 1).map((j) => j.device.name);
        if (rest.length) lines.push(t(`Nicht begonnen: ${rest.join(", ")}.`, `Not started: ${rest.join(", ")}.`));
        break;
      }
    }
    setBusy(false);
    setProgress(null);
    setNow("");
    setMessage(lines.join(" "));
    if (there.jobs.length) setExists(there);
    else { setPicked((p) => ({ ...p, items: [] })); setStopped(last); }
  }

  const resume = (p: Past) => {
    const d = online.find((d) => d.id === p.deviceId);
    if (!d || !p.order) return;
    setShowHistory(false);
    setPicked((x) => ({ ...x, items: [] }));
    run([{ device: d, order: p.order, past: p }]);
  };
  async function discard(p: Past) {
    try {
      if (p.rest && p.order) {
        const d = online.find((d) => d.id === p.deviceId);
        if (d && p.order.direction === "send") await connect(d, null, null);
        await discardRest(p.order.direction === "send" ? p.deviceId : null, p.rest);
      }
      onHistory((h) => h.map((x) => (x.id === p.id ? { ...x, order: undefined, rest: null } : x)));
      setStopped(null);
      setMessage("");
    } catch (e) { setMessage(String(e)); }
  }

  function toggle(side: Side, item: Pick) {
    setExists(null);
    setMessage("");
    setStopped(null);
    setPicked((p) => {
      const items = p.side === side ? p.items : [];
      return { side, items: items.some((i) => samePick(i, item)) ? items.filter((i) => !samePick(i, item)) : [...items, item] };
    });
  }

  const others = online.filter((d) => d.id !== device?.id && access[d.id] === "ready");
  const more = others.filter((d) => also.includes(d.id));
  const open = history.find((p) => p.id === stopped && p.order);
  const send = picked.side === "local";
  const target = send ? lists.remote : lists.local;
  const total = picked.items.reduce((n, i) => n + i.size, 0);
  const blocked = !picked.items.length || !target || target.path === "";
  const chips = device && !online.some((d) => d.id === device.id) ? [...online, device] : online;
  const pane = (side: Side) => {
    const key = side === "local" ? "local" : device?.id ?? "";
    return (
      <FilePane key={key} title={side === "local" ? t("Dieser Computer", "This computer") : device?.name ?? ""} side={side} deviceId={device?.id ?? ""} list={lists[side]} error={paneError[side]}
        picked={picked.side === side ? picked.items : []} pins={pins[key] ?? []} showHidden={showHidden} disabled={busy}
        onOpen={(path) => browse(side, path)} onPick={(item) => toggle(side, item)} onPins={(p) => onPins({ ...pins, [key]: p })} />
    );
  };

  return (
    <div className="files" hidden={hidden}>
      <main>
        <div className="title">
          <h1>{t("Dateien übertragen", "Transfer files")}</h1>
          <button onClick={() => setShowHistory(true)}>{t("Verlauf", "History")}</button>
          {chips.length > 0 && <div className="chips" role="group" aria-label={t("Geräte, die online sind", "Devices that are online")}>
            {chips.map((d) => (
              <button key={d.id} aria-pressed={device?.id === d.id} disabled={busy} onClick={() => onDevice(d.id)}><i aria-hidden="true" />{d.name}</button>
            ))}
          </div>}
        </div>
        {!chips.length && <p className="lead">{t("Im Moment ist kein Gerät online.", "No device is online right now.")}</p>}
        {device && state === "checking" && <p className="lead" role="status">{t(`Verbindung mit ${device.name} wird aufgebaut …`, `Connecting to ${device.name} …`)}</p>}
        {device && state === "missing" && (
          <div className="ask">
            <div><b>{t(`Für ${device.name} fehlt noch der Zugriff.`, `Access to ${device.name} is not set up yet.`)}</b> {t("Das richtest du einmal ein, danach öffnen sich die Dateien direkt.", "You set it up once, after that the files open right away.")}</div>
            <div className="row"><button className="primary" onClick={() => onSetup(device)}>{t("Zugriff einrichten", "Set up access")}</button></div>
          </div>
        )}
        {ready && <>
          <div className={dropping ? "panes over" : "panes"}>{pane("local")}{pane("remote")}</div>
          <label className="check"><input type="checkbox" checked={showHidden} onChange={() => setShowHidden(!showHidden)} />{t("Versteckte Dateien anzeigen", "Show hidden files")}</label>
        </>}
      </main>

      {ready && device && (
        <div className="bar">
          <div role="status">
            {busy ? <>
              {now && <small>{t(`An ${now}`, `To ${now}`)}</small>}
              {progress ? t(`${size(progress.doneBytes)} von ${size(progress.totalBytes)}`, `${size(progress.doneBytes)} of ${size(progress.totalBytes)}`) : t("Wird vorbereitet …", "Preparing …")}
              {progress && <><small>{progress.file}</small><progress aria-label={t("Fortschritt", "Progress")} max={progress.totalBytes || 1} value={progress.doneBytes} /></>}
            </> : exists ? <>{message && <small>{message}</small>}{t(`Gibt es dort schon: ${short(exists.names)}. Ordner werden ergänzt, gleichnamige Dateien darin ersetzt.`, `Already exists there: ${short(exists.names)}. Folders are merged, files with the same name are replaced.`)}</>
              : picked.items.length ? <>
                {t(`${picked.items.length} ausgewählt`, `${picked.items.length} selected`)}{total > 0 && `, ${size(total)}`}
                <small>{target && target.path !== "" ? t(`Kommt nach: ${send ? device.name : "Dieser Computer"}, ${pretty(target.path)}`, `Goes to: ${send ? device.name : "This computer"}, ${pretty(target.path)}`) : t("Öffne auf der anderen Seite zuerst einen Ordner.", "Open a folder on the other side first.")}</small>
                {send && others.length > 0 && <div className="also" role="group" aria-label={t("Auch an", "Also to")}><span>{t("Auch an:", "Also to:")}</span>{others.map((d) => (
                  <label className="check" key={d.id}><input type="checkbox" checked={also.includes(d.id)} onChange={() => setAlso((a) => (a.includes(d.id) ? a.filter((x) => x !== d.id) : [...a, d.id]))} />{d.name}</label>
                ))}{more.length > 0 && <small>{t("Dort kommt es in den Ordner Downloads.", "It goes to the Downloads folder there.")}</small>}</div>}
              </> : message || <>{t("Noch nichts ausgewählt", "Nothing selected yet")}<small>{t("Hake links oder rechts an, was du übertragen möchtest, oder ziehe Dateien in dieses Fenster.", "Tick what you want to transfer on the left or right, or drag files into this window.")}</small></>}
          </div>
          {busy ? <button className="big" onClick={() => cancelTransfer()}>{t("Abbrechen", "Cancel")}</button>
            : exists ? <><button className="big" onClick={() => run(exists.jobs)}>{t("Ersetzen", "Replace")}</button><button className="clear" onClick={() => { setExists(null); setMessage(""); }}>{t("Nicht ersetzen", "Don’t replace")}</button></>
              : open && !picked.items.length ? <><button className="big" disabled={!online.some((d) => d.id === open.deviceId)} title={names(open)} onClick={() => resume(open)}>{t("Fortsetzen", "Continue")}</button><button className="clear" onClick={() => discard(open)}>{t("Verwerfen", "Discard")}</button></>
              : <>
                {picked.items.length > 0 && <button className="clear" onClick={() => setPicked((p) => ({ ...p, items: [] }))}>{t("Auswahl aufheben", "Clear selection")}</button>}
                <button className="big" disabled={blocked} onClick={start}>{!send ? t("Auf diesen Computer holen", "Get to this computer") : more.length ? t(`An ${more.length + 1} Computer senden`, `Send to ${more.length + 1} computers`) : t(`An ${device.name} senden`, `Send to ${device.name}`)}</button>
              </>}
        </div>
      )}
      {showHistory && <HistoryDialog list={history} busy={busy} online={online.filter((d) => access[d.id] === "ready").map((d) => d.id)}
        onResume={resume} onDiscard={discard} onClear={() => onHistory(() => [])} onClose={() => setShowHistory(false)} />}
    </div>
  );
}

const short = (n: string[]) => (n.length > 4 ? t(`${n.slice(0, 4).join(", ")} und ${n.length - 4} weitere`, `${n.slice(0, 4).join(", ")} and ${n.length - 4} more`) : n.join(", "));
