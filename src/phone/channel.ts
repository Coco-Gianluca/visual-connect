import { xchacha20poly1305 } from "@noble/ciphers/chacha.js";

/**
 * Verschlüsselte Nachrichten an den Computer, Gegenstück zu `phone.rs`.
 * Die Verschlüsselung des Browsers gibt es nur auf https-Seiten, darum kommt sie hier aus einer Bibliothek.
 */
export interface Keys { id: Uint8Array; key: Uint8Array }
type Head = Record<string, any>;
export class Refused extends Error {}
export class Failed extends Error {}

const TO_COMPUTER = 1;
const TO_PHONE = 2;

export function fromText(text: string): Uint8Array {
  const raw = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(raw, (c) => c.charCodeAt(0));
}
export function randomText(n: number) {
  return btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(n)))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=/g, "");
}
function join(...parts: Uint8Array[]) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

export async function ask(keys: Keys, head: Head, body: Uint8Array = new Uint8Array()): Promise<{ head: Head; body: Uint8Array }> {
  const json = new TextEncoder().encode(JSON.stringify(head));
  const length = new Uint8Array(4);
  new DataView(length.buffer).setUint32(0, json.length, true);
  const nonce = crypto.getRandomValues(new Uint8Array(24));
  const sealed = xchacha20poly1305(keys.key, nonce, join(Uint8Array.of(TO_COMPUTER), keys.id)).encrypt(join(length, json, body));
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), 60_000);
  try {
    const r = await fetch("/m", { method: "POST", body: join(keys.id, nonce, sealed) as BodyInit, signal: stop.signal });
    if (r.status === 403) throw new Refused();
    if (!r.ok) throw new Error(String(r.status));
    const answer = new Uint8Array(await r.arrayBuffer());
    const plain = xchacha20poly1305(keys.key, answer.slice(0, 24), join(Uint8Array.of(TO_PHONE), keys.id, nonce)).decrypt(answer.subarray(24));
    const n = new DataView(plain.buffer, plain.byteOffset).getUint32(0, true);
    const h = JSON.parse(new TextDecoder().decode(plain.subarray(4, 4 + n))) as Head;
    if (h.error) throw new Failed(h.error);
    return { head: h, body: plain.subarray(4 + n) };
  } finally { clearTimeout(timer); }
}

/** Hält die Anmeldung offen. Nach einem Neustart der App am Computer meldet sie sich still neu an. */
export class Channel {
  private token = "";
  private opening: Promise<void> | null = null;
  computer = "";
  chunk = 1024 * 1024;
  constructor(private keys: Keys, private system: string) {}

  async open() {
    this.opening ??= ask(this.keys, { op: "open", system: this.system })
      .then(({ head }) => { this.token = head.token; this.computer = head.computer; this.chunk = head.chunk; })
      .finally(() => { this.opening = null; });
    return this.opening;
  }
  async call(head: Head, body?: Uint8Array) {
    for (let i = 0; ; i++) {
      if (!this.token) await this.open();
      const r = await ask(this.keys, { ...head, token: this.token }, body);
      if (r.head.state !== "reopen") return r;
      this.token = "";
      if (i > 2) throw new Error("reopen");
    }
  }
}
