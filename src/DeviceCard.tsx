import { useState } from "react";
import type { Device } from "./api";
import { fullAddress } from "./order";

export type Access = "checking" | "ready" | "missing";
interface Props {
  device: Device; access: Access; allowed: boolean; ownSsh: boolean; selected: boolean; copied: boolean;
  onCopy: () => void; onEdit: () => void; onSetup: () => void; onFiles: () => void; onSelect: () => void;
  onAllow: (allow: boolean) => Promise<boolean>;
}

export default function DeviceCard({ device: d, access, allowed, ownSsh, selected, copied, onCopy, onEdit, onSetup, onFiles, onSelect, onAllow }: Props) {
  const [ask, setAsk] = useState(false);
  const [busy, setBusy] = useState(false);

  async function change() {
    setBusy(true);
    await onAllow(!allowed);
    setBusy(false);
    setAsk(false);
  }

  return (
    <article className={selected ? "on" : ""}>
      <div className="top">
        <div><h2>{d.name}</h2><span className="muted">{d.os || "System unbekannt"}</span></div>
        <span className="online"><i aria-hidden="true" />Online</span>
      </div>
      <button className="address" onClick={onCopy}><span>{fullAddress(d)}</span><em>{copied ? "Kopiert" : "Kopieren"}</em></button>

      {access === "missing" ? (
        <div className="ask">
          <div><b>Für Dateien fehlt noch der Zugriff.</b> {isWindows(d) ? "Du bestätigst ihn einmal auf dem anderen Computer." : "Dafür gibst du einmal das Passwort ein."}</div>
          <div className="row"><button className="primary" onClick={onSetup}>Zugriff einrichten</button></div>
        </div>
      ) : (
        <div className="part top">
          <b>{access === "ready" ? "Dateien bereit" : "Zugriff wird geprüft …"}</b>
          {access === "ready" && <button className="link" onClick={onFiles}>Dateien öffnen</button>}
        </div>
      )}

      {(access === "ready" || allowed) && (
        <div className="part">
          <label className="check">
            <input type="checkbox" checked={ask ? !allowed : allowed} disabled={busy} onChange={() => setAsk(!ask)} />
            <span>Darf auf diesen Computer zugreifen<small>{allowed ? ownSsh ? "Erlaubt" : "Erlaubt, aber SSH ist hier ausgeschaltet" : "Nicht erlaubt"}</small></span>
          </label>
          {ask && <div className="ask">
            <div>{allowed
              ? <><b>Zugriff wieder entziehen?</b> {d.name} kann sich danach nicht mehr neu mit diesem Schlüssel verbinden.</>
              : <><b>{d.name} den Zugriff erlauben?</b> Das Konto «{d.user}» auf {d.name} kann dann alle deine Dateien auf diesem Computer lesen und ändern.</>}</div>
            <div className="row">
              <button className="primary" disabled={busy} onClick={change}>{busy ? "Einen Moment …" : allowed ? "Entziehen" : "Erlauben"}</button>
              <button disabled={busy} onClick={() => setAsk(false)}>Abbrechen</button>
            </div>
          </div>}
        </div>
      )}

      <div className="top">
        <label className="check"><input type="checkbox" checked={selected} onChange={onSelect} />Für Auftrag auswählen</label>
        <button className="link" onClick={onEdit} aria-label={`${d.name} bearbeiten`}>Bearbeiten</button>
      </div>
    </article>
  );
}

export const isWindows = (d: Device) => d.os.startsWith("Windows");
