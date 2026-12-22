import { useState } from "react";
import type { Device } from "./api";
import Search from "./Search";

interface Props { onAdd: (devices: Device[]) => void; onManual: () => void }

export default function Welcome({ onAdd, onManual }: Props) {
  const [started, setStarted] = useState(false);
  return (
    <main className="welcome">
      {started ? <Search known={[]} onAdd={onAdd} onManual={onManual} /> : <>
        <h1>Willkommen. Suchen wir deine Computer.</h1>
        <p className="lead">Schalte die Computer ein, die du verbinden möchtest. Die App sucht in deinem Heimnetz und in den SSH-Verbindungen, die auf diesem Computer schon gespeichert sind. Verändert wird dabei nichts.</p>
        <div className="row">
          <button className="primary" onClick={() => setStarted(true)}>Computer suchen</button>
          <button onClick={onManual}>Selbst eingeben</button>
        </div>
      </>}
    </main>
  );
}
