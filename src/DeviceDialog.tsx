import { useEffect, useRef, useState, type FormEvent } from "react";
import type { Device } from "./api";
import { t } from "./i18n";

const SYSTEMS = ["Windows", "macOS", "Linux"];

interface Props { device: Device | null; onSave: (d: Device) => void; onDelete: (id: string) => void; onClose: () => void }

export default function DeviceDialog({ device, onSave, onDelete, onClose }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const [form, setForm] = useState({
    name: device?.name ?? "", host: device?.host ?? "", user: device?.user ?? "",
    os: device?.os ?? "", port: String(device?.port ?? 22),
  });
  const [sure, setSure] = useState(false);
  const set = (key: keyof typeof form) => (e: { target: { value: string } }) =>
    setForm((f) => ({ ...f, [key]: e.target.value }));

  useEffect(() => { if (!ref.current?.open) ref.current?.showModal(); }, []);

  function submit(e: FormEvent) {
    e.preventDefault();
    // «max@192.168.1.24» direkt einfügen soll auch gehen.
    const typed = form.host.trim().replace(/^ssh\s+/, "");
    const at = typed.lastIndexOf("@");
    const host = typed.slice(at + 1);
    const user = form.user.trim() || (at > 0 ? typed.slice(0, at) : "");
    onSave({
      id: device?.id ?? crypto.randomUUID(), lastSeen: device?.lastSeen ?? null,
      name: form.name.trim() || host, host, user, os: form.os, port: Number(form.port),
    });
  }

  const systems = form.os && !SYSTEMS.includes(form.os) ? [form.os, ...SYSTEMS] : SYSTEMS;
  return (
    <dialog ref={ref} onClose={onClose} aria-labelledby="dlg-title">
      <form onSubmit={submit}>
        <h2 id="dlg-title">{device ? t("Gerät bearbeiten", "Edit device") : t("Gerät hinzufügen", "Add device")}</h2>
        <label>{t("Adresse", "Address")}
          <input required autoFocus value={form.host} onChange={set("host")} placeholder={t("z. B. 192.168.1.24", "e.g. 192.168.1.24")}
            pattern="\s*(ssh\s+)?[^\s\-\/][^\s\/]*\s*" title={t("Eine IP-Adresse oder ein Name ohne Leerzeichen", "An IP address or a name without spaces")} />
        </label>
        <label>{t("Name in der App", "Name in the app")}
          <input value={form.name} onChange={set("name")} placeholder={t("z. B. Werkstatt-PC", "e.g. Workshop PC")} />
        </label>
        <label>{t("Benutzername auf diesem Gerät", "User name on this device")}
          <input value={form.user} onChange={set("user")} autoCapitalize="none" spellCheck={false} />
        </label>
        <details>
          <summary>{t("Woher weiss ich den Benutzernamen?", "How do I find the user name?")}</summary>
          <p>{t("Öffne auf dem anderen Computer das Terminal (bei Windows die PowerShell) und tippe whoami. Bei Windows brauchst du nur den Teil nach dem Schrägstrich.", "Open the terminal on the other computer (PowerShell on Windows) and type whoami. On Windows you only need the part after the slash.")}</p>
        </details>
        <label>{t("Betriebssystem", "Operating system")}
          <select value={form.os} onChange={set("os")}>
            <option value="">{t("Automatisch erkennen, falls möglich", "Detect automatically if possible")}</option>
            {systems.map((s) => <option key={s}>{s}</option>)}
          </select>
        </label>
        <details open={form.port !== "22" || undefined}>
          <summary>{t("Erweitert", "Advanced")}</summary>
          <label>Port
            <input type="number" min={1} max={65535} required value={form.port} onChange={set("port")} />
          </label>
        </details>
        <div className="row">
          <button className="primary">{t("Speichern", "Save")}</button>
          <button type="button" onClick={onClose}>{t("Abbrechen", "Cancel")}</button>
          {device && (
            <button type="button" className="danger" onClick={() => (sure ? onDelete(device.id) : setSure(true))}>
              {sure ? t("Wirklich entfernen?", "Really remove?") : t("Entfernen", "Remove")}
            </button>
          )}
        </div>
      </form>
    </dialog>
  );
}
