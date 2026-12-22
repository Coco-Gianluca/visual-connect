import { useState } from "react";
import { findSaved, type Device, type Found } from "./api";

interface Props { onAdd: (devices: Device[]) => void; onManual: () => void }

export default function Welcome({ onAdd, onManual }: Props) {
  const [found, setFound] = useState<Found[] | null>(null);
  const [off, setOff] = useState<string[]>([]);
  const picked = found?.filter((f) => !off.includes(f.name)) ?? [];

  async function search() {
    setFound(await findSaved().catch(() => []));
  }

  return (
    <main className="welcome">
      {!found && <>
        <h1>Willkommen. Suchen wir deine Computer.</h1>
        <p className="lead">Die App schaut nach, welche SSH-Verbindungen auf diesem Computer schon gespeichert sind. Verändert wird dabei nichts.</p>
        <div className="row">
          <button className="primary" onClick={search}>Computer suchen</button>
          <button onClick={onManual}>Selbst eingeben</button>
        </div>
      </>}
      {found?.length === 0 && <>
        <h1>Nichts gespeichert</h1>
        <p className="lead">Das ist normal, wenn du die Adresse bisher immer selbst eingetippt hast. Gib dein erstes Gerät einfach ein.</p>
        <div className="row"><button className="primary" onClick={onManual}>Gerät eingeben</button></div>
      </>}
      {found && found.length > 0 && <>
        <h1>{found.length === 1 ? "1 Computer gefunden" : `${found.length} Computer gefunden`}</h1>
        <p className="lead">Welche möchtest du in der App haben?</p>
        <div>
          {found.map((f) => (
            <label className="pick" key={f.name}>
              <input type="checkbox" checked={!off.includes(f.name)}
                onChange={() => setOff((o) => (o.includes(f.name) ? o.filter((n) => n !== f.name) : [...o, f.name]))} />
              <span><b>{f.name}</b><small>{f.user ? `${f.user}@` : ""}{f.host}</small></span>
            </label>
          ))}
        </div>
        <div className="row">
          <button className="primary" disabled={!picked.length}
            onClick={() => onAdd(picked.map((f) => ({ ...f, id: crypto.randomUUID(), os: "", lastSeen: null })))}>
            {picked.length} übernehmen
          </button>
          <button onClick={onManual}>Selbst eingeben</button>
        </div>
      </>}
    </main>
  );
}
