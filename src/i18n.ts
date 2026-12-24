/** Beide Fassungen stehen immer nebeneinander im Code. So kann keine Übersetzung vergessen gehen. */
let english = false;
export const setEnglish = (yes: boolean) => { english = yes; };
export const t = (de: string, en: string) => (english ? en : de);
export const locale = () => (english ? "en-GB" : "de-CH");
export const systemIsEnglish = () => !navigator.language.toLowerCase().startsWith("de");

export const isLink = (text: string) => /^https?:\/\/\S+$/i.test(text.trim());

export function size(bytes: number) {
  const units = ["Bytes", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (bytes >= 1000 && i < units.length - 1) { bytes /= 1000; i++; }
  return `${bytes.toLocaleString(locale(), { maximumFractionDigits: i > 1 && bytes < 100 ? 1 : 0 })} ${units[i]}`;
}
export const when = (time: number) => {
  const d = new Date(time);
  const clock = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? t(`um ${clock}`, `at ${clock}`)
    : `${d.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "numeric" })}, ${clock}`;
};
