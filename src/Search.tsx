import { useEffect, useRef, useState } from "react";
import { listPeers, searchComputers, type Device, type Found, type Peer } from "./api";

interface Row extends Found { on: boolean; note: string }
interface Props { known: string[]; onAdd: (devices: Device[]) => void; onManual: () => void }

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
      // Peers zeigen auch Computer, deren eigener SSH-Server nicht antwortet,
      // sich aber mit diesem Rechner verbunden haben.
      const [r, peers] = await Promise.all([
        searchComputers(knownRef.current),
        listPeers().catch(() => [] as Peer[]),
      ]);
      if (mine !== run.current) return;
      setNetwork(r.network);
      const hosts = new Set(r.computers.map((c) => c.host));
      const peerRows: Row[] = peers
        .filter((p) => !hosts.has(p.host))
        .map((p) => ({
          name: p.user, host: p.host, user: p.user, port: 22, osGuess: null, saved: false, on: true,
          note: p.active ? "Gerade per SSH verbunden" : p.lastSeen ? `Zuletzt verbunden am ${p.lastSeen}` : "Per SSH verbunden",
        }));
      setRows([
        ...r.computers.map((c) => ({ ...c, on: true, note: c.saved ? "Gespeicherte SSH-Verbindung" : "Im Heimnetz gefunden" })),
        ...peerRows,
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

  return <>
    <h1>{rows.length === 1 ? "1 Computer gefunden" : `${rows.length} Computer gefunden`}</h1>
    <p className="lead">Welche möchtest du in der App haben? Gib ihnen einen Namen, den du sofort erkennst.</p>
    <div>
      {rows.map((r) => {
        const id = `${r.host}-${r.port}`;
        return (
          <fieldset className="pick" key={id}>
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
      })}
    </div>
    {missingUser && <p className="muted">Den Benutzernamen kann die Suche nicht herausfinden. Du kannst ihn auch später über «Bearbeiten» eintragen.</p>}
    {help}
    <div className="row">
      <button className="primary" disabled={!picked.length} onClick={() => onAdd(picked.map((r) => ({
        id: crypto.randomUUID(), name: r.name.trim() || r.host, host: r.host, port: r.port,
        user: r.user.trim(), os: r.osGuess ?? "", lastSeen: null,
      })))}>{picked.length} übernehmen</button>
      <button onClick={search}>Nochmals suchen</button>
      <button onClick={onManual}>Selbst eingeben</button>
    </div>
  </>;
}
