import { useEffect, useRef, useState } from "react";
import { searchComputers, type Device, type Found, type Peer } from "./api";
import { t } from "./i18n";

interface Row extends Found { on: boolean; note: string; peer: boolean }
interface Props { known: string[]; onAdd: (devices: Device[]) => void; onManual: () => void }

function peerNote(p: Peer) {
  const when = p.active ? t("Gerade verbunden", "Connected right now") : p.lastSeen ? t(`Zuletzt am ${p.lastSeen}`, `Last on ${p.lastSeen}`) : t("Früher verbunden", "Connected before");
  return p.login ? `${when}, ${t(`hat sich hier als «${p.login}» angemeldet`, `logged in here as “${p.login}”`)}` : when;
}

/** Sucht sofort los und zeigt, was gefunden wurde. */
export default function Search({ known, onAdd, onManual }: Props) {
  const [rows, setRows] = useState<Row[] | null>(null);
  const [network, setNetwork] = useState(true);
  const [error, setError] = useState("");
  const knownRef = useRef(known);
  const run = useRef(0);

  async function search() {
    const mine = ++run.current;
    setRows(null);
    setError("");
    try {
      const r = await searchComputers(knownRef.current);
      if (mine !== run.current) return;
      setNetwork(r.network);
      setRows([
        ...r.computers.map((c) => ({ ...c, on: true, peer: false, note: c.saved ? t("Gespeicherte SSH-Verbindung", "Saved SSH connection") : t("Im Heimnetz gefunden", "Found on your home network") })),
        // Ohne Häkchen: Auf diesen Computern antwortet SSH selbst nicht.
        ...r.peers.map((p) => ({
          name: p.name, host: p.host, user: "", port: 22, osGuess: null, saved: false, on: false, peer: true, note: peerNote(p),
        })),
      ]);
    } catch (e) {
      if (mine !== run.current) return;
      setError(String(e));
      setRows([]);
    }
  }
  useEffect(() => { search(); return () => { run.current++; }; }, []);

  const change = (host: string, port: number, part: Partial<Row>) =>
    setRows((all) => all && all.map((r) => (r.host === host && r.port === port ? { ...r, ...part } : r)));
  const picked = rows?.filter((r) => r.on) ?? [];
  const missingUser = picked.some((r) => !r.user.trim());

  if (!rows) return <>
    <h1>{t("Computer werden gesucht …", "Looking for computers …")}</h1>
    <p className="lead" role="status">{t("Die App fragt jede Adresse in deinem Heimnetz, ob dort SSH antwortet. Das dauert ein paar Sekunden.", "The app asks every address on your home network whether SSH answers. This takes a few seconds.")}</p>
  </>;

  const help = (
    <details>
      <summary>{t("Fehlt ein Computer?", "Is a computer missing?")}</summary>
      <p>{t("Er muss eingeschaltet und im gleichen Netzwerk sein, und SSH muss laufen. Ein Laptop darf nicht im Ruhezustand sein. Ein Gäste-WLAN oder ein VPN kann die Suche verhindern.", "It must be switched on and on the same network, and SSH must be running. A laptop must not be asleep. A guest Wi-Fi or a VPN can block the search.")}</p>
    </details>
  );

  if (!rows.length) return <>
    <h1>{known.length ? t("Kein neuer Computer gefunden", "No new computer found") : t("Kein Computer gefunden", "No computer found")}</h1>
    <p className="lead">{error ? t(`Die Suche hat nicht geklappt: ${error}`, `The search did not work: ${error}`) : network
      ? known.length ? t("Geräte, die du schon in der App hast, zeigt die Suche nicht nochmals an.", "The search does not show devices you already have in the app.") : t("In deinem Heimnetz antwortet im Moment kein Computer auf SSH.", "No computer on your home network answers on SSH right now.")
      : t("Dieser Computer ist gerade mit keinem Heimnetz verbunden.", "This computer is not connected to a home network right now.")}</p>
    {help}
    <div className="row"><button className="primary" onClick={search}>{t("Nochmals suchen", "Search again")}</button><button onClick={onManual}>{t("Selbst eingeben", "Enter manually")}</button></div>
  </>;

  const found = rows.filter((r) => !r.peer);
  const peers = rows.filter((r) => r.peer);
  const item = (r: Row) => (
    <fieldset className="pick" key={`${r.host}-${r.port}`}>
      <label className="check">
        <input type="checkbox" checked={r.on} onChange={() => change(r.host, r.port, { on: !r.on })} />
        <span><b>{r.host}</b><small>{[r.osGuess, r.note].filter(Boolean).join(", ")}</small></span>
      </label>
      {r.on && <div className="fields">
        <label>{t("Name in der App", "Name in the app")}
          <input value={r.name} placeholder={t("z. B. Laptop", "e.g. Laptop")} onChange={(e) => change(r.host, r.port, { name: e.target.value })} />
        </label>
        <label>{t("Benutzername dort", "User name there")}
          <input value={r.user} autoCapitalize="none" spellCheck={false} onChange={(e) => change(r.host, r.port, { user: e.target.value })} />
        </label>
      </div>}
    </fieldset>
  );

  return <>
    <h1>{!found.length ? known.length ? t("Kein neuer Computer mit SSH", "No new computer with SSH") : t("Kein Computer mit SSH gefunden", "No computer with SSH found")
      : found.length === 1 ? t("1 Computer gefunden", "1 computer found") : t(`${found.length} Computer gefunden`, `${found.length} computers found`)}</h1>
    <p className="lead">{found.length ? t("Welche möchtest du in der App haben? Gib ihnen einen Namen, den du sofort erkennst.", "Which ones do you want in the app? Give them names you recognise right away.")
      : t("Diese Computer haben sich aber schon mit deinem Rechner verbunden.", "But these computers have connected to yours before.")}</p>
    {found.length > 0 && <div>{found.map(item)}</div>}
    {peers.length > 0 && <section className="peers">
      <h2>{t("Haben sich mit diesem Rechner verbunden", "Have connected to this computer")}</h2>
      <p className="muted">{t("Auf diesen Computern hat SSH selbst nicht geantwortet. Hake sie nur an, wenn du SSH dort noch einschalten willst.", "SSH did not answer on these computers. Only tick them if you are going to turn SSH on there.")}</p>
      {peers.map(item)}
    </section>}
    {missingUser && <p className="muted">{t("Den Benutzernamen kann die Suche nicht herausfinden. Du kannst ihn auch später über «Bearbeiten» eintragen.", "The search cannot find out the user name. You can also add it later under “Edit”.")}</p>}
    {help}
    <div className="row">
      <button className="primary" disabled={!picked.length} onClick={() => onAdd(picked.map((r) => ({
        id: crypto.randomUUID(), name: r.name.trim() || r.host, host: r.host, port: r.port,
        user: r.user.trim(), os: r.osGuess ?? "", lastSeen: null,
      })))}>{picked.length ? t(`${picked.length} übernehmen`, `Add ${picked.length}`) : t("Computer auswählen", "Select computers")}</button>
      <button onClick={search}>{t("Nochmals suchen", "Search again")}</button>
      <button onClick={onManual}>{t("Selbst eingeben", "Enter manually")}</button>
    </div>
  </>;
}
