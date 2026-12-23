import { useCallback, useEffect, useRef, useState } from "react";
import { copy, ownChange, ownInfo, type Own, type OwnTask } from "./api";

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
    setBusy(task === "install" ? "Wird installiert …" : "Bestätige die Abfrage …");
    try {
      setOwn(await ownChange(task));
    } catch (e) {
      setError(String(e));
      await ownInfo().then(setOwn, () => {});
    }
    running.current = false;
    setBusy("");
  }

  if (!own) return <section className="own" aria-label="Dieser Computer"><h2>Dieser Computer</h2><p className="muted">Wird geprüft …</p></section>;

  const on = own.ssh === "on";
  const address = own.address ? (own.user ? `${own.user}@${own.address}` : own.address) : "";
  const access = allowed === 0 ? "" : allowed === 1 ? "1 Computer darf auf diesen zugreifen." : `${allowed} Computer dürfen auf diesen zugreifen.`;
  return (
    <section className={on ? "own on" : "own"} aria-label="Dieser Computer">
      <div className="top">
        <div><h2>Dieser Computer</h2><span className="muted">{[own.name, own.os].filter(Boolean).join(", ")}</span></div>
        <div className="state" role="status"><i aria-hidden="true" />{own.ssh === "missing" ? "SSH ist nicht installiert" : on ? "SSH ist eingeschaltet" : "SSH ist ausgeschaltet"}</div>
      </div>
      <div className="pair">
        <div>
          <b>Deine Adresse{own.network ? ` im ${own.network}` : ""}</b>
          {address ? (
            <button className="address" onClick={() => copy(address).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1800); }, (e) => setError(String(e)))}>
              <span>{address}</span><em>{copied ? "Kopiert" : "Kopieren"}</em>
            </button>
          ) : <p className="muted">Gerade mit keinem Netzwerk verbunden</p>}
        </div>
        {!own.canSwitch ? <button onClick={() => change("on")}>In den Einstellungen umschalten</button>
          : own.ssh === "missing" ? <button className="primary" disabled={!!busy} onClick={() => change("install")}>{busy || "SSH installieren"}</button>
          : on ? <button className="switch" disabled={!!busy} onClick={() => setConfirm(true)}>{busy || "SSH ausschalten"}</button>
          : <button className="primary" disabled={!!busy} onClick={() => change("on")}>{busy || "SSH einschalten"}</button>}
      </div>
      {confirm && on && (
        <div className="ask">
          <div><b>SSH wirklich ausschalten?</b> Danach kann sich niemand mehr neu mit diesem Computer verbinden{agentName ? `, auch ${agentName} nicht` : ""}.</div>
          <div className="row"><button className="dark" onClick={() => change("off")}>Ausschalten</button><button onClick={() => setConfirm(false)}>Abbrechen</button></div>
        </div>
      )}
      {own.autostart !== null && own.ssh !== "missing" && (
        <label className="check">
          <input type="checkbox" checked={own.autostart} disabled={!!busy} onChange={() => change(own.autostart ? "autostartOff" : "autostartOn")} />
          SSH beim Start des Computers automatisch einschalten
        </label>
      )}
      {error && <p className="warn" role="alert">{error}</p>}
      <p className="muted">
        {own.ssh === "missing" ? "Ohne SSH kann sich kein anderer Computer mit diesem verbinden. Die Installation braucht Internet und dauert ein paar Minuten."
          : on ? access || "Andere Computer können sich mit Benutzername und Passwort oder mit einem Schlüssel anmelden."
          : `Niemand kann sich mit diesem Computer verbinden. Du selbst erreichst die anderen trotzdem.${access ? ` ${access} Das gilt erst wieder, wenn SSH läuft.` : ""}`}
        {own.more.length > 0 && ` Weitere Adressen: ${own.more.join(", ")}`}
      </p>
    </section>
  );
}
