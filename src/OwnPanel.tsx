import { useCallback, useEffect, useRef, useState } from "react";
import { copy, ownChange, ownInfo, type Own, type OwnTask } from "./api";
import { t } from "./i18n";

interface Props { checkedAt: number; allowed: number; agentName: string; onSsh: (on: boolean) => void }

/** Zeigt Adresse und SSH-Status des Computers, auf dem die App läuft. */
export default function OwnPanel({ checkedAt, allowed, agentName, onSsh }: Props) {
  const [own, setOwn] = useState<Own | null>(null);
  const [busy, setBusy] = useState("");
  const [confirm, setConfirm] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  const running = useRef(false);

  const load = useCallback(() => {
    if (!running.current) ownInfo().then((o) => { if (!running.current) setOwn(o); }, () => {});
  }, []);
  // Gleich oft wie die Geräte prüfen, und wenn man zur App zurückkommt.
  useEffect(load, [load, checkedAt]);
  useEffect(() => {
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [load]);
  useEffect(() => { if (own) onSsh(own.ssh === "on"); }, [own, onSsh]);

  async function change(task: OwnTask) {
    running.current = true;
    setConfirm(false);
    setError("");
    setBusy(task === "install" ? t("Wird installiert …", "Installing …") : t("Bestätige die Abfrage …", "Confirm the request …"));
    try {
      setOwn(await ownChange(task));
    } catch (e) {
      setError(String(e));
      await ownInfo().then(setOwn, () => {});
    }
    running.current = false;
    setBusy("");
  }

  if (!own) return <section className="own" aria-label={t("Dieser Computer", "This computer")}><h2>{t("Dieser Computer", "This computer")}</h2><p className="muted">{t("Wird geprüft …", "Checking …")}</p></section>;

  const on = own.ssh === "on";
  const address = own.address ? (own.user ? `${own.user}@${own.address}` : own.address) : "";
  const access = allowed === 0 ? "" : allowed === 1 ? t("1 Computer darf auf diesen zugreifen.", "1 computer may access this one.") : t(`${allowed} Computer dürfen auf diesen zugreifen.`, `${allowed} computers may access this one.`);
  return (
    <section className={on ? "own on" : "own"} aria-label={t("Dieser Computer", "This computer")}>
      <div className="top">
        <div><h2>{t("Dieser Computer", "This computer")}</h2><span className="muted">{[own.name, own.os].filter(Boolean).join(", ")}</span></div>
        <div className="state" role="status"><i aria-hidden="true" />{own.ssh === "missing" ? t("SSH ist nicht installiert", "SSH is not installed") : on ? t("SSH ist eingeschaltet", "SSH is on") : t("SSH ist ausgeschaltet", "SSH is off")}</div>
      </div>
      <div className="pair">
        <div>
          <b>{t("Deine Adresse", "Your address")}{own.network ? t(` im ${own.network}`, ` on ${own.network === "WLAN" ? "Wi-Fi" : "LAN"}`) : ""}</b>
          {address ? (
            <button className="address" onClick={() => copy(address).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1800); }, (e) => setError(String(e)))}>
              <span>{address}</span><em>{copied ? t("Kopiert", "Copied") : t("Kopieren", "Copy")}</em>
            </button>
          ) : <p className="muted">{t("Gerade mit keinem Netzwerk verbunden", "Not connected to a network right now")}</p>}
        </div>
        {!own.canSwitch ? <button onClick={() => change("on")}>{t("In den Systemeinstellungen umschalten", "Change in System Settings")}</button>
          : own.ssh === "missing" ? <button className="primary" disabled={!!busy} onClick={() => change("install")}>{busy || t("SSH installieren", "Install SSH")}</button>
          : on ? <button className="switch" disabled={!!busy} onClick={() => setConfirm(true)}>{busy || t("SSH ausschalten", "Turn SSH off")}</button>
          : <button className="primary" disabled={!!busy} onClick={() => change("on")}>{busy || t("SSH einschalten", "Turn SSH on")}</button>}
      </div>
      {confirm && on && (
        <div className="ask">
          <div><b>{t("SSH wirklich ausschalten?", "Really turn SSH off?")}</b> {t(`Danach kann sich niemand mehr neu mit diesem Computer verbinden${agentName ? `, auch ${agentName} nicht` : ""}.`, `After that, nobody can connect to this computer any more${agentName ? `, not even ${agentName}` : ""}.`)}</div>
          <div className="row"><button className="dark" onClick={() => change("off")}>{t("Ausschalten", "Turn off")}</button><button onClick={() => setConfirm(false)}>{t("Abbrechen", "Cancel")}</button></div>
        </div>
      )}
      {own.autostart !== null && own.ssh !== "missing" && (
        <label className="check">
          <input type="checkbox" checked={own.autostart} disabled={!!busy} onChange={() => change(own.autostart ? "autostartOff" : "autostartOn")} />
          {t("SSH beim Start des Computers automatisch einschalten", "Turn SSH on automatically when the computer starts")}
        </label>
      )}
      {error && <p className="warn" role="alert">{error}</p>}
      <p className="muted">
        {own.ssh === "missing" ? t("Ohne SSH kann sich kein anderer Computer mit diesem verbinden. Die Installation braucht Internet und dauert ein paar Minuten.", "Without SSH, no other computer can connect to this one. The installation needs internet and takes a few minutes.")
          : on ? access || t("Andere Computer können sich mit Benutzername und Passwort oder mit einem Schlüssel anmelden.", "Other computers can log in with user name and password or with a key.")
          : t("Niemand kann sich mit diesem Computer verbinden. Du selbst erreichst die anderen trotzdem.", "Nobody can connect to this computer. You can still reach the others.") + (access ? ` ${access} ${t("Das gilt erst wieder, wenn SSH läuft.", "That only applies again once SSH is running.")}` : "")}
        {own.more.length > 0 && t(` Weitere Adressen: ${own.more.join(", ")}`, ` Other addresses: ${own.more.join(", ")}`)}
      </p>
    </section>
  );
}
