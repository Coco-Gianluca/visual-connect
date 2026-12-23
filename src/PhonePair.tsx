import { useEffect, useState } from "react";
import { phoneAnswer, phonePair, type PhoneInfo } from "./api";
import Dialog from "./Dialog";
import { t } from "./i18n";

function QrCode({ rows }: { rows: string[] }) {
  const n = rows.length + 8;
  const d = rows.flatMap((r, y) => [...r].map((c, x) => (c === "1" ? `M${x + 4} ${y + 4}h1v1h-1z` : ""))).join("");
  return <svg viewBox={`0 0 ${n} ${n}`} role="img" aria-label={t("QR-Code zum Verbinden", "QR code to connect")} shapeRendering="crispEdges"><rect width={n} height={n} fill="#fff" /><path d={d} fill="#14202b" /></svg>;
}

interface Props { info: PhoneInfo; onReload: () => void; onDone: (id: string) => void; onClose: () => void }

/** Zeigt den QR-Code. Meldet sich ein Handy, muss der Mensch es hier erlauben. */
export default function PhonePair({ info, onReload, onDone, onClose }: Props) {
  const [error, setError] = useState("");
  const [phone, setPhone] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const { pairing, phones } = info;
  const ask = pairing?.ask;

  const start = () => { setError(""); phonePair(true).then(onReload, (e) => setError(String(e))); };
  useEffect(() => {
    start();
    // Auch wenn keine Meldung ankommt, läuft die Zeit weiter.
    const timer = setInterval(onReload, 1000);
    return () => { clearInterval(timer); phonePair(false); };
  }, []);

  // Jede neue Anfrage beginnt ohne die Wahl von vorher.
  useEffect(() => { setPhone(null); setName(""); setError(""); }, [ask?.code]);

  const picked = phone ?? ask?.known ?? (phones.length ? "" : "new");
  const isNew = picked === "new";
  async function answer(allow: boolean) {
    setBusy(true);
    setError("");
    try {
      const id = await phoneAnswer(allow, isNew ? null : picked, name);
      if (id) onDone(id); else start();
    } catch (e) { setError(String(e)); }
    setBusy(false);
  }
  const folder = isNew ? name.trim() || "…" : phones.find((p) => p.id === picked)?.name;
  const left = pairing?.seconds ?? 0;

  return (
    <main className="pair-page">
      <div className="title"><h1>{t("Smartphone verbinden", "Connect a phone")}</h1><button onClick={onClose}>{t("Abbrechen", "Cancel")}</button></div>
      {error && !ask && <p className="warn" role="alert">{error}</p>}
      <div className="two">
        <section aria-label="QR-Code">
          <div className="qr">{pairing && left > 0 && <QrCode rows={pairing.code} />}</div>
          <b role="status">{left > 0 ? t(`Gilt noch ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")} Minuten und nur für ein Handy`, `Valid for ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")} minutes and one phone only`) : t("Der Code ist abgelaufen.", "The code has expired.")}</b>
          <button onClick={start}>{t("Neuen Code zeigen", "Show a new code")}</button>
        </section>
        <section className="steps" aria-label={t("So geht es", "How it works")}>
          <ol>
            <li><b>{t("Handy ins gleiche WLAN", "Phone on the same Wi-Fi")}</b><span>{t("iPhone und Android gehen beide. Du musst nichts installieren.", "iPhone and Android both work. You do not need to install anything.")}</span></li>
            <li><b>{t("Code mit der Kamera scannen", "Scan the code with the camera")}</b><span>{t("Tippe auf den Link, der auf dem Handy erscheint.", "Tap the link that appears on the phone.")}</span></li>
            <li><b>{t("Hier auf «Erlauben» klicken", "Click “Allow” here")}</b><span>{t("Erst danach kann das Handy etwas senden oder holen.", "Only then can the phone send or get anything.")}</span></li>
          </ol>
          <p>{t("Lädt die Seite auf dem Handy nicht? Vielleicht hat die Firewall dieses Computers gefragt oder blockiert. Erlaube Visual Connect dort für private Netzwerke.", "Does the page not load on the phone? The firewall of this computer may have asked or blocked it. Allow Visual Connect there for private networks.")}</p>
        </section>
      </div>
      {ask && (
        <Dialog title={t("Darf dieses Handy zugreifen?", "May this phone connect?")} onClose={() => { if (!busy) answer(false); }}>
          <form onSubmit={(e) => { e.preventDefault(); answer(true); }}>
          <p>{t(`Ein Handy (${ask.system || "unbekannt"}) möchte sich mit deinem Computer verbinden. Auf dem Handy muss dieselbe Zahl stehen:`, `A phone (${ask.system || "unknown"}) wants to connect to your computer. The phone must show the same number:`)}</p>
          <div className="code">{ask.code}</div>
          <b>{t("Welches Handy ist das?", "Which phone is this?")}</b>
          <div className="chips" role="group" aria-label={t("Welches Handy ist das?", "Which phone is this?")}>
            {phones.map((p) => <button type="button" key={p.id} aria-pressed={picked === p.id} onClick={() => setPhone(p.id)}>{p.name}</button>)}
            <button type="button" aria-pressed={isNew} onClick={() => setPhone("new")}>{t("Neues Handy", "New phone")}</button>
          </div>
          {isNew && <label>{t("Name für das neue Handy", "Name for the new phone")}<input autoFocus value={name} maxLength={40} onChange={(e) => setName(e.target.value)} placeholder={t("z. B. Fold6", "e.g. Fold6")} /></label>}
          {folder && <p className="muted" role="status">{isNew ? t("Neuer Ordner:", "New folder:") : t("Kommt in den bestehenden Ordner:", "Goes to the existing folder:")} <b>Downloads › Visual Connect Smartphone › {folder}</b></p>}
          <p className="muted">{t("Es kann dir Dateien und Texte schicken und holen, was du ihm bereitlegst. Deine anderen Ordner sieht es nicht.", "It can send you files and texts and get what you put out for it. It does not see your other folders.")}</p>
          {error && <p className="warn" role="alert">{error}</p>}
          <div className="row"><button className="primary" disabled={busy || !picked || (isNew && !name.trim())}>{t("Zahl stimmt, erlauben", "Number matches, allow")}</button><button type="button" disabled={busy} onClick={() => answer(false)}>{t("Ablehnen", "Decline")}</button></div>
          </form>
        </Dialog>
      )}
    </main>
  );
}
