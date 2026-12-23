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
export interface Data { devices: Device[]; agent: string; pins: Pins }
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
export interface Order { direction: "send" | "fetch"; sources: { dir: string; name: string }[]; target: string; overwrite: boolean }
export interface Progress { file: string; doneBytes: number; totalBytes: number }
export type Report =
  | { kind: "done"; files: number; skipped: number }
  | { kind: "exists"; names: string[] }
  | { kind: "cancelled"; files: number };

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
