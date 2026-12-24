import { StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/instrument-sans";
import "./phone.css";
import { isLink, setEnglish, size, systemIsEnglish, t, when } from "../i18n";
import { ask, Channel, Failed, fromText, randomText, Refused, type Keys } from "./channel";

setEnglish(systemIsEnglish());
document.documentElement.lang = t("de", "en");

/** Im privaten Modus kann der Speicher fehlen. Dann gilt die Verbindung, bis die Seite zu ist. */
const store = {
  get(k: string) { try { return localStorage.getItem(k) ?? ""; } catch { return ""; } },
  set(k: string, v: string) { try { localStorage.setItem(k, v); } catch { /* ohne Speicher */ } },
  drop(k: string) { try { localStorage.removeItem(k); } catch { /* ohne Speicher */ } },
};
// Ein iPad gibt sich als Mac aus, hat aber einen Bildschirm zum Berühren.
const ua = navigator.userAgent;
const system = /iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 0) ? "iPad" : /iPhone|iPod/.test(ua) ? "iPhone" : /Android/.test(ua) ? "Android" : "Browser";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

// Der Schlüssel aus dem QR-Code soll nicht in der Adresszeile und im Verlauf bleiben.
const secret = location.hash.slice(1);
if (secret) history.replaceState(null, "", location.pathname);
const client = randomText(16);
// Wird ein neuer Code im gleichen Tab geöffnet, lädt der Browser die Seite nicht von selbst neu.
window.addEventListener("hashchange", () => { if (location.hash.length > 1) location.reload(); });

type Stage = "start" | "waiting" | "ready" | "denied" | "used" | "old" | "scan" | "removed" | "away";

function useConnection() {
  const [stage, setStage] = useState<Stage>("start");
  const [code, setCode] = useState("");
  const [channel, setChannel] = useState<Channel | null>(null);
  const started = useRef(false);

  async function enter(id: string, key: string) {
    const c = new Channel({ id: fromText(id), key: fromText(key) }, system);
    for (;;) {
      try { await c.open(); break; } catch (e) {
        if (e instanceof Refused) { store.drop("phone"); return setStage("removed"); }
        setStage("away");
        await wait(3000);
      }
    }
    setChannel(c);
    setStage("ready");
  }
  function saved(): [string, string] | null {
    const [id, key] = store.get("phone").split(" ");
    return id && key ? [id, key] : null;
  }
  async function pair(raw: Uint8Array) {
    const keys: Keys = { id: raw.slice(0, 16), key: raw.slice(16) };
    for (;;) {
      try {
        const { head } = await ask(keys, { client, system, phone: saved()?.[0] });
        if (head.state === "ok") { store.set("phone", `${head.id} ${head.key}`); return enter(head.id, head.key); }
        if (head.state === "waiting") { setCode(head.code); setStage("waiting"); }
        else return setStage(head.state);
      } catch (e) {
        // Der Code ist nicht mehr gültig. Vielleicht kennt der Computer dieses Gerät schon.
        if (e instanceof Refused) { const s = saved(); return s ? enter(...s) : setStage("old"); }
        setStage("away");
      }
      await wait(1200);
    }
  }
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    let raw: Uint8Array | null = null;
    try { raw = secret ? fromText(secret) : null; } catch { /* kein gültiger Code */ }
    const s = saved();
    if (raw?.length === 48) pair(raw);
    else if (s) enter(...s);
    else setStage("scan");
  }, []);
  return { stage, code, channel };
}

const image = (d: string) => <svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>;

function App() {
  const { stage, code, channel } = useConnection();
  if (stage === "ready" && channel) return <Home channel={channel} />;
  const text: Record<string, [string, string]> = {
    start: [t("Verbindung wird aufgebaut …", "Connecting …"), ""],
    waiting: [t("Stimmt die Zahl?", "Does the number match?"), t("Auf dem Computer muss dieselbe Zahl stehen. Klicke dort auf «Zahl stimmt, erlauben».", "The computer must show the same number. Click “Number matches, allow” there.")],
    denied: [t("Am Computer abgelehnt", "Declined on the computer"), t("Zeige dort einen neuen Code, wenn du es nochmals versuchen willst.", "Show a new code there if you want to try again.")],
    used: [t("Dieser Code wurde schon benutzt", "This code has already been used"), t("Klicke am Computer auf «Neuen Code zeigen» und scanne ihn.", "Click “Show a new code” on the computer and scan it.")],
    old: [t("Dieser Code gilt nicht mehr", "This code is no longer valid"), t("Klicke am Computer auf «Neuen Code zeigen» und scanne ihn.", "Click “Show a new code” on the computer and scan it.")],
    scan: [t("Scanne den QR-Code", "Scan the QR code"), t("Klicke am Computer in Visual Connect auf «Mobilgerät verbinden».", "Click “Connect a mobile device” in Visual Connect on the computer.")],
    removed: [t("Dieses Gerät hat keinen Zugriff mehr", "This device no longer has access"), t("Klicke am Computer auf «Mobilgerät verbinden» und scanne den neuen Code.", "Click “Connect a mobile device” on the computer and scan the new code.")],
    away: [t("Der Computer antwortet nicht", "The computer does not answer"), t("Ist er eingeschaltet, läuft Visual Connect, und ist dieses Gerät im gleichen WLAN? Es wird weiter versucht.", "Is it switched on, is Visual Connect running, and is this device on the same Wi-Fi? Still trying.")],
  };
  const [title, hint] = text[stage] ?? text.start;
  return <main className="center" role="status"><h1>{title}</h1>{stage === "waiting" && <div className="code">{code}</div>}{hint && <p>{hint}</p>}</main>;
}

/** Ein Eintrag unter «Zuletzt gesendet». Die Datei selbst kennt der Browser nach dem Neuladen nicht mehr. */
interface Sent { id: string; name: string; text?: string; size: number; time: number; done: number; state: "waiting" | "sending" | "done" | "failed" | "lost"; note: string }
interface Job { id: string; file: File }

const MAX_SENT = 100;
function loadSent(): Sent[] {
  try {
    const list = JSON.parse(store.get("sent") || "[]") as Sent[];
    return list.map((s) => (s.state === "waiting" || s.state === "sending" ? { ...s, state: "lost", note: "" } : s));
  } catch { return []; }
}
function saveSent(list: Sent[]) {
  // Ist der Speicher voll, zuerst auf die ältesten Einträge verzichten.
  for (let n = MAX_SENT; n > 0; n = Math.floor(n / 2)) {
    try { localStorage.setItem("sent", JSON.stringify(list.slice(0, n))); return; } catch { /* mit weniger nochmals */ }
  }
}
interface Item { id: string; name: string; size: number; text: string | null; taken: boolean }

function Home({ channel }: { channel: Channel }) {
  const [tab, setTab] = useState<"send" | "got">("send");
  const [uploads, setUploads] = useState<Sent[]>(loadSent);
  const [items, setItems] = useState<Item[]>([]);
  const [away, setAway] = useState(false);
  const [removed, setRemoved] = useState(false);
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const [sure, setSure] = useState(false);
  const queue = useRef<Job[]>([]);
  const working = useRef(false);

  // Nicht bei jedem Stück speichern, nur wenn sich ein Eintrag wirklich ändert.
  const key = uploads.map((u) => u.id + u.state).join();
  useEffect(() => { saveSent(uploads); }, [key]);

  useEffect(() => {
    let live = true;
    (async () => {
      while (live) {
        // Im Hintergrund halten Handys die Seite ohnehin an.
        if (!document.hidden) {
          try { const { head } = await channel.call({ op: "list" }); setItems(head.items); setAway(false); } catch (e) {
            if (e instanceof Refused) { store.drop("phone"); setRemoved(true); return; }
            setAway(true);
          }
        }
        await wait(3000);
      }
    })();
    return () => { live = false; };
  }, [channel]);

  const change = (id: string, part: Partial<Sent>) => setUploads((l) => l.map((u) => (u.id === id ? { ...u, ...part } : u)));

  async function sendFile(u: Job) {
    const { file } = u;
    for (;;) {
      try {
        const start = (await channel.call({ op: "start", name: file.name, size: file.size, modified: file.lastModified })).head;
        let offset: number = start.offset;
        for (;;) {
          const part = new Uint8Array(await file.slice(offset, offset + channel.chunk).arrayBuffer());
          const { head } = await channel.call({ op: "chunk", upload: start.upload, offset }, part);
          offset = head.offset;
          change(u.id, { done: offset, state: "sending", note: "" });
          if (head.name) return change(u.id, { state: "done", done: file.size, time: Date.now() });
        }
      } catch (e) {
        if (e instanceof Failed || e instanceof Refused) return change(u.id, { state: "failed", note: e.message || t("Kein Zugriff mehr", "No access any more") });
        // Die Datei wurde auf dem Handy gelöscht oder geändert.
        if (e instanceof DOMException && e.name !== "AbortError") return change(u.id, { state: "failed", note: t("Die Datei lässt sich nicht lesen", "The file cannot be read") });
        change(u.id, { note: t("Unterbrochen, es geht gleich weiter …", "Interrupted, continuing shortly …") });
        await wait(3000);
      }
    }
  }
  async function add(files: FileList | null) {
    const jobs = [...(files ?? [])].map((file): Job => ({ id: randomText(9), file }));
    const fresh = jobs.map(({ id, file }): Sent => ({ id, name: file.name, size: file.size, time: Date.now(), done: 0, state: "waiting", note: "" }));
    // Wird eine unterbrochene Datei nochmals gewählt, ersetzt sie ihren alten Eintrag.
    setUploads((l) => [...fresh, ...l.filter((u) => !((u.state === "lost" || u.state === "failed") && fresh.some((f) => f.name === u.name && f.size === u.size)))].slice(0, MAX_SENT));
    queue.current.push(...jobs);
    if (working.current) return;
    working.current = true;
    for (let u; (u = queue.current.shift()); ) await sendFile(u);
    working.current = false;
  }
  async function sendText() {
    setNote("");
    try { 
      await channel.call({ op: "text", text });
      setUploads((l) => [{ id: randomText(9), name: "", text, size: 0, time: Date.now(), done: 0, state: "done", note: "" } as Sent, ...l].slice(0, MAX_SENT));
      setText("");
      setNote(t("Gesendet", "Sent"));
    } catch (e) {
      setNote(e instanceof Failed ? e.message : t("Das hat nicht geklappt. Bitte nochmals.", "That did not work. Please try again."));
    }
  }

  /** Nimmt etwas aus der Liste. Was auf dem Gerät schon gespeichert ist, bleibt. */
  async function forget(item?: string) {
    setItems((l) => l.filter((i) => (item ? i.id !== item : !i.taken)));
    await channel.call({ op: "forget", item }).catch(() => {});
  }

  if (removed) return <main className="center"><h1>{t("Dieses Gerät hat keinen Zugriff mehr", "This device no longer has access")}</h1><p>{t("Klicke am Computer auf «Mobilgerät verbinden» und scanne den neuen Code.", "Click “Connect a mobile device” on the computer and scan the new code.")}</p></main>;
  const open = items.filter((i) => !i.taken).length;
  const busy = uploads.some((u) => u.state === "sending" || u.state === "waiting");
  const pick = (accept: string | undefined, d: string, title: string, hint: string) => (
    <label className="pick"><input type="file" multiple accept={accept} onChange={(e) => { add(e.target.files); e.target.value = ""; }} />{image(d)}<span><b>{title}</b><small>{hint}</small></span></label>
  );
  return <>
    <header><small>{away ? t("Keine Antwort, es wird weiter versucht", "No answer, still trying") : t("Verbunden mit", "Connected to")}</small><strong>{channel.computer}</strong></header>
    <main hidden={tab !== "send"}>
      {pick("image/*,video/*", "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM4 19l6-5 4 3 3-3 4 4M9 8a2 2 0 1 0 0 4 2 2 0 0 0 0-4z", t("Fotos und Videos", "Photos and videos"), t("Auch GIFs, mehrere auf einmal", "GIFs too, several at once"))}
      {pick(undefined, "M6 3h8l5 5v13H6zM14 3v5h5", t("Dateien", "Files"), t("PDF und alles andere", "PDF and everything else"))}
      <label className="text">{t("Text oder Link", "Text or link")}<textarea rows={3} value={text} placeholder={t("Hier einfügen", "Paste here")} onChange={(e) => { setText(e.target.value); setNote(""); }} /></label>
      <button className="primary" disabled={!text.trim()} onClick={sendText}>{t("Text senden", "Send text")}</button>
      <p className="note" role="status">{note}</p>
      {uploads.length > 0 && <section>
        <div className="line"><h2>{t("Zuletzt gesendet", "Recently sent")}</h2><button className="plain" disabled={busy} onBlur={() => setSure(false)} onClick={() => { if (sure) setUploads([]); setSure(!sure); }}>{sure ? t("Wirklich leeren?", "Really clear?") : t("Liste leeren", "Clear list")}</button></div>
        {busy && <p className="note">{t("Lass das Gerät an und diese Seite offen.", "Keep the device on and this page open.")}</p>}
        <ul>{uploads.map((u) => (
          <li key={u.id} className={u.text === undefined ? "ready" : "ready words"}><div><b>{u.text ?? u.name}</b>
            {u.state === "sending" && <progress aria-label={u.name} max={u.size || 1} value={u.done} />}
            <small role="status">{u.note || (u.state === "lost" ? t("Nicht fertig, bitte nochmals senden", "Not finished, please send again") : u.state === "waiting" ? t("Wartet", "Waiting")
              : u.state === "sending" ? t(`${u.size ? Math.floor((u.done / u.size) * 100) : 0} % von ${size(u.size)}`, `${u.size ? Math.floor((u.done / u.size) * 100) : 0}% of ${size(u.size)}`)
              : u.state === "failed" ? t("Fehler", "Failed") : `${u.text === undefined ? `${size(u.size)}, ` : ""}${t("angekommen", "arrived")} ${when(u.time)}`)}</small></div>
            {u.text !== undefined && <TextButtons text={u.text} />}
            {u.state !== "sending" && u.state !== "waiting" && <button onClick={() => setUploads((l) => l.filter((x) => x.id !== u.id))}>{t("Entfernen", "Remove")}</button>}</li>
        ))}</ul></section>}
    </main>
    <main hidden={tab !== "got"}>
      <h1>{t("Für dich bereit", "Ready for you")}</h1>
      {items.length ? <>
        <ul>{items.map((i) => <Ready key={i.id} item={i} channel={channel} onRemove={() => forget(i.id)} />)}</ul>
        {items.some((i) => i.taken) && <button className="wide" onClick={() => forget()}>{t("Alle abgeholten entfernen", "Remove all collected")}</button>}
      </> : <p>{t("Im Moment liegt nichts bereit. Wähle am Computer dieses Gerät aus und schicke etwas.", "Nothing here right now. Select this device on the computer and send something.")}</p>}
      <p className="hint">{t("Lass diese Seite offen, dann erscheint Neues von selbst.", "Keep this page open and new things appear by themselves.")}</p>
    </main>
    <nav aria-label={t("Ansichten", "Views")}>
      <button aria-pressed={tab === "send"} onClick={() => setTab("send")}>{t("Senden", "Send")}</button>
      <button aria-pressed={tab === "got"} onClick={() => setTab("got")}>{t("Angekommen", "Received")}{open > 0 && ` (${open})`}</button>
    </nav>
  </>;
}

const TYPES: Record<string, string> = { jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", gif: "image/gif", webp: "image/webp", heic: "image/heic", mp4: "video/mp4", mov: "video/quicktime", webm: "video/webm", mp3: "audio/mpeg", m4a: "audio/mp4", pdf: "application/pdf", txt: "text/plain", zip: "application/zip" };

function copyText(text: string) {
  // Die Zwischenablage gibt es nur auf https-Seiten, darum der alte Weg.
  const box = document.createElement("textarea");
  box.value = text;
  document.body.append(box);
  box.select();
  box.setSelectionRange(0, box.value.length);
  const ok = document.execCommand("copy");
  box.remove();
  return ok;
}

function TextButtons({ text, onUse }: { text: string; onUse?: () => void }) {
  const [label, setLabel] = useState("");
  return <>
    {isLink(text) && <a className="button" href={text.trim()} target="_blank" rel="noreferrer" onClick={onUse}>{t("Öffnen", "Open")}</a>}
    <button onClick={() => { setLabel(copyText(text) ? t("Kopiert", "Copied") : t("Text gedrückt halten", "Press and hold the text")); setTimeout(() => setLabel(""), 2000); onUse?.(); }}>{label || t("Kopieren", "Copy")}</button>
  </>;
}

function Ready({ item, channel, onRemove }: { item: Item; channel: Channel; onRemove: () => void }) {
  const [percent, setPercent] = useState<number | null>(null);
  const [url, setUrl] = useState("");
  const [note, setNote] = useState("");
  useEffect(() => () => { if (url) URL.revokeObjectURL(url); }, [url]);
  const taken = () => { channel.call({ op: "taken", item: item.id }).catch(() => {}); };

  async function load() {
    setNote("");
    setPercent(0);
    const parts: BlobPart[] = [];
    let have = 0;
    try {
      for (;;) {
        const { head, body } = await channel.call({ op: "get", item: item.id, offset: have });
        // Als Blob kann der Browser die Stücke auslagern, statt alles im Arbeitsspeicher zu halten.
        parts.push(new Blob([body as BlobPart]));
        have += body.length;
        setPercent(head.size ? Math.floor((have / head.size) * 100) : 100);
        if (have >= head.size || !body.length) break;
      }
      const type = TYPES[item.name.split(".").pop()?.toLowerCase() ?? ""] ?? "application/octet-stream";
      setUrl(URL.createObjectURL(new Blob(parts, { type })));
      taken();
    } catch (e) { setNote(e instanceof Failed ? e.message : t("Unterbrochen. Bitte nochmals holen.", "Interrupted. Please get it again.")); }
    setPercent(null);
  }
  return (
    <li className={item.text === null ? "ready" : "ready words"}>
      <div><b>{item.text ?? item.name}</b><small role="status">{note || (percent !== null ? `${percent} %` : url ? t("Geladen. Tippe auf «Speichern».", "Loaded. Tap “Save”.") : item.text ? "" : size(item.size) + (item.taken ? t(", schon abgeholt", ", already collected") : ""))}</small></div>
      {item.text !== null ? <TextButtons text={item.text} onUse={taken} />
        : url ? <a className="button" href={url} download={item.name}>{t("Speichern", "Save")}</a>
        : <button disabled={percent !== null} onClick={load}>{t("Holen", "Get")}</button>}
      <button disabled={percent !== null} onClick={onRemove}>{t("Entfernen", "Remove")}</button>
    </li>
  );
}

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
