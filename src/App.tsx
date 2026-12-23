import { useCallback, useEffect, useRef, useState } from "react";
import {
  accessChange, accessState, checkDevices, connect, copy, loadData, saveData, type Data, type Device, type Status,
} from "./api";
import { clock, fullAddress, orderText } from "./order";
import DeviceCard, { type Access } from "./DeviceCard";
import FilesView from "./FilesView";
import OwnPanel from "./OwnPanel";
import SetupDialog from "./SetupDialog";
import DeviceDialog from "./DeviceDialog";
import Updates from "./Updates";
import SearchDialog from "./SearchDialog";
import Welcome from "./Welcome";

const EVERY = 60_000;

export default function App() {
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState("");
  const [status, setStatus] = useState<Record<string, Status>>({});
  const [checkedAt, setCheckedAt] = useState(0);
  const [checking, setChecking] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [program, setProgram] = useState("");
  const [copied, setCopied] = useState("");
  const [notice, setNotice] = useState("");
  const [dialog, setDialog] = useState<Device | "new" | null>(null);
  const [searching, setSearching] = useState(false);
  const [transferring, setTransferring] = useState(false);
  const [filesDevice, setFilesDevice] = useState("");
  const [view, setView] = useState<"devices" | "files">("devices");
  /** Klappt die Anmeldung beim anderen Computer? */
  const [access, setAccess] = useState<Record<string, Access>>({});
  /** Darf der andere Computer auf diesen zugreifen? */
  const [allowed, setAllowed] = useState<Record<string, boolean>>({});
  const [setup, setSetup] = useState<Device | null>(null);
  const [ownSsh, setOwnSsh] = useState(true);
  const probed = useRef<Record<string, string>>({});
  const devicesRef = useRef<Device[]>([]);
  const run = useRef(0);

  useEffect(() => { loadData().then(setData, (e) => setError(String(e))); }, []);
  useEffect(() => {
    if (!data) return;
    devicesRef.current = data.devices;
    saveData(data).catch((e) => setNotice(`Speichern hat nicht geklappt: ${e}`));
  }, [data]);

  /** Prüft immer alle Geräte. Nur das Ergebnis der neusten Prüfung zählt. */
  const check = useCallback(async () => {
    const devices = devicesRef.current;
    const mine = ++run.current;
    if (!devices.length) return null;
    setChecking(true);
    try {
      const results = await checkDevices(devices);
      if (mine !== run.current) return null;
      const now = Date.now();
      const next = Object.fromEntries(results.map((r) => [r.id, r.status]));
      setStatus(next);
      setCheckedAt(now);
      setData((d) => d && {
        ...d,
        devices: d.devices.map((x) => {
          const r = results.find((y) => y.id === x.id);
          return r?.status === "online" ? { ...x, lastSeen: now, os: x.os || (r.osGuess ?? "") } : x;
        }),
      });
      return { next, now };
    } catch (e) {
      if (mine === run.current) setNotice(`Die Prüfung hat nicht geklappt: ${e}`);
      return null;
    } finally {
      if (mine === run.current) setChecking(false);
    }
  }, []);

  // Neu prüfen, wenn sich Adressen ändern, und danach jede Minute.
  const targets = data?.devices.map((d) => `${d.id} ${d.host} ${d.port}`).join("|") ?? "";
  useEffect(() => {
    if (!targets) return;
    check();
    const timer = setInterval(check, EVERY);
    return () => clearInterval(timer);
  }, [targets, check]);

  const setReady = useCallback((id: string, ready: boolean) => {
    setAccess((a) => ({ ...a, [id]: ready ? "ready" : "missing" }));
    if (ready) accessState(id).then((yes) => setAllowed((a) => ({ ...a, [id]: yes })), () => {});
  }, []);

  // Einmal pro Gerät still versuchen, ob ein vorhandener Schlüssel passt. Erst wenn das Gerät
  // weg war oder geändert wurde, nochmals: Wiederholte Fehlversuche sähen wie ein Angriff aus.
  useEffect(() => {
    for (const d of data?.devices ?? []) {
      if (status[d.id] !== "online") {
        if (status[d.id]) delete probed.current[d.id];
        continue;
      }
      const target = `${d.user}@${d.host}:${d.port}`;
      if (probed.current[d.id] === target) continue;
      probed.current[d.id] = target;
      if (!d.user) { setReady(d.id, false); continue; }
      setAccess((a) => ({ ...a, [d.id]: "checking" }));
      const done = (ready: boolean) => { if (probed.current[d.id] === target) setReady(d.id, ready); };
      connect(d, null, null).then((o) => done(o.kind === "ready"), () => done(false));
    }
  }, [data?.devices, status, setReady]);

  // Auch ohne Verbindung zeigen, wer schon zugreifen darf.
  const ids = data?.devices.map((d) => d.id).join("|") ?? "";
  useEffect(() => {
    for (const id of ids.split("|").filter(Boolean))
      accessState(id).then((yes) => setAllowed((a) => ({ ...a, [id]: a[id] || yes })), () => {});
  }, [ids]);

  if (error) return <main className="welcome"><h1>Die Geräteliste lässt sich nicht öffnen</h1><p className="lead">{error}</p></main>;
  if (!data) return null;

  const { devices, agent } = data;
  const online = devices.filter((d) => status[d.id] === "online");
  const rest = devices.filter((d) => status[d.id] !== "online");
  const picked = online.filter((d) => selected.includes(d.id));
  const agentName = agent.trim() || "deinen Agenten";

  async function copyText(text: string, id: string) {
    try {
      await copy(text);
      setCopied(id);
      setTimeout(() => setCopied((c) => (c === id ? "" : c)), 1800);
    } catch (e) {
      setNotice(`Kopieren hat nicht geklappt: ${e}`);
    }
  }

  /** Prüft direkt vor dem Kopieren nochmals, damit keine toten Adressen im Auftrag stehen. */
  async function copyOrder() {
    setNotice("");
    const result = await check();
    if (!result) return setNotice("Die Prüfung wurde unterbrochen. Bitte nochmals kopieren.");
    const gone = picked.filter((d) => result.next[d.id] !== "online");
    if (gone.length) {
      setSelected((s) => s.filter((id) => !gone.some((d) => d.id === id)));
      return setNotice(`Nicht mehr online: ${gone.map((d) => d.name).join(", ")}. Der Text wurde angepasst und noch nicht kopiert.`);
    }
    await copyText(orderText(program, picked, result.now), "order");
  }

  function saveDevice(d: Device) {
    setData((x) => x && { ...x, devices: x.devices.some((y) => y.id === d.id) ? x.devices.map((y) => (y.id === d.id ? d : y)) : [...x.devices, d] });
    setDialog(null);
  }
  function addDevices(added: Device[]) {
    setData((x) => x && { ...x, devices: [...x.devices, ...added] });
    setSearching(false);
  }
  async function deleteDevice(id: string) {
    // Sonst dürfte ein Computer weiter zugreifen, den man hier nicht mehr sieht.
    if (allowed[id] && !(await changeAccess(id, false))) return;
    setData((x) => {
      if (!x) return x;
      const { [id]: _, ...pins } = x.pins;
      return { ...x, pins, devices: x.devices.filter((d) => d.id !== id) };
    });
    setDialog(null);
  }
  async function changeAccess(id: string, allow: boolean) {
    setNotice("");
    try {
      await accessChange(id, allow);
      setAllowed((a) => ({ ...a, [id]: allow }));
      return true;
    } catch (e) {
      setNotice(String(e));
      return false;
    }
  }

  return (
    <div className="app">
      <header>
        <strong>Visual Connect</strong>
        {devices.length > 0 && <nav aria-label="Ansichten">
          <button aria-pressed={view === "devices"} onClick={() => setView("devices")}>Geräte</button>
          <button aria-pressed={view === "files"} onClick={() => setView("files")}>Dateien</button>
        </nav>}
        {devices.length > 0 && view === "devices" && <div className="row">
          <button onClick={() => setSearching(true)}>Computer suchen</button>
          <button onClick={() => setDialog("new")}>Selbst eingeben</button>
        </div>}
      </header>

      <Updates blocked={transferring} />

      {devices.length === 0 ? (
        <Welcome onAdd={addDevices} onManual={() => setDialog("new")} />
      ) : (<>
        {/* Bleibt im Hintergrund bestehen, damit eine Übertragung beim Wechseln weiterläuft. */}
        <FilesView hidden={view !== "files"} online={online} deviceId={filesDevice} onDevice={setFilesDevice} access={access} pins={data.pins}
          onPins={(pins) => setData((x) => x && { ...x, pins })} onSetup={setSetup} onAccess={setReady} onBusy={setTransferring} />
        <div className="split" hidden={view !== "devices"}>
          <main>
            <OwnPanel checkedAt={checkedAt} allowed={devices.filter((d) => allowed[d.id]).length} agentName={agent.trim()} onSsh={setOwnSsh} />
            <div className="title">
              <div>
                <h1>{checkedAt ? `${online.length} von ${devices.length} ${devices.length === 1 ? "ist" : "sind"} online` : "Geräte werden geprüft"}</h1>
                <p role="status">
                  {checking ? "Alle Geräte werden geprüft …" : checkedAt ? `Alle Geräte geprüft um ${clock(checkedAt)}` : ""}
                </p>
              </div>
              <button className="dark" onClick={check} disabled={checking}>{checking ? "Wird geprüft …" : "Jetzt prüfen"}</button>
            </div>

            {online.length > 0 && (
              <section className="cards" aria-label="Online">
                {online.map((d) => (
                  <DeviceCard key={d.id} device={d} access={access[d.id] ?? "checking"} allowed={!!allowed[d.id]} ownSsh={ownSsh}
                    selected={selected.includes(d.id)} copied={copied === d.id}
                    onCopy={() => copyText(fullAddress(d), d.id)} onEdit={() => setDialog(d)} onSetup={() => setSetup(d)}
                    onFiles={() => { setFilesDevice(d.id); setView("files"); }}
                    onAllow={(yes) => changeAccess(d.id, yes)}
                    onSelect={() => setSelected((s) => (s.includes(d.id) ? s.filter((x) => x !== d.id) : [...s, d.id]))} />
                ))}
              </section>
            )}

            {rest.length > 0 && (
              <section>
                <h2>{checkedAt ? "Nicht erreichbar" : "Deine Geräte"}</h2>
                {rest.map((d) => (
                  <div className="gone" key={d.id}>
                    <div><b>{d.name}</b><small>{fullAddress(d)}</small></div>
                    <div className={status[d.id] === "sshOff" ? "warn" : "muted"}>
                      {!status[d.id] ? "Wird geprüft …" : status[d.id] === "sshOff"
                        ? "Der Computer antwortet, aber SSH nicht. Wahrscheinlich ist SSH dort ausgeschaltet."
                        : `Antwortet nicht. Vermutlich ausgeschaltet oder nicht im Netzwerk.${d.lastSeen ? ` Zuletzt online: ${new Date(d.lastSeen).toLocaleString("de-CH", { dateStyle: "medium", timeStyle: "short" })}.` : ""}`}
                    </div>
                    <button className="link" onClick={() => setDialog(d)} aria-label={`${d.name} bearbeiten`}>Bearbeiten</button>
                  </div>
                ))}
              </section>
            )}
          </main>

          <aside aria-label="Auftrag für deinen Agenten">
            <h2>Auftrag für {agentName}</h2>
            <label>Wie heisst dein Agent?
              <input value={agent} placeholder="z. B. Hermes" onChange={(e) => setData({ ...data, agent: e.target.value })} />
            </label>
            <label>Welches Programm?
              <input value={program} placeholder="z. B. VLC" onChange={(e) => setProgram(e.target.value)} />
            </label>
            <div>
              <b>{picked.length === 1 ? "1 Gerät ausgewählt" : `${picked.length} Geräte ausgewählt`}</b>
              <pre>{picked.length ? orderText(program, picked, checkedAt) : "Wähle mindestens ein Gerät aus, das online ist."}</pre>
            </div>
            <button className="big" disabled={!picked.length || !program.trim() || checking} onClick={copyOrder}>
              {copied === "order" ? "Kopiert" : checking ? "Wird geprüft …" : "Text kopieren"}
            </button>
          </aside>
        </div>
      </>)}
      {notice && <div className="notice" role="alert"><span>{notice}</span><button onClick={() => setNotice("")}>Schliessen</button></div>}
      {searching && <SearchDialog known={devices.map((d) => d.host)} onAdd={addDevices}
        onManual={() => { setSearching(false); setDialog("new"); }} onClose={() => setSearching(false)} />}
      {setup && <SetupDialog device={setup} onUser={(d) => { probed.current[d.id] = `${d.user}@${d.host}:${d.port}`; saveDevice(d); }}
        onReady={(id) => setReady(id, true)} onClose={() => setSetup(null)} />}
      {dialog && <DeviceDialog device={dialog === "new" ? null : dialog} onSave={saveDevice} onDelete={deleteDevice} onClose={() => setDialog(null)} />}
    </div>
  );
}
