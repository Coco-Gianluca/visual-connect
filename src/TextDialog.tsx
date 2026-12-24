import { useState, type FormEvent } from "react";
import { sendText, type Device } from "./api";
import Dialog from "./Dialog";
import { t } from "./i18n";

/** Schickt einen Text oder Link an die App auf einem anderen Computer. */
export default function TextDialog({ device, onClose }: { device: Device; onClose: () => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try { await sendText(device.id, text); setDone(true); setText(""); } catch (e) { setError(String(e)); }
    setBusy(false);
  }
  return (
    <Dialog title={t(`Text an ${device.name} schicken`, `Send text to ${device.name}`)} onClose={onClose}>
      <form onSubmit={submit}>
        <label>{t("Text oder Link", "Text or link")}
          <textarea rows={5} autoFocus value={text} onChange={(e) => { setText(e.target.value); setDone(false); }} placeholder={t("Hier einfügen", "Paste here")} />
        </label>
        <p className={error ? "warn" : "muted"} role="status">{error || (done ? t("Gesendet.", "Sent.") : t(`Er erscheint in Visual Connect auf ${device.name}, spätestens beim nächsten Öffnen.`, `It appears in Visual Connect on ${device.name}, at the latest when it is next opened.`))}</p>
        <div className="row"><button className="primary" disabled={busy || !text.trim()}>{busy ? t("Wird gesendet …", "Sending …") : t("Senden", "Send")}</button><button type="button" onClick={onClose}>{t("Schliessen", "Close")}</button></div>
      </form>
    </Dialog>
  );
}
