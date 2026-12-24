import { useState } from "react";
import { ownInfo, remoteDevices, type Device } from "./api";
import Dialog from "./Dialog";
import { t } from "./i18n";
import { fullAddress } from "./order";

interface Props { ready: Device[]; known: Device[]; onAdd: (d: Device[]) => void; onClose: () => void }

/** Übernimmt Geräte aus der Liste eines anderen Computers. */
export default function ImportDialog({ ready, known, onAdd, onClose }: Props) {
  const [from, setFrom] = useState<Device | null>(null);
  const [list, setList] = useState<Device[] | null>(null);
  const [off, setOff] = useState<string[]>([]);
  const [error, setError] = useState("");

  async function load(d: Device) {
    setFrom(d);
    setList(null);
    setError("");
    try {
      const [all, own] = await Promise.all([remoteDevices(d.id), ownInfo()]);
      const mine = [own.address, ...own.more, "127.0.0.1", "localhost"];
      setList(all.filter((x) => !mine.includes(x.host) && !known.some((k) => k.host.toLowerCase() === x.host.toLowerCase() && k.port === x.port)));
    } catch (e) { setError(String(e)); }
  }
  const picked = list?.filter((d) => !off.includes(d.id)) ?? [];
  return (
    <Dialog title={t("Geräteliste übernehmen", "Copy device list")} onClose={onClose}>
      {!ready.length ? <p>{t("Dafür muss mindestens ein Computer online sein, bei dem «Dateien bereit» steht.", "At least one computer that shows “Files ready” must be online for this.")}</p> : <>
        <p>{t("Von welchem Computer möchtest du die Geräte übernehmen?", "Which computer do you want to copy the devices from?")}</p>
        <div className="chips">{ready.map((d) => <button key={d.id} aria-pressed={from?.id === d.id} onClick={() => load(d)}><i aria-hidden="true" />{d.name}</button>)}</div>
      </>}
      {error && <p className="warn" role="alert">{error}</p>}
      {from && !list && !error && <p role="status">{t("Wird geladen …", "Loading …")}</p>}
      {list && (list.length ? <div>{list.map((d) => (
        <label className="check" key={d.id}>
          <input type="checkbox" checked={!off.includes(d.id)} onChange={() => setOff((o) => (o.includes(d.id) ? o.filter((x) => x !== d.id) : [...o, d.id]))} />
          <span><b>{d.name}</b><small>{fullAddress(d)}</small></span>
        </label>
      ))}</div> : <p>{t("Dort gibt es keine Geräte, die dir hier noch fehlen.", "There are no devices there that you are missing here.")}</p>)}
      <div className="row">
        {!!list?.length && <button className="primary" disabled={!picked.length} onClick={() => { onAdd(picked.map((d) => ({ ...d, id: crypto.randomUUID(), lastSeen: null }))); onClose(); }}>{t(`${picked.length} übernehmen`, `Copy ${picked.length}`)}</button>}
        <button onClick={onClose}>{t("Schliessen", "Close")}</button>
      </div>
    </Dialog>
  );
}
