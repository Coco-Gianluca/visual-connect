import { useEffect, useRef, useState } from "react";
import { phoneAnswer, phonePair, type PhoneInfo } from "./api";
import Dialog from "./Dialog";
import { t } from "./i18n";

function QrCode({ rows }: { rows: string[] }) {
  const n = rows.length + 8;
  const d = rows.flatMap((r, y) => [...r].map((c, x) => (c === "1" ? `M${x + 4} ${y + 4}h1v1h-1z` : ""))).join("");
  return <svg viewBox={`0 0 ${n} ${n}`} role="img" aria-label={t("QR-Code zum Verbinden", "QR code to connect")} shapeRendering="crispEdges"><rect width={n} height={n} fill="#fff" /><path d={d} fill="#14202b" /></svg>;
}

/** Apple oder Android? Ein iPad gibt sich manchmal als iPhone aus, darum wird das nicht unterschieden. */
const maker = (system: string) => (system.startsWith("iP") ? "Apple" : system);

interface Props { info: PhoneInfo; onReload: () => void; onDone: (id: string) => void; onClose: () => void }

/** Zeigt den QR-Code. Meldet sich ein Gerät, muss der Mensch es hier erlauben. */
export default function PhonePair({ info, onReload, onDone, onClose }: Props) {
  const [error, setError] = useState("");
  const [old, setOld] = useState(false);
  const [phone, setPhone] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [declined, setDeclined] = useState(false);
  const open = useRef(true);
  const { pairing, phones } = info;
  const ask = pairing?.ask;

  const start = () => { setError(""); phonePair(true).then(onReload, (e) => setError(String(e))); };
  useEffect(() => {
    open.current = true;
    start();
    // Auch wenn keine Meldung ankommt, läuft die Zeit weiter.
    const timer = setInterval(onReload, 1000);
    return () => { open.current = false; clearInterval(timer); phonePair(false); };
  }, []);

  // Jede neue Anfrage beginnt ohne die Wahl von vorher.
  useEffect(() => { setOld(false); setPhone(""); setName(""); setError(""); }, [ask?.code]);

  // Bringt das Gerät seine Kennung mit, steht fest, welches es ist.
  const known = phones.find((p) => p.id === ask?.known);
  // Ein iPad kann kein Android-Gerät sein. Bei älteren Einträgen ist das System noch nicht bekannt.
  const others = phones.filter((p) => !p.system || maker(p.system) === maker(ask?.system ?? ""));
  const hidden = phones.length - others.length;
  const picked = known ?? (old ? others.find((p) => p.id === phone) ?? (others.length === 1 ? others[0] : undefined) : undefined);
  const isNew = !known && !old;
  async function answer(allow: boolean) {
    setBusy(true);
    setError("");
    try {
      const id = await phoneAnswer(allow, picked?.id ?? null, name);
      if (id) onDone(id);
      // Das abgelehnte Gerät soll es noch erfahren, bevor ein neuer Code gilt.
      else { setDeclined(true); setTimeout(() => { setDeclined(false); if (open.current) start(); }, 2500); }
    } catch (e) { setError(String(e)); }
    setBusy(false);
  }
  const folder = isNew ? name.trim() || "…" : picked?.name;
  const who = ask?.system === "iPad" ? t("Ein iPad", "An iPad") : ask?.system === "iPhone" ? t("Ein iPhone", "An iPhone") : ask?.system === "Android" ? t("Ein Android-Gerät", "An Android device") : t("Ein Gerät", "A device");
  const left = pairing?.seconds ?? 0;

  return (
    <main className="pair-page">
      <div className="title"><h1>{t("Mobilgerät verbinden", "Connect a mobile device")}</h1><button onClick={onClose}>{t("Abbrechen", "Cancel")}</button></div>
      {error && !ask && <p className="warn" role="alert">{error}</p>}
      <div className="two">
        <section aria-label="QR-Code">
          <div className="qr">{pairing && left > 0 && <QrCode rows={pairing.code} />}</div>
          <b role="status">{declined ? t("Abgelehnt. Gleich erscheint ein neuer Code.", "Declined. A new code appears shortly.") : left > 0 ? t(`Gilt noch ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")} Minuten und nur für ein Gerät`, `Valid for ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")} minutes and one device only`) : t("Der Code ist abgelaufen.", "The code has expired.")}</b>
          <button onClick={start}>{t("Neuen Code zeigen", "Show a new code")}</button>
        </section>
        <section className="steps" aria-label={t("So geht es", "How it works")}>
          <ol>
            <li><b>{t("Gerät ins gleiche WLAN", "Device on the same Wi-Fi")}</b><span>{t("iPhone, iPad und Android gehen alle. Du musst nichts installieren.", "iPhone, iPad and Android all work. You do not need to install anything.")}</span></li>
            <li><b>{t("Code mit der Kamera scannen", "Scan the code with the camera")}</b><span>{t("Tippe auf den Link, der auf dem Gerät erscheint.", "Tap the link that appears on the device.")}</span></li>
            <li><b>{t("Hier auf «Erlauben» klicken", "Click “Allow” here")}</b><span>{t("Erst danach kann das Gerät etwas senden oder holen.", "Only then can the device send or get anything.")}</span></li>
          </ol>
          <p>{t("Lädt die Seite auf dem Gerät nicht? Vielleicht hat die Firewall dieses Computers gefragt oder blockiert. Erlaube Visual Connect dort für private Netzwerke.", "Does the page not load on the device? The firewall of this computer may have asked or blocked it. Allow Visual Connect there for private networks.")}</p>
        </section>
      </div>
      {ask && (
        <Dialog key={ask.code} title={known ? t(`Das ist dein ${known.name}`, `This is your ${known.name}`) : old ? t("Bekanntes Gerät wiederfinden", "Find a known device") : t("Neues Mobilgerät", "New mobile device")} onClose={() => { if (!busy) answer(false); }}>
          <form onSubmit={(e) => { e.preventDefault(); answer(true); }}>
          <p>{t(`${known ? `Dein ${known.name}` : who} möchte sich mit deinem Computer verbinden. Auf dem Gerät muss dieselbe Zahl stehen:`, `${known ? `Your ${known.name}` : who} wants to connect to your computer. The device must show the same number:`)}</p>
          <div className="code">{ask.code}</div>
          {isNew && <label>{t("Wie soll es heissen?", "What should it be called?")}<input autoFocus value={name} maxLength={40} onChange={(e) => setName(e.target.value)} placeholder={ask.system === "Android" ? t("z. B. Fold6", "e.g. Fold6") : ask.system === "iPhone" ? t("z. B. iPhone", "e.g. iPhone") : t("z. B. iPad", "e.g. iPad")} /></label>}
          {old && !known && <>
            <b>{t("Welches ist es?", "Which one is it?")}</b>
            <div className="chips" role="group" aria-label={t("Welches ist es?", "Which one is it?")}>
              {others.map((p) => <button type="button" key={p.id} aria-pressed={picked?.id === p.id} onClick={() => setPhone(p.id)}>{p.name}</button>)}
            </div>
            {hidden > 0 && <p className="muted">{t("Du siehst nur Geräte, die dazu passen.", "You only see devices that match.")}</p>}
          </>}
          {folder && <p className="muted" role="status">{isNew ? t("Neuer Ordner:", "New folder:") : t("Kommt in den bestehenden Ordner:", "Goes to the existing folder:")} <b>Downloads › Visual Connect Mobile › {folder}</b></p>}
          {!known && others.length > 0 && <div><button type="button" className="link" onClick={() => { setOld(!old); setError(""); }}>{old ? t("Doch ein neues Gerät", "It is a new device after all") : t("Dieses Gerät war schon einmal verbunden", "This device was connected before")}</button></div>}
          <p className="muted">{t("Es kann dir Dateien und Texte schicken und holen, was du ihm bereitlegst. Deine anderen Ordner sieht es nicht.", "It can send you files and texts and get what you put out for it. It does not see your other folders.")}</p>
          {error && <p className="warn" role="alert">{error}</p>}
          <div className="row"><button className="primary" disabled={busy || (isNew ? !name.trim() : !picked)}>{t("Zahl stimmt, erlauben", "Number matches, allow")}</button><button type="button" disabled={busy} onClick={() => answer(false)}>{t("Ablehnen", "Decline")}</button></div>
          </form>
        </Dialog>
      )}
    </main>
  );
}
