import type { Past } from "./api";
import Dialog from "./Dialog";
import { t, when } from "./i18n";

interface Props { list: Past[]; busy: boolean; online: string[]; onResume: (p: Past) => void; onDiscard: (p: Past) => void; onClear: () => void; onClose: () => void }

export const names = (p: Past) => (p.names.length <= 3 ? p.names.join(", ") : t(`${p.names.slice(0, 2).join(", ")} und ${p.names.length - 2} weitere`, `${p.names.slice(0, 2).join(", ")} and ${p.names.length - 2} more`));

/** Was ging wann wohin? */
export default function HistoryDialog({ list, busy, online, onResume, onDiscard, onClear, onClose }: Props) {
  return (
    <Dialog wide title={t("Verlauf", "History")} onClose={onClose}>
      {!list.length ? <p>{t("Hier siehst du später, welche Dateien wann wohin gingen.", "Later you will see here which files went where and when.")}</p> : (
        <ul className="history">{list.map((p) => (
          <li key={p.id}>
            <div>
              <b>{names(p)}</b>
              <small>{p.kind === "send" ? t(`An ${p.device}`, `To ${p.device}`) : t(`Von ${p.device}`, `From ${p.device}`)}, {when(p.time)}{p.target && `, ${p.target}`}</small>
              {p.state === "stopped" && <small className="warn">{p.error || t("Abgebrochen", "Cancelled")}{p.order && !online.includes(p.deviceId) && ` ${t(`Zum Fortsetzen muss ${p.device} online sein.`, `${p.device} must be online to continue.`)}`}</small>}
            </div>
            {p.state === "stopped" && p.order && <span className="row tight">
              <button className="link" disabled={busy || !online.includes(p.deviceId)} onClick={() => onResume(p)}>{t("Fortsetzen", "Continue")}</button>
              <button className="link" disabled={busy || !online.includes(p.deviceId)} onClick={() => onDiscard(p)}>{t("Verwerfen", "Discard")}</button>
            </span>}
          </li>
        ))}</ul>
      )}
      <div className="row"><button className="primary" onClick={onClose}>{t("Schliessen", "Close")}</button>{list.length > 0 && <button onClick={onClear}>{t("Verlauf leeren", "Clear history")}</button>}</div>
    </Dialog>
  );
}
