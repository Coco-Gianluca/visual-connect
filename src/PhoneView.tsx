import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { copy, openLink, phoneForget, phoneOffer, phoneOpen, phoneRemove, type Phone } from "./api";
import { isLink, size, t, when } from "./i18n";

interface Props { phone: Phone; dropping: boolean; onReload: () => void; onError: (text: string) => void; onPair: () => void; onBack: () => void }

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

  return (
    <main className="phone-page">
      <div className="title">
        <div><h1>{p.name}</h1><p role="status">{p.connected ? t("Verbunden im WLAN", "Connected on Wi-Fi") : t("Nicht verbunden. Öffne die Seite auf dem Handy nochmals oder scanne einen neuen Code.", "Not connected. Open the page on the phone again or scan a new code.")}</p></div>
        <div className="row">
          <button onClick={onBack}>{t("Zurück", "Back")}</button>
          {!p.connected && <button onClick={onPair}>{t("QR-Code zeigen", "Show QR code")}</button>}
          <button className={sure ? "danger first" : ""} onClick={() => { if (!sure) return setSure(true); run(phoneRemove(p.id)).then(onBack); }}>{sure ? t("Wirklich entfernen?", "Really remove?") : t("Handy entfernen", "Remove phone")}</button>
        </div>
      </div>
      <div className="two">
        <section className="give">
          <h2>{t("Ans Handy schicken", "Send to the phone")}</h2>
          <div className={dropping ? "drop over" : "drop"}><b>{t("Dateien hierher ziehen", "Drag files here")}</b><button className="big" onClick={choose}>{t("Dateien auswählen", "Choose files")}</button></div>
          <label>{t("Text oder Link", "Text or link")}<textarea rows={3} value={text} onChange={(e) => setText(e.target.value)} placeholder={t("Hier einfügen", "Paste here")} /></label>
          <button className="big" disabled={!text.trim()} onClick={() => phoneOffer(p.id, [], text).then(() => { setText(""); onReload(); }, (e) => onError(String(e)))}>{t("Text senden", "Send text")}</button>
          {p.items.length > 0 && <ul>{p.items.map((i) => (
            <li key={i.id}><div><b>{i.text ?? i.name}</b><small>{i.text ? "" : `${size(i.size)}, `}{i.taken ? t("abgeholt", "collected") : t("liegt auf dem Handy bereit", "ready on the phone")}</small></div>
              <button className="link" onClick={() => run(phoneForget(i.id))}>{t("Weg", "Remove")}</button></li>
          ))}</ul>}
        </section>
        <section className="got">
          <h2>{t("Vom Handy angekommen", "Received from the phone")}</h2>
          <ul>
            {p.uploads.map((u) => <li key={u.name + u.size}><div><b>{u.name}</b><progress aria-label={u.name} max={u.size || 1} value={u.done} /><small>{t(`${size(u.done)} von ${size(u.size)}`, `${size(u.done)} of ${size(u.size)}`)}</small></div></li>)}
            {p.received.map((r) => (
              <li key={r.id}><div><b>{r.text ?? r.name}</b><small>{r.text ? "" : `${size(r.size)}, `}{when(r.time)}</small></div>
                <span className="row tight">
                  {r.text === null ? <button className="link" onClick={() => run(phoneOpen(p.id, r.id))}>{t("Öffnen", "Open")}</button> : <>
                    {isLink(r.text) && <button className="link" onClick={() => run(openLink(r.text!.trim()))}>{t("Öffnen", "Open")}</button>}
                    <button className="link" onClick={() => copyText(r.id, r.text!)}>{copied === r.id ? t("Kopiert", "Copied") : t("Kopieren", "Copy")}</button>
                  </>}
                  <button className="link" title={t("Nur aus dieser Liste, die Datei bleibt", "Only from this list, the file stays")} onClick={() => run(phoneForget(r.id))}>{t("Weg", "Remove")}</button>
                </span></li>
            ))}
          </ul>
          {!p.received.length && !p.uploads.length && <p className="muted">{t("Noch nichts angekommen.", "Nothing received yet.")}</p>}
          <div className="place"><div><b>{t("Dateien landen hier", "Files are saved here")}</b><small>{p.folder}</small></div><button onClick={() => run(phoneOpen(p.id, null))}>{t("Ordner öffnen", "Open folder")}</button></div>
        </section>
      </div>
    </main>
  );
}
