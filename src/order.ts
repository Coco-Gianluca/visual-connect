import type { Device } from "./api";

export const address = (d: Device) => (d.user ? `${d.user}@${d.host}` : d.host);
export const fullAddress = (d: Device) => address(d) + (d.port === 22 ? "" : `, Port ${d.port}`);
export const clock = (t: number) =>
  new Date(t).toLocaleTimeString("de-CH", { hour: "2-digit", minute: "2-digit" });

/** Reiner Text ohne Agentenname, damit er mit jedem Agenten funktioniert. */
export function orderText(program: string, devices: Device[], checkedAt: number) {
  const list = devices.map((d) => `- ${d.name}${d.os ? ` (${d.os})` : ""}\n  ${fullAddress(d)}`);
  const one = devices.length === 1;
  return [
    `Installiere ${program.trim() || "[Programm]"} ${one ? "auf diesem Computer" : "auf diesen Computern"} und konfiguriere es richtig:`,
    list.join("\n"),
    one
      ? `Er war um ${clock(checkedAt)} online. Melde mir, ob es geklappt hat.`
      : `Alle waren um ${clock(checkedAt)} online. Melde mir für jeden Computer einzeln, ob es geklappt hat.`,
  ].join("\n\n");
}
