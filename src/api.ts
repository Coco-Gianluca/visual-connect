import { Channel, invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";

export type Status = "online" | "sshOff" | "offline";
export interface Device {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  os: string;
  lastSeen: number | null;
}
/** Schnellzugriff: Ordner je Gerät, «local» steht für diesen Computer. */
export type Pins = Record<string, string[]>;
export type Lang = "system" | "de" | "en";
export type Look = "system" | "light" | "dark";
export interface Settings { lang: Lang; look: Look; large: boolean; background: boolean }
/** Ein Eintrag im Verlauf. Mit `order` lässt sich eine unterbrochene Übertragung fortsetzen. */
export interface Past {
  id: string; time: number; kind: "send" | "fetch" | "phone"; device: string; deviceId: string;
  names: string[]; files: number; target: string; state: "done" | "stopped"; error?: string; rest?: string | null; order?: Order;
}
export interface Data { devices: Device[]; agent: string; pins: Pins; settings: Settings; history: Past[] }
export interface CheckResult { id: string; status: Status; osGuess: string | null }
export interface Found { name: string; host: string; user: string; port: number; osGuess: string | null; saved: boolean }
export interface SearchResult { computers: Found[]; peers: Peer[]; network: boolean }
export interface Peer { host: string; name: string; login: string; active: boolean; lastSeen: string | null }

export const loadData = () => invoke<Data>("load_data");
export const saveData = (data: Data) => invoke<void>("save_data", { data });
export const searchComputers = (knownHosts: string[]) => invoke<SearchResult>("search_computers", { knownHosts });
export const copy = (text: string) => writeText(text);
export const checkDevices = (devices: Device[]) =>
  invoke<CheckResult[]>("check_devices", {
    targets: devices.map(({ id, host, port }) => ({ id, host, port })),
  });

// ---------- Anmelden und Dateien ----------

export type Outcome =
  | { kind: "ready" }
  | { kind: "confirmHost"; fingerprint: string; changed: boolean }
  | { kind: "needPassword"; wrong: boolean; allowed: boolean; lockedKey: boolean };
export interface Entry { name: string; isDir: boolean; size: number; hidden: boolean; modified: number | null }
export interface Hit extends Entry { dir: string }
export interface SearchEnd { capped: boolean; denied: number }
export interface Listing { path: string; parent: string | null; select: string | null; entries: Entry[] }
export interface Order { direction: "send" | "fetch"; sources: { dir: string; name: string }[]; target: string; overwrite: boolean; resume?: boolean }
export interface Progress { file: string; doneBytes: number; totalBytes: number }
export type Report =
  | { kind: "done"; files: number; skipped: number }
  | { kind: "exists"; names: string[] }
  | { kind: "stopped"; files: number; error: string | null; rest: string | null };

export const connect = ({ id, host, port, user }: Device, password: string | null, trust: string | null) =>
  invoke<Outcome>("connect", { login: { id, host, port, user }, password, trust });
export const setupKey = (id: string) => invoke<void>("setup_key", { id });
export const listLocal = (path: string | null) => invoke<Listing>("list_local", { path });
export const listRemote = (id: string, path: string | null) => invoke<Listing>("list_remote", { id, path });
export const cancelTransfer = () => invoke<void>("cancel_transfer");
export function transfer(id: string, order: Order, onProgress: (p: Progress) => void) {
  const progress = new Channel<Progress>();
  progress.onmessage = onProgress;
  return invoke<Report>("transfer", { id, order, progress });
}

/** Treffer kommen laufend über `onHits`. Eine neue Suche auf derselben Seite beendet die alte. */
export function searchFiles(id: string | null, path: string, text: string, hidden: boolean, onHits: (h: Hit[]) => void) {
  const hits = new Channel<Hit[]>();
  hits.onmessage = onHits;
  return invoke<SearchEnd>("search_files", { id, path, text, hidden, hits });
}
export const stopSearch = (remote: boolean) => invoke<void>("stop_search", { remote });

// ---------- Dieser Computer ----------

export interface Own {
  name: string; os: string; user: string; address: string | null; more: string[]; network: string | null;
  ssh: "on" | "off" | "missing"; autostart: boolean | null; canSwitch: boolean;
}
export type OwnTask = "on" | "off" | "autostartOn" | "autostartOff" | "install";
export const ownInfo = () => invoke<Own>("own_info");
export const ownChange = (task: OwnTask) => invoke<Own>("own_change", { task });

/** Darf der andere Computer auf diesen zugreifen? */
export const accessState = (id: string) => invoke<boolean>("access_state", { id });
export const accessChange = (id: string, allow: boolean) => invoke<void>("access_change", { id, allow });

// ---------- Dateien verwalten. Ohne `id` ist dieser Computer gemeint ----------

export const makeFolder = (id: string | null, dir: string, name: string) => invoke<void>("make_folder", { id, dir, name });
export const renameFile = (id: string | null, dir: string, old: string, name: string) => invoke<void>("rename_file", { id, dir, old, new: name });
export const deleteFiles = (id: string | null, items: { dir: string; name: string }[]) => invoke<void>("delete_files", { id, items });
export const discardRest = (id: string | null, rest: string) => invoke<void>("discard_rest", { id, rest });
export interface Dropped { dir: string; name: string; isDir: boolean; size: number }
export const describeFiles = (paths: string[]) => invoke<Dropped[]>("describe_files", { paths });

// ---------- Geräte ----------

export const findMoved = (host: string, port: number, used: string[]) => invoke<string | null>("find_moved", { host, port, used });
export const remoteDevices = (id: string) => invoke<Device[]>("remote_devices", { id });
export interface Message { id: string; from: string; text: string; time: number }
export const sendText = (id: string, text: string) => invoke<void>("send_text", { id, text });
export const messages = () => invoke<Message[]>("messages");
export const dismissMessage = (id: string) => invoke<void>("dismiss_message", { id });
export const openLink = (url: string) => invoke<void>("open_link", { url });

// ---------- App ----------

export const applySettings = (english: boolean, background: boolean) => invoke<void>("apply_settings", { english, background });
export const trayStatus = (title: string, lines: string[]) => invoke<void>("tray_status", { title, lines });

// ---------- Mobilgeräte ----------

export interface Received { id: string; name: string; size: number; path: string | null; text: string | null; time: number }
export interface Phone {
  id: string; name: string; system: string; connected: boolean; lastSeen: number; folder: string;
  items: { id: string; name: string; size: number; text: string | null; taken: boolean }[];
  received: Received[]; uploads: { name: string; size: number; done: number }[];
}
export interface Pairing { code: string[]; url: string; seconds: number; ask: { code: string; system: string; known: string | null } | null }
export interface PhoneInfo { phones: Phone[]; pairing: Pairing | null }
export const phoneInfo = () => invoke<PhoneInfo>("phone_info");
export const phonePair = (on: boolean) => invoke<void>("phone_pair", { on });
export const phoneAnswer = (allow: boolean, known: string | null, name: string) => invoke<string | null>("phone_answer", { allow, known, name });
export const phoneRemove = (id: string) => invoke<void>("phone_remove", { id });
export const phoneOffer = (id: string, paths: string[], text: string | null) => invoke<void>("phone_offer", { id, paths, text });
export const phoneForget = (item: string) => invoke<void>("phone_forget", { item });
export const phoneClear = (id: string, received: boolean) => invoke<void>("phone_clear", { id, received });
export const phoneOpen = (id: string, item: string | null) => invoke<void>("phone_open", { id, item });
