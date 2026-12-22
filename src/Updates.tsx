import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

const EVERY = 6 * 60 * 60 * 1000;

/** Sucht beim Start und alle sechs Stunden nach Updates. Installiert wird nur auf Klick. */
export default function Updates({ blocked }: { blocked: boolean }) {
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<Update | null>(null);
  const [later, setLater] = useState("");
  const [status, setStatus] = useState("");
  const [percent, setPercent] = useState<number | null>(null);
  const installing = useRef(false);

  const look = useCallback(async (asked: boolean) => {
    if (installing.current) return;
    if (asked) { setStatus("Es wird gesucht …"); setLater(""); }
    try {
      const found = await check({ timeout: 20_000 });
      setUpdate(found);
      if (asked) setStatus(found ? "" : "Du hast die neuste Version.");
    } catch {
      // Ohne Internet soll die App still weiterlaufen.
      if (asked) setStatus("Die Suche nach Updates hat nicht geklappt. Bist du mit dem Internet verbunden?");
    }
  }, []);

  useEffect(() => {
    getVersion().then(setVersion);
    look(false);
    const timer = setInterval(() => look(false), EVERY);
    return () => clearInterval(timer);
  }, [look]);

  async function install() {
    if (!update || installing.current) return;
    installing.current = true;
    setStatus("");
    setPercent(0);
    let total = 0;
    let done = 0;
    try {
      await update.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        if (e.event === "Progress") {
          done += e.data.chunkLength;
          if (total) setPercent(Math.min(100, Math.round((done / total) * 100)));
        }
      });
      await relaunch();
    } catch (e) {
      setStatus(`Das Update hat nicht geklappt: ${e}. Deine jetzige Version läuft weiter.`);
    }
    installing.current = false;
    setPercent(null);
  }

  return <>
    {update && later !== update.version && (
      <div className="update" role="status">
        <div><b>Version {update.version} ist da.</b> {percent !== null ? `Wird geladen: ${percent} %` : blocked ? "Warte, bis die Übertragung fertig ist." : "Die App startet danach neu."}</div>
        <button className="dark" disabled={blocked || percent !== null} onClick={install}>Jetzt aktualisieren</button>
        {percent === null && <button onClick={() => setLater(update.version)}>Später</button>}
      </div>
    )}
    <footer className="version">
      <span>{version && `Version ${version}`}</span>
      <button className="link" disabled={percent !== null} onClick={() => look(true)}>Nach Updates suchen</button>
      <span role="status">{status}</span>
    </footer>
  </>;
}
