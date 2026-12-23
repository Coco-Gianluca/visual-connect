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
export interface Data { devices: Device[]; agent: string }
export interface CheckResult { id: string; status: Status; osGuess: string | null }
export interface Found { name: string; host: string; user: string; port: number; osGuess: string | null; saved: boolean }
export interface SearchResult { computers: Found[]; network: boolean }
export interface Peer { host: string; user: string; active: boolean; lastSeen: string | null }

export const loadData = () => invoke<Data>("load_data");
export const saveData = (data: Data) => invoke<void>("save_data", { data });
export const searchComputers = (knownHosts: string[]) => invoke<SearchResult>("search_computers", { knownHosts });
export const listPeers = () => invoke<Peer[]>("list_peers");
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
export interface Entry { name: string; isDir: boolean; size: number; hidden: boolean }
export interface Listing { path: string; parent: string | null; entries: Entry[] }
export interface Order { direction: "send" | "fetch"; localDir: string; remoteDir: string; names: string[]; overwrite: boolean }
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
