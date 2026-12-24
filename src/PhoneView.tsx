import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { copy, openLink, phoneClear, phoneForget, phoneOffer, phoneOpen, phoneRemove, type Phone } from "./api";
import { isLink, size, t, when } from "./i18n";

interface Props { phone: Phone; dropping: boolean; onReload: () => void; onError: (text: string) => void; onPair: () => void; onBack: () => void }

/** Leert eine Liste erst beim zweiten Klick: Texte gibt es nur dort. */
function Clear({ onClear }: { onClear: () => void }) {
  const [sure, setSure] = useState(false);
  return <button className="link" onBlur={() => setSure(false)} onClick={() => { if (sure) onClear(); setSure(!sure); }}
    title={t("Dateien bleiben erhalten, Texte und Links sind danach weg", "Files are kept, texts and links are gone afterwards")}>{sure ? t("Wirklich leeren?", "Really clear?") : t("Liste leeren", "Clear list")}</button>;
}

export default function PhoneView({ phone: p, dropping, onReload, onError, onPair, onBack }: Props) {
  const [text, setText] = useState("");
  const [sure, setSure] = useState(false);
  const [copied, setCopied] = useState("");
  const run = (job: Promise<unknown>) => job.then(onReload, (e) => onError(String(e)));

  async function choose() {
    const paths = await open({ multiple: true });
    if (paths?.length) run(phoneOffer(p.id, paths, null));
  }
  const copyText = (id: string, value: string) => copy(value).then(() => { setCopied(id); setTimeout(() => setCopied(""), 1800); }, (e) => onError(String(e)));
  const remove = (id: string, isText: boolean) => (
    <button className="link" title={isText ? t("Der Text ist danach gelöscht", "The text is deleted afterwards") : t("Nur aus dieser Liste, die Datei bleibt", "Only from this list, the file stays")}
      onClick={() => run(phoneForget(id))}>{t("Entfernen", "Remove")}</button>
  );

  return (
    <main className="phone-page">
      <div className="title">
        <div><h1>{p.name}</h1><p role="status">{p.connected ? t("Verbunden im WLAN", "Connected on Wi-Fi") : t("Nicht verbunden. Öffne die Seite auf dem Gerät nochmals oder scanne einen neuen Code.", "Not connected. Open the page on the device again or scan a new code.")}</p></div>
        <div className="row">
          <button onClick={onBack}>{t("Zurück", "Back")}</button>
          {!p.connected && <button onClick={onPair}>{t("QR-Code zeigen", "Show QR code")}</button>}
          <button className={sure ? "danger first" : ""} onClick={() => { if (!sure) return setSure(true); run(phoneRemove(p.id)).then(onBack); }}>{sure ? t("Wirklich entfernen?", "Really remove?") : t("Gerät entfernen", "Remove device")}</button>
        </div>
      </div>
      <div className="two">
        <section className="give">
          <h2>{t(`An ${p.name} schicken`, `Send to ${p.name}`)}</h2>
          <div className={dropping ? "drop over" : "drop"}><b>{t("Dateien hierher ziehen", "Drag files here")}</b><button className="big" onClick={choose}>{t("Dateien auswählen", "Choose files")}</button></div>
          <label>{t("Text oder Link", "Text or link")}<textarea rows={2} value={text} onChange={(e) => setText(e.target.value)} placeholder={t("Hier einfügen", "Paste here")} /></label>
          <button className="big" disabled={!text.trim()} onClick={() => phoneOffer(p.id, [], text).then(() => { setText(""); onReload(); }, (e) => onError(String(e)))}>{t("Text senden", "Send text")}</button>
          <div className="top"><h3>{t("Gesendet", "Sent")} ({p.items.length})</h3>{p.items.length > 0 && <Clear onClear={() => run(phoneClear(p.id, false))} />}</div>
          <ul tabIndex={0} aria-label={t("Gesendet", "Sent")}>{p.items.map((i) => (
            <li key={i.id}><div><b title={i.text ?? i.name}>{i.text ?? i.name}</b><small>{i.text !== null ? "" : `${size(i.size)}, `}{i.taken ? t("abgeholt", "collected") : t("liegt auf dem Gerät bereit", "ready on the device")}</small></div>
              {remove(i.id, i.text !== null)}</li>
          ))}</ul>
        </section>
        <section className="got">
          <div className="top"><h2>{t(`Von ${p.name} angekommen`, `Received from ${p.name}`)} ({p.received.length})</h2>{p.received.length > 0 && <Clear onClear={() => run(phoneClear(p.id, true))} />}</div>
          <ul tabIndex={0} aria-label={t("Angekommen", "Received")}>
            {p.uploads.map((u) => <li key={u.name + u.size}><div><b title={u.name}>{u.name}</b><progress aria-label={u.name} max={u.size || 1} value={u.done} /><small>{t(`${size(u.done)} von ${size(u.size)}`, `${size(u.done)} of ${size(u.size)}`)}</small></div></li>)}
            {p.received.map((r) => (
              <li key={r.id}><div><b title={r.text ?? r.name}>{r.text ?? r.name}</b><small>{r.text !== null ? "" : `${size(r.size)}, `}{when(r.time)}</small></div>
                {r.text === null ? <button className="link" onClick={() => run(phoneOpen(p.id, r.id))}>{t("Öffnen", "Open")}</button> : <>
                  {isLink(r.text) && <button className="link" onClick={() => run(openLink(r.text!.trim()))}>{t("Öffnen", "Open")}</button>}
                  <button className="link" onClick={() => copyText(r.id, r.text!)}>{copied === r.id ? t("Kopiert", "Copied") : t("Kopieren", "Copy")}</button>
                </>}
                {remove(r.id, r.text !== null)}</li>
            ))}
            {!p.received.length && !p.uploads.length && <li className="muted">{t("Noch nichts angekommen.", "Nothing received yet.")}</li>}
          </ul>
          <div className="place"><div><b>{t("Dateien landen hier", "Files are saved here")}</b><small>{p.folder}</small></div><button onClick={() => run(phoneOpen(p.id, null))}>{t("Ordner öffnen", "Open folder")}</button></div>
        </section>
      </div>
    </main>
  );
}
