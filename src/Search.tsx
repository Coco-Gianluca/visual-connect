import { useEffect, useRef, useState } from "react";
import { searchComputers, type Device, type Found, type Peer } from "./api";

interface Row extends Found { on: boolean; note: string; peer: boolean }
interface Props { known: string[]; onAdd: (devices: Device[]) => void; onManual: () => void }

function peerNote(p: Peer) {
  const when = p.active ? "Gerade verbunden" : p.lastSeen ? `Zuletzt am ${p.lastSeen}` : "Früher verbunden";
  return p.login ? `${when}, hat sich hier als «${p.login}» angemeldet` : when;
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
        ...r.computers.map((c) => ({ ...c, on: true, peer: false, note: c.saved ? "Gespeicherte SSH-Verbindung" : "Im Heimnetz gefunden" })),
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
    <h1>Computer werden gesucht …</h1>
    <p className="lead" role="status">Die App fragt jede Adresse in deinem Heimnetz, ob dort SSH antwortet. Das dauert ein paar Sekunden.</p>
  </>;

  const help = (
    <details>
      <summary>Fehlt ein Computer?</summary>
      <p>Er muss eingeschaltet und im gleichen Netzwerk sein, und SSH muss laufen. Ein Laptop darf nicht im Ruhezustand sein. Ein Gäste-WLAN oder ein VPN kann die Suche verhindern.</p>
    </details>
  );

  if (!rows.length) return <>
    <h1>{known.length ? "Kein neuer Computer gefunden" : "Kein Computer gefunden"}</h1>
    <p className="lead">{error ? `Die Suche hat nicht geklappt: ${error}` : network
      ? known.length ? "Geräte, die du schon in der App hast, zeigt die Suche nicht nochmals an." : "In deinem Heimnetz antwortet im Moment kein Computer auf SSH."
      : "Dieser Computer ist gerade mit keinem Heimnetz verbunden."}</p>
    {help}
    <div className="row"><button className="primary" onClick={search}>Nochmals suchen</button><button onClick={onManual}>Selbst eingeben</button></div>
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
        <label>Name in der App
          <input value={r.name} placeholder="z. B. Laptop" onChange={(e) => change(r.host, r.port, { name: e.target.value })} />
        </label>
        <label>Benutzername dort
          <input value={r.user} autoCapitalize="none" spellCheck={false} onChange={(e) => change(r.host, r.port, { user: e.target.value })} />
        </label>
      </div>}
    </fieldset>
  );

  return <>
    <h1>{!found.length ? known.length ? "Kein neuer Computer mit SSH" : "Kein Computer mit SSH gefunden"
      : found.length === 1 ? "1 Computer gefunden" : `${found.length} Computer gefunden`}</h1>
    <p className="lead">{found.length ? "Welche möchtest du in der App haben? Gib ihnen einen Namen, den du sofort erkennst."
      : "Diese Computer haben sich aber schon mit deinem Rechner verbunden."}</p>
    {found.length > 0 && <div>{found.map(item)}</div>}
    {peers.length > 0 && <section className="peers">
      <h2>Haben sich mit diesem Rechner verbunden</h2>
      <p className="muted">Auf diesen Computern hat SSH selbst nicht geantwortet. Hake sie nur an, wenn du SSH dort noch einschalten willst.</p>
      {peers.map(item)}
    </section>}
    {missingUser && <p className="muted">Den Benutzernamen kann die Suche nicht herausfinden. Du kannst ihn auch später über «Bearbeiten» eintragen.</p>}
    {help}
    <div className="row">
      <button className="primary" disabled={!picked.length} onClick={() => onAdd(picked.map((r) => ({
        id: crypto.randomUUID(), name: r.name.trim() || r.host, host: r.host, port: r.port,
        user: r.user.trim(), os: r.osGuess ?? "", lastSeen: null,
      })))}>{picked.length ? `${picked.length} übernehmen` : "Computer auswählen"}</button>
      <button onClick={search}>Nochmals suchen</button>
      <button onClick={onManual}>Selbst eingeben</button>
    </div>
  </>;
}
