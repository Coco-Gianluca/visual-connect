import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { t, when } from "./i18n";

const EVERY = 6 * 60 * 60 * 1000;
export type Updater = ReturnType<typeof useUpdates>;

/** Sucht beim Start und alle sechs Stunden nach Updates. Installiert wird nur auf Klick. */
export function useUpdates() {
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<Update | null>(null);
  const [later, setLater] = useState("");
  const [state, setState] = useState<"" | "looking" | "latest" | "offline">("");
  const [lookedAt, setLookedAt] = useState(0);
  const [error, setError] = useState("");
  const [percent, setPercent] = useState<number | null>(null);
  const installing = useRef(false);

  const look = useCallback(async (asked: boolean) => {
    if (installing.current) return;
    if (asked) { setState("looking"); setLater(""); setError(""); }
    try {
      const found = await check({ timeout: 20_000 });
      setUpdate(found);
      setLookedAt(Date.now());
      if (asked) setState(found ? "" : "latest");
    } catch {
      // Ohne Internet soll die App still weiterlaufen.
      if (asked) setState("offline");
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
    setError("");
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
      setError(t(`Das Update hat nicht geklappt: ${e}. Deine jetzige Version läuft weiter.`, `The update did not work: ${e}. Your current version keeps running.`));
    }
    installing.current = false;
    setPercent(null);
  }

  const status = update ? t(`Version ${update.version} ist da.`, `Version ${update.version} is available.`)
    : state === "looking" ? t("Es wird gesucht …", "Checking …")
    : state === "latest" ? t("Du hast die neuste Version.", "You have the latest version.")
    : state === "offline" ? t("Die Suche hat nicht geklappt. Bist du mit dem Internet verbunden?", "The check did not work. Are you connected to the internet?")
    : lookedAt ? t(`Zuletzt nach Updates gesucht ${when(lookedAt)}`, `Last checked for updates ${when(lookedAt)}`) : "";
  return { version, update, status, looking: state === "looking", percent, error, hidden: !!update && later === update.version,
    look, install, postpone: () => setLater(update?.version ?? "") };
}

/** Erscheint in jeder Ansicht, sobald es eine neue Version gibt. */
export default function UpdateBanner({ updates: u, blocked }: { updates: Updater; blocked: boolean }) {
  if (!u.update || u.hidden) return null;
  return (
    <div className="update" role="status">
      <div><b>{t(`Version ${u.update.version} ist da.`, `Version ${u.update.version} is available.`)}</b> {u.error || (u.percent !== null ? t(`Wird geladen: ${u.percent} %`, `Downloading: ${u.percent}%`)
        : blocked ? t("Warte, bis die Übertragung fertig ist.", "Wait until the transfer has finished.") : t("Die App startet danach neu.", "The app restarts afterwards."))}</div>
      <button className="dark" disabled={blocked || u.percent !== null} onClick={u.install}>{t("Jetzt aktualisieren", "Update now")}</button>
      {u.percent === null && <button onClick={u.postpone}>{t("Später", "Later")}</button>}
    </div>
  );
}
