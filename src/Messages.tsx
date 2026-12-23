import { useEffect, useState } from "react";
import { copy, dismissMessage, messages, openLink, type Message } from "./api";
import { isLink, t, when } from "./i18n";

/** Texte und Links, die andere Computer geschickt haben. */
export default function Messages({ onError }: { onError: (text: string) => void }) {
  const [list, setList] = useState<Message[]>([]);
  const [copied, setCopied] = useState("");
  useEffect(() => {
    const load = () => { messages().then(setList, () => {}); };
    load();
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  }, []);
  if (!list.length) return null;
  return (
    <section className="messages" aria-label={t("Angekommene Texte", "Received texts")}>
      {list.map((m) => (
        <div key={m.id} role="status">
          <div><b>{t(`Von ${m.from || "unbekannt"}`, `From ${m.from || "unknown"}`)}</b> <span className="muted">{when(m.time)}</span><p>{m.text}</p></div>
          <span className="row">
            {isLink(m.text) && <button onClick={() => openLink(m.text.trim()).catch((e) => onError(String(e)))}>{t("Link öffnen", "Open link")}</button>}
            <button onClick={() => copy(m.text).then(() => setCopied(m.id), (e) => onError(String(e)))}>{copied === m.id ? t("Kopiert", "Copied") : t("Kopieren", "Copy")}</button>
            <button onClick={() => { setList((l) => l.filter((x) => x.id !== m.id)); dismissMessage(m.id); }}>{t("Erledigt", "Done")}</button>
          </span>
        </div>
      ))}
    </section>
  );
}
