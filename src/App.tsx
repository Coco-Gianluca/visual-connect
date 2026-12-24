import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  accessChange, accessState, applySettings, checkDevices, connect, copy, describeFiles, findMoved, loadData, phoneInfo, phoneOffer, saveData,
  trayStatus, type Data, type Device, type Dropped, type Past, type PhoneInfo, type Status,
} from "./api";
import { clock, fullAddress, orderText } from "./order";
import DeviceCard, { type Access } from "./DeviceCard";
import FilesView from "./FilesView";
import OwnPanel from "./OwnPanel";
import SetupDialog from "./SetupDialog";
import DeviceDialog from "./DeviceDialog";
import ImportDialog from "./ImportDialog";
import Messages from "./Messages";
import PhonePair from "./PhonePair";
import PhoneView from "./PhoneView";
import SettingsView from "./SettingsView";
import TextDialog from "./TextDialog";
import UpdateBanner, { useUpdates } from "./Updates";
import { locale, setEnglish, systemIsEnglish, t, when } from "./i18n";
import SearchDialog from "./SearchDialog";
import Welcome from "./Welcome";

const EVERY = 60_000;
/** So oft wird das Heimnetz nach einem verschwundenen Computer durchsucht. */
const MOVED_EVERY = 15 * 60_000;
const MAX_HISTORY = 200;
const dark = window.matchMedia("(prefers-color-scheme: dark)");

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
  const [view, setView] = useState<"devices" | "files" | "settings" | "pair" | "phone">("devices");
  /** Klappt die Anmeldung beim anderen Computer? */
  const [access, setAccess] = useState<Record<string, Access>>({});
  /** Darf der andere Computer auf diesen zugreifen? */
  const [allowed, setAllowed] = useState<Record<string, boolean>>({});
  const [setup, setSetup] = useState<Device | null>(null);
  const [ownSsh, setOwnSsh] = useState(true);
  const [phones, setPhones] = useState<PhoneInfo>({ phones: [], pairing: null });
  const [phoneId, setPhoneId] = useState("");
  const [textTo, setTextTo] = useState<Device | null>(null);
  const [importing, setImporting] = useState(false);
  const [dropping, setDropping] = useState(false);
  const [dropped, setDropped] = useState<{ items: Dropped[] } | null>(null);
  const [systemDark, setSystemDark] = useState(dark.matches);
  const updates = useUpdates();
  const searchedAt = useRef<Record<string, number>>({});
  const looking = useRef(false);
  const probed = useRef<Record<string, string>>({});
  const devicesRef = useRef<Device[]>([]);
  const run = useRef(0);

  // Muss vor allen Texten feststehen, darum nicht erst in einem Effekt.
  const settings = data?.settings;
  const english = !settings || settings.lang === "system" ? systemIsEnglish() : settings.lang === "en";
  setEnglish(english);
  useEffect(() => {
    if (!settings) return;
    document.documentElement.lang = english ? "en" : "de";
    applySettings(english, settings.background);
  }, [english, settings]);
  const theme = !settings || settings.look === "system" ? (systemDark ? "dark" : "light") : settings.look;
  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);
  useEffect(() => { if (settings) getCurrentWebview().setZoom(settings.large ? 1.2 : 1).catch(() => {}); }, [settings?.large]);
  useEffect(() => {
    const change = () => setSystemDark(dark.matches);
    dark.addEventListener("change", change);
    return () => dark.removeEventListener("change", change);
  }, []);

  useEffect(() => { loadData().then(setData, (e) => setError(String(e))); }, []);
  useEffect(() => {
    if (!data) return;
    devicesRef.current = data.devices;
    saveData(data).catch((e) => setNotice(t(`Speichern hat nicht geklappt: ${e}`, `Saving did not work: ${e}`)));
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
      if (mine === run.current) setNotice(t(`Die Prüfung hat nicht geklappt: ${e}`, `The check did not work: ${e}`));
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

  /** Hat der Router einem Computer eine neue Adresse gegeben? Erkannt wird er nur an seiner Kennung. */
  const follow = useCallback(async (d: Device, online: string[]) => {
    const key = `${d.id} ${d.host}`;
    if (looking.current || !/^\d+\.\d+\.\d+\.\d+$/.test(d.host) || Date.now() - (searchedAt.current[key] ?? 0) < MOVED_EVERY) return;
    looking.current = true;
    searchedAt.current[key] = Date.now();
    try {
      const host = await findMoved(d.host, d.port, [d.host, ...online]);
      if (host) {
        setData((x) => x && { ...x, devices: x.devices.map((y) => (y.id === d.id && y.host === d.host ? { ...y, host } : y)) });
        setNotice(t(`${d.name} hat eine neue Adresse: ${host}. Sie ist schon eingetragen.`, `${d.name} has a new address: ${host}. It has been updated.`));
      }
    } catch { /* Beim nächsten Mal wieder. */ }
    looking.current = false;
  }, []);
  useEffect(() => {
    const devices = data?.devices ?? [];
    const gone = devices.find((d) => status[d.id] === "offline" && Date.now() - (searchedAt.current[`${d.id} ${d.host}`] ?? 0) >= MOVED_EVERY);
    if (gone) follow(gone, devices.filter((d) => status[d.id] === "online").map((d) => d.host));
  }, [status, data?.devices, follow]);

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
      connect(d, null, null).then((o) => {
        done(o.kind === "ready");
        // Unter der alten Adresse antwortet jetzt ein anderer Computer.
        if (o.kind === "confirmHost" && o.changed) follow(d, []);
      }, () => done(false));
    }
  }, [data?.devices, status, setReady, follow]);

  // Auch ohne Verbindung zeigen, wer schon zugreifen darf.
  const ids = data?.devices.map((d) => d.id).join("|") ?? "";
  useEffect(() => {
    for (const id of ids.split("|").filter(Boolean))
      accessState(id).then((yes) => setAllowed((a) => ({ ...a, [id]: a[id] || yes })), () => {});
  }, [ids]);

  // ---------- Mobilgeräte ----------
  const loadPhones = useCallback(() => { phoneInfo().then(setPhones, () => {}); }, []);
  const addHistory = useCallback((change: (h: Past[]) => Past[]) => setData((x) => x && { ...x, history: change(x.history).slice(0, MAX_HISTORY) }), []);
  const phoneNames = useRef<Record<string, string>>({});
  phoneNames.current = Object.fromEntries(phones.phones.map((p) => [p.id, p.name]));
  useEffect(() => {
    loadPhones();
    const stop = [
      listen("phones", loadPhones),
      listen<{ phone: string; name: string; size: number }>("phone-received", ({ payload: r }) => {
        if (r.name) addHistory((h) => [{ id: crypto.randomUUID(), time: Date.now(), kind: "phone", device: phoneNames.current[r.phone] ?? "", deviceId: r.phone, names: [r.name], files: 1, target: "", state: "done" }, ...h]);
      }),
    ];
    return () => stop.forEach((s) => s.then((f) => f()));
  }, [loadPhones, addHistory]);
  const hasPhones = phones.phones.length > 0;
  useEffect(() => {
    if (!hasPhones) return;
    const timer = setInterval(loadPhones, 5000);
    return () => clearInterval(timer);
  }, [hasPhones, loadPhones]);

  // ---------- Dateien in die App ziehen ----------
  const drop = useRef<(paths: string[]) => void>(() => {});
  drop.current = async (paths) => {
    if (view === "phone") return phoneOffer(phoneId, paths, null).then(loadPhones, (e) => setNotice(String(e)));
    if (transferring || view === "pair" || !data?.devices.length) return;
    setDropped({ items: await describeFiles(paths) });
    setView("files");
  };
  useEffect(() => {
    const stop = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "enter") setDropping(true);
      if (p.type === "leave" || p.type === "drop") setDropping(false);
      if (p.type === "drop" && p.paths.length) drop.current(p.paths);
    });
    return () => { stop.then((f) => f()); };
  }, []);

  // ---------- Symbol in der Taskleiste ----------
  const trayLines = useMemo(() => (data?.devices ?? []).map((d) => `${status[d.id] === "online" ? "●" : "○"} ${d.name}, ${status[d.id] === "online" ? "online" : "offline"}`), [data?.devices, status]);
  useEffect(() => {
    if (!data) return;
    const n = data.devices.filter((d) => status[d.id] === "online").length;
    trayStatus(data.devices.length ? t(`${n} von ${data.devices.length} online`, `${n} of ${data.devices.length} online`) : "Visual Connect", trayLines);
  }, [trayLines, english, !data]);

  if (error) return <main className="welcome"><h1>{t("Die Geräteliste lässt sich nicht öffnen", "The device list cannot be opened")}</h1><p className="lead">{error}</p></main>;
  if (!data || !settings) return null;

  const { devices, agent } = data;
  const online = devices.filter((d) => status[d.id] === "online");
  const rest = devices.filter((d) => status[d.id] !== "online");
  const picked = online.filter((d) => selected.includes(d.id));
  const phone = phones.phones.find((p) => p.id === phoneId);
  const agentName = agent.trim() || t("deinen Agenten", "your agent");

  async function copyText(text: string, id: string) {
    try {
      await copy(text);
      setCopied(id);
      setTimeout(() => setCopied((c) => (c === id ? "" : c)), 1800);
    } catch (e) {
      setNotice(t(`Kopieren hat nicht geklappt: ${e}`, `Copying did not work: ${e}`));
    }
  }

  /** Prüft direkt vor dem Kopieren nochmals, damit keine toten Adressen im Auftrag stehen. */
  async function copyOrder() {
    setNotice("");
    const result = await check();
    if (!result) return setNotice(t("Die Prüfung wurde unterbrochen. Bitte nochmals kopieren.", "The check was interrupted. Please copy again."));
    const gone = picked.filter((d) => result.next[d.id] !== "online");
    if (gone.length) {
      setSelected((s) => s.filter((id) => !gone.some((d) => d.id === id)));
      return setNotice(t(`Nicht mehr online: ${gone.map((d) => d.name).join(", ")}. Der Text wurde angepasst und noch nicht kopiert.`, `No longer online: ${gone.map((d) => d.name).join(", ")}. The text was adjusted and not copied yet.`));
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
    <div className={view === "phone" ? "app fixed" : "app"}>
      <header>
        <strong>Visual Connect</strong>
        <nav aria-label={t("Ansichten", "Views")}>
          <button aria-pressed={view === "devices" || view === "phone" || view === "pair"} onClick={() => setView("devices")}>{t("Geräte", "Devices")}</button>
          {devices.length > 0 && <button aria-pressed={view === "files"} onClick={() => setView("files")}>{t("Dateien", "Files")}</button>}
        </nav>
        {(devices.length > 0 || hasPhones) && view === "devices" && <div className="row">
          <button onClick={() => setSearching(true)}>{t("Computer suchen", "Find computers")}</button>
          <button onClick={() => setDialog("new")}>{t("Selbst eingeben", "Enter manually")}</button>
          <button onClick={() => setView("pair")}>{t("Mobilgerät verbinden", "Connect a mobile device")}</button>
        </div>}
        <button className="gear" aria-pressed={view === "settings"} onClick={() => setView("settings")}>
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d="M4 7h9M19 7h1M4 17h1M11 17h9" /><circle cx="16" cy="7" r="3" /><circle cx="8" cy="17" r="3" /></svg>
          {t("Einstellungen", "Settings")}
        </button>
      </header>

      <UpdateBanner updates={updates} blocked={transferring} />
      <Messages onError={setNotice} />

      {view === "settings" && <SettingsView settings={settings} agent={agent} updates={updates} blocked={transferring} onError={setNotice}
        onSettings={(s) => setData((x) => x && { ...x, settings: s })} onAgent={(name) => setData((x) => x && { ...x, agent: name })} onImport={() => setImporting(true)} />}
      {view === "pair" && <PhonePair info={phones} onReload={loadPhones} onClose={() => setView("devices")} onDone={(id) => { loadPhones(); setPhoneId(id); setView("phone"); }} />}
      {view === "phone" && phone && <PhoneView key={phone.id} phone={phone} dropping={dropping} onReload={loadPhones} onError={setNotice} onPair={() => setView("pair")} onBack={() => setView("devices")} />}

      {devices.length === 0 && !hasPhones ? (
        view === "devices" && <Welcome onAdd={addDevices} onManual={() => setDialog("new")} onPhone={() => setView("pair")} />
      ) : (<>
        {/* Bleibt im Hintergrund bestehen, damit eine Übertragung beim Wechseln weiterläuft. */}
        <FilesView hidden={view !== "files"} online={online} deviceId={filesDevice} onDevice={setFilesDevice} access={access} pins={data.pins}
          onPins={(pins) => setData((x) => x && { ...x, pins })} onSetup={setSetup} onAccess={setReady} onBusy={setTransferring}
          history={data.history} onHistory={addHistory} dropped={dropped} dropping={dropping && view === "files"} />
        <div className="split" hidden={view !== "devices"}>
          <main>
            <OwnPanel checkedAt={checkedAt} allowed={devices.filter((d) => allowed[d.id]).length} agentName={agent.trim()} onSsh={setOwnSsh} />
            {devices.length > 0 && <div className="title">
              <div>
                <h1>{checkedAt ? t(`${online.length} von ${devices.length} ${devices.length === 1 ? "ist" : "sind"} online`, `${online.length} of ${devices.length} ${devices.length === 1 ? "is" : "are"} online`) : t("Geräte werden geprüft", "Checking devices")}</h1>
                <p role="status">
                  {checking ? t("Alle Geräte werden geprüft …", "Checking all devices …") : checkedAt ? t(`Alle Geräte geprüft um ${clock(checkedAt)}`, `All devices checked at ${clock(checkedAt)}`) : ""}
                </p>
              </div>
              <button className="dark" onClick={check} disabled={checking}>{checking ? t("Wird geprüft …", "Checking …") : t("Jetzt prüfen", "Check now")}</button>
            </div>}

            {online.length > 0 && (
              <section className="cards" aria-label="Online">
                {online.map((d) => (
                  <DeviceCard key={d.id} device={d} access={access[d.id] ?? "checking"} allowed={!!allowed[d.id]} ownSsh={ownSsh}
                    selected={selected.includes(d.id)} copied={copied === d.id}
                    onCopy={() => copyText(fullAddress(d), d.id)} onEdit={() => setDialog(d)} onSetup={() => setSetup(d)}
                    onFiles={() => { setFilesDevice(d.id); setView("files"); }}
                    onAllow={(yes) => changeAccess(d.id, yes)} onText={() => setTextTo(d)}
                    onSelect={() => setSelected((s) => (s.includes(d.id) ? s.filter((x) => x !== d.id) : [...s, d.id]))} />
                ))}
              </section>
            )}

            {hasPhones && (
              <section>
                <h2>{t("Mobilgeräte", "Mobile devices")}</h2>
                <div className="cards">{phones.phones.map((p) => (
                  <article key={p.id} className="mobile">
                    <div className="top"><h2>{p.name}</h2>
                      <span className={p.connected ? "online" : "online away"}><i aria-hidden="true" />{p.connected ? t("Verbunden", "Connected") : t("Nicht verbunden", "Not connected")}</span></div>
                    <span className="muted">{p.connected ? t("Gerade verbunden", "Connected right now") : p.lastSeen ? t(`Zuletzt ${when(p.lastSeen)}`, `Last seen ${when(p.lastSeen)}`) : t("Noch nie verbunden", "Never connected")}</span>
                    <button onClick={() => { setPhoneId(p.id); setView("phone"); }}>{t("Senden und Empfangenes", "Send and received")}</button>
                  </article>
                ))}</div>
              </section>
            )}

            {rest.length > 0 && (
              <section>
                <h2>{checkedAt ? t("Nicht erreichbar", "Not reachable") : t("Deine Geräte", "Your devices")}</h2>
                {rest.map((d) => (
                  <div className="gone" key={d.id}>
                    <div><b>{d.name}</b><small>{fullAddress(d)}</small></div>
                    <div className={status[d.id] === "sshOff" ? "warn" : "muted"}>
                      {!status[d.id] ? t("Wird geprüft …", "Checking …") : status[d.id] === "sshOff"
                        ? t("Der Computer antwortet, aber SSH nicht. Wahrscheinlich ist SSH dort ausgeschaltet.", "The computer answers, but SSH does not. SSH is probably turned off there.")
                        : t("Antwortet nicht. Vermutlich ausgeschaltet oder nicht im Netzwerk.", "No answer. Probably switched off or not on the network.") + (d.lastSeen ? ` ${t("Zuletzt online:", "Last online:")} ${new Date(d.lastSeen).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" })}.` : "")}
                    </div>
                    <button className="link" onClick={() => setDialog(d)} aria-label={t(`${d.name} bearbeiten`, `Edit ${d.name}`)}>{t("Bearbeiten", "Edit")}</button>
                  </div>
                ))}
              </section>
            )}
          </main>

          {devices.length > 0 && <aside aria-label={t("Auftrag für deinen Agenten", "Request for your agent")}>
            <h2>{t(`Auftrag für ${agentName}`, `Request for ${agentName}`)}</h2>
            <label>{t("Welches Programm?", "Which program?")}
              <input value={program} placeholder={t("z. B. VLC", "e.g. VLC")} onChange={(e) => setProgram(e.target.value)} />
            </label>
            <div>
              <b>{picked.length === 1 ? t("1 Gerät ausgewählt", "1 device selected") : t(`${picked.length} Geräte ausgewählt`, `${picked.length} devices selected`)}</b>
              <pre>{picked.length ? orderText(program, picked, checkedAt) : t("Wähle mindestens ein Gerät aus, das online ist.", "Select at least one device that is online.")}</pre>
            </div>
            <button className="big" disabled={!picked.length || !program.trim() || checking} onClick={copyOrder}>
              {copied === "order" ? t("Kopiert", "Copied") : checking ? t("Wird geprüft …", "Checking …") : t("Text kopieren", "Copy text")}
            </button>
          </aside>}
        </div>
      </>)}
      {notice && <div className="notice" role="alert"><span>{notice}</span><button onClick={() => setNotice("")}>{t("Schliessen", "Close")}</button></div>}
      {textTo && <TextDialog device={textTo} onClose={() => setTextTo(null)} />}
      {importing && <ImportDialog ready={online.filter((d) => access[d.id] === "ready")} known={devices} onAdd={addDevices} onClose={() => setImporting(false)} />}
      {searching && <SearchDialog known={devices.map((d) => d.host)} onAdd={addDevices}
        onManual={() => { setSearching(false); setDialog("new"); }} onClose={() => setSearching(false)} />}
      {setup && <SetupDialog device={setup} onUser={(d) => { probed.current[d.id] = `${d.user}@${d.host}:${d.port}`; saveDevice(d); }}
        onReady={(id) => setReady(id, true)} onClose={() => setSetup(null)} />}
      {dialog && <DeviceDialog device={dialog === "new" ? null : dialog} onSave={saveDevice} onDelete={deleteDevice} onClose={() => setDialog(null)} />}
    </div>
  );
}
