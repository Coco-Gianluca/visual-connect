import { useState } from "react";
import type { Device } from "./api";
import { fullAddress } from "./order";
import { t } from "./i18n";

export type Access = "checking" | "ready" | "missing";
interface Props {
  device: Device; access: Access; allowed: boolean; ownSsh: boolean; selected: boolean; copied: boolean;
  onCopy: () => void; onEdit: () => void; onSetup: () => void; onFiles: () => void; onSelect: () => void;
  onAllow: (allow: boolean) => Promise<boolean>; onText: () => void;
}

export default function DeviceCard({ device: d, access, allowed, ownSsh, selected, copied, onCopy, onEdit, onSetup, onFiles, onSelect, onAllow, onText }: Props) {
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
        <div><h2>{d.name}</h2><span className="muted">{d.os || t("System unbekannt", "Unknown system")}</span></div>
        <span className="online"><i aria-hidden="true" />Online</span>
      </div>
      <button className="address" onClick={onCopy}><span>{fullAddress(d)}</span><em>{copied ? t("Kopiert", "Copied") : t("Kopieren", "Copy")}</em></button>

      {access === "missing" ? (
        <div className="ask">
          <div><b>{t("Für Dateien fehlt noch der Zugriff.", "Access to files is not set up yet.")}</b> {isWindows(d) ? t("Du bestätigst ihn einmal auf dem anderen Computer.", "You confirm it once on the other computer.") : t("Dafür gibst du einmal das Passwort ein.", "You enter the password once.")}</div>
          <div className="row"><button className="primary" onClick={onSetup}>{t("Zugriff einrichten", "Set up access")}</button></div>
        </div>
      ) : (
        <div className="part top">
          <b>{access === "ready" ? t("Dateien bereit", "Files ready") : t("Zugriff wird geprüft …", "Checking access …")}</b>
          {access === "ready" && <span className="row tight"><button className="link" onClick={onFiles}>{t("Dateien öffnen", "Open files")}</button><button className="link" onClick={onText}>{t("Text schicken", "Send text")}</button></span>}
        </div>
      )}

      {(access === "ready" || allowed) && (
        <div className="part">
          <label className="check">
            <input type="checkbox" checked={ask ? !allowed : allowed} disabled={busy} onChange={() => setAsk(!ask)} />
            <span>{t("Darf auf diesen Computer zugreifen", "May access this computer")}<small>{allowed ? ownSsh ? t("Erlaubt", "Allowed") : t("Erlaubt, aber SSH ist hier ausgeschaltet", "Allowed, but SSH is turned off here") : t("Nicht erlaubt", "Not allowed")}</small></span>
          </label>
          {ask && <div className="ask">
            <div>{allowed
              ? <><b>{t("Zugriff wieder entziehen?", "Take access back?")}</b> {t(`${d.name} kann sich danach nicht mehr neu mit diesem Schlüssel verbinden.`, `${d.name} can then no longer connect again with this key.`)}</>
              : <><b>{t(`${d.name} den Zugriff erlauben?`, `Allow ${d.name} access?`)}</b> {t(`Das Konto «${d.user}» auf ${d.name} kann dann alle deine Dateien auf diesem Computer lesen und ändern.`, `The account “${d.user}” on ${d.name} can then read and change all your files on this computer.`)}</>}</div>
            <div className="row">
              <button className="primary" disabled={busy} onClick={change}>{busy ? t("Einen Moment …", "One moment …") : allowed ? t("Entziehen", "Take back") : t("Erlauben", "Allow")}</button>
              <button disabled={busy} onClick={() => setAsk(false)}>{t("Abbrechen", "Cancel")}</button>
            </div>
          </div>}
        </div>
      )}

      <div className="top">
        <label className="check"><input type="checkbox" checked={selected} onChange={onSelect} />{t("Für Auftrag auswählen", "Select for request")}</label>
        <button className="link" onClick={onEdit} aria-label={t(`${d.name} bearbeiten`, `Edit ${d.name}`)}>{t("Bearbeiten", "Edit")}</button>
      </div>
    </article>
  );
}

export const isWindows = (d: Device) => d.os.startsWith("Windows");
