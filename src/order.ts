import type { Device } from "./api";
import { locale, t } from "./i18n";

export const address = (d: Device) => (d.user ? `${d.user}@${d.host}` : d.host);
export const fullAddress = (d: Device) => address(d) + (d.port === 22 ? "" : `, Port ${d.port}`);
export const clock = (time: number) =>
  new Date(time).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });

/** Reiner Text ohne Agentenname, damit er mit jedem Agenten funktioniert. */
export function orderText(program: string, devices: Device[], checkedAt: number) {
  const list = devices.map((d) => `- ${d.name}${d.os ? ` (${d.os})` : ""}\n  ${fullAddress(d)}`);
  const one = devices.length === 1;
  const name = program.trim() || t("[Programm]", "[program]");
  const time = clock(checkedAt);
  return [
    one ? t(`Installiere ${name} auf diesem Computer und konfiguriere es richtig:`, `Install ${name} on this computer and configure it properly:`)
      : t(`Installiere ${name} auf diesen Computern und konfiguriere es richtig:`, `Install ${name} on these computers and configure it properly:`),
    list.join("\n"),
    one ? t(`Er war um ${time} online. Melde mir, ob es geklappt hat.`, `It was online at ${time}. Tell me whether it worked.`)
      : t(`Alle waren um ${time} online. Melde mir für jeden Computer einzeln, ob es geklappt hat.`, `All of them were online at ${time}. Tell me for each computer whether it worked.`),
  ].join("\n\n");
}
