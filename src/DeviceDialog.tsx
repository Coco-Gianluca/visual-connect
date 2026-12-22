import { useEffect, useRef, useState, type FormEvent } from "react";
import type { Device } from "./api";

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
        <h2 id="dlg-title">{device ? "Gerät bearbeiten" : "Gerät hinzufügen"}</h2>
        <label>Adresse
          <input required autoFocus value={form.host} onChange={set("host")} placeholder="z. B. 192.168.1.24"
            pattern="\s*(ssh\s+)?[^\s\-\/][^\s\/]*\s*" title="Eine IP-Adresse oder ein Name ohne Leerzeichen" />
        </label>
        <label>Name in der App
          <input value={form.name} onChange={set("name")} placeholder="z. B. Werkstatt-PC" />
        </label>
        <label>Benutzername auf diesem Gerät
          <input value={form.user} onChange={set("user")} autoCapitalize="none" spellCheck={false} />
        </label>
        <details>
          <summary>Woher weiss ich den Benutzernamen?</summary>
          <p>Öffne auf dem anderen Computer das Terminal (bei Windows die PowerShell) und tippe <b>whoami</b>. Bei Windows brauchst du nur den Teil nach dem Schrägstrich.</p>
        </details>
        <label>Betriebssystem
          <select value={form.os} onChange={set("os")}>
            <option value="">Automatisch erkennen, falls möglich</option>
            {systems.map((s) => <option key={s}>{s}</option>)}
          </select>
        </label>
        <details open={form.port !== "22" || undefined}>
          <summary>Erweitert</summary>
          <label>Port
            <input type="number" min={1} max={65535} required value={form.port} onChange={set("port")} />
          </label>
        </details>
        <div className="row">
          <button className="primary">Speichern</button>
          <button type="button" onClick={onClose}>Abbrechen</button>
          {device && (
            <button type="button" className="danger" onClick={() => (sure ? onDelete(device.id) : setSure(true))}>
              {sure ? "Wirklich entfernen?" : "Entfernen"}
            </button>
          )}
        </div>
      </form>
    </dialog>
  );
}
