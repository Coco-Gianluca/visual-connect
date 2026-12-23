import { useState, type ReactNode } from "react";
import { copy, openLink, ownInfo, type Lang, type Look, type Settings } from "./api";
import { t } from "./i18n";
import type { Updater } from "./Updates";

const PAGE = "https://github.com/Coco-Gianluca/visual-connect";
interface Props {
  settings: Settings; agent: string; updates: Updater; blocked: boolean;
  onSettings: (s: Settings) => void; onAgent: (name: string) => void; onImport: () => void; onError: (text: string) => void;
}

function Choice<T extends string>({ label, value, options, onPick }: { label: string; value: T; options: [T, string][]; onPick: (v: T) => void }) {
  return <div className="chips" role="group" aria-label={label}>{options.map(([id, text]) => <button key={id} aria-pressed={value === id} onClick={() => onPick(id)}>{text}</button>)}</div>;
}
const Row = ({ title, hint, children }: { title: string; hint: string; children: ReactNode }) => (
  <section className="setting"><div><h2>{title}</h2><p className="muted">{hint}</p></div><div>{children}</div></section>
);

export default function SettingsView({ settings: s, agent, updates: u, blocked, onSettings, onAgent, onImport, onError }: Props) {
  const [copied, setCopied] = useState(false);
  const set = (part: Partial<Settings>) => onSettings({ ...s, ...part });
  const system = t("Wie das System", "Same as system");
  const open = (url: string) => openLink(url).catch((e) => onError(String(e)));

  async function copyInfo() {
    try {
      const own = await ownInfo();
      await copy(`Visual Connect ${u.version}, ${own.os}`);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch (e) { onError(String(e)); }
  }

  return (
    <main className="settings">
      <h1>{t("Einstellungen", "Settings")}</h1>
      <Row title={t("Sprache", "Language")} hint={t("Gilt sofort für die ganze App.", "Changes the whole app right away.")}>
        <Choice<Lang> label={t("Sprache", "Language")} value={s.lang} onPick={(lang) => set({ lang })} options={[["system", system], ["de", "Deutsch"], ["en", "English"]]} />
      </Row>
      <Row title={t("Darstellung", "Appearance")} hint={t("Hell, dunkel oder so, wie dein Computer eingestellt ist.", "Light, dark, or whatever your computer uses.")}>
        <Choice<Look> label={t("Darstellung", "Appearance")} value={s.look} onPick={(look) => set({ look })} options={[["system", system], ["light", t("Hell", "Light")], ["dark", t("Dunkel", "Dark")]]} />
      </Row>
      <Row title={t("Schriftgrösse", "Text size")} hint={t("Gross macht alles in der App etwas grösser.", "Large makes everything in the app a little bigger.")}>
        <Choice label={t("Schriftgrösse", "Text size")} value={s.large ? "large" : "normal"} onPick={(v) => set({ large: v === "large" })} options={[["normal", "Normal"], ["large", t("Gross", "Large")]]} />
      </Row>
      <Row title={t("Name deines Agenten", "Name of your agent")} hint={t("Steht über dem Auftrag bei «Geräte».", "Shown above the request under “Devices”.")}>
        <input aria-label={t("Name deines Agenten", "Name of your agent")} value={agent} placeholder={t("z. B. Hermes", "e.g. Hermes")} onChange={(e) => onAgent(e.target.value)} />
      </Row>
      <Row title={t("Im Hintergrund", "In the background")} hint={t("Das Symbol in der Taskleiste zeigt, welche Computer online sind. Nicht jedes Linux zeigt solche Symbole an.", "The icon in the taskbar shows which computers are online. Not every Linux shows such icons.")}>
        <label className="check"><input type="checkbox" checked={s.background} onChange={() => set({ background: !s.background })} />{t("Weiterlaufen, wenn ich das Fenster schliesse", "Keep running when I close the window")}</label>
      </Row>
      <Row title={t("Geräteliste", "Device list")} hint={t("Übernimm die Geräte von einem anderen Computer, statt sie neu einzugeben.", "Copy the devices from another computer instead of entering them again.")}>
        <button onClick={onImport}>{t("Von einem anderen Computer holen", "Get from another computer")}</button>
      </Row>
      <section className="about">
        <div className="top">
          <div><h2>Visual Connect {u.version}</h2><p className="muted" role="status">{u.error || (u.percent !== null ? t(`Wird geladen: ${u.percent} %`, `Downloading: ${u.percent}%`) : u.status)}</p></div>
          {u.update ? <button className="primary" disabled={blocked || u.percent !== null} onClick={u.install}>{t("Jetzt aktualisieren", "Update now")}</button>
            : <button className="primary" disabled={u.looking} onClick={() => u.look(true)}>{t("Nach Updates suchen", "Check for updates")}</button>}
        </div>
        <p className="muted">{t("Die App sucht auch selbst nach Updates, beim Start und alle sechs Stunden. Installiert wird nur, wenn du zustimmst.", "The app also checks by itself, at startup and every six hours. It installs only when you agree.")}</p>
        <div className="row links">
          <button className="link" onClick={() => open(`${PAGE}/releases`)}>{t("Was ist neu?", "What’s new?")}</button>
          <button className="link" onClick={() => open(PAGE)}>{t("GitHub-Seite", "GitHub page")}</button>
          <button className="link" onClick={() => open(`${PAGE}/issues/new`)}>{t("Fehler melden", "Report a problem")}</button>
          <button className="link" onClick={copyInfo}>{copied ? t("Kopiert", "Copied") : t("Infos kopieren", "Copy app info")}</button>
        </div>
      </section>
    </main>
  );
}
