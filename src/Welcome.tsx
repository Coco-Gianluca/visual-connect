import { useState } from "react";
import type { Device } from "./api";
import Search from "./Search";
import { t } from "./i18n";

interface Props { onAdd: (devices: Device[]) => void; onManual: () => void; onPhone: () => void }

export default function Welcome({ onAdd, onManual, onPhone }: Props) {
  const [started, setStarted] = useState(false);
  return (
    <main className="welcome">
      {started ? <Search known={[]} onAdd={onAdd} onManual={onManual} /> : <>
        <h1>{t("Willkommen. Suchen wir deine Computer.", "Welcome. Let’s find your computers.")}</h1>
        <p className="lead">{t("Schalte die Computer ein, die du verbinden möchtest. Die App sucht in deinem Heimnetz und in den SSH-Verbindungen, die auf diesem Computer schon gespeichert sind. Verändert wird dabei nichts.", "Switch on the computers you want to connect. The app searches your home network and the SSH connections already saved on this computer. Nothing is changed.")}</p>
        <div className="row">
          <button className="primary" onClick={() => setStarted(true)}>{t("Computer suchen", "Find computers")}</button>
          <button onClick={onManual}>{t("Selbst eingeben", "Enter manually")}</button>
          <button onClick={onPhone}>{t("Mobilgerät verbinden", "Connect a mobile device")}</button>
        </div>
      </>}
    </main>
  );
}
