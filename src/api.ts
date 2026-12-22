import { invoke } from "@tauri-apps/api/core";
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

export const loadData = () => invoke<Data>("load_data");
export const saveData = (data: Data) => invoke<void>("save_data", { data });
export const searchComputers = (knownHosts: string[]) => invoke<SearchResult>("search_computers", { knownHosts });
export const copy = (text: string) => writeText(text);
export const checkDevices = (devices: Device[]) =>
  invoke<CheckResult[]>("check_devices", {
    targets: devices.map(({ id, host, port }) => ({ id, host, port })),
  });
