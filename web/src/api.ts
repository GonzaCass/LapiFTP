export type Protocol = "auto" | "ftp" | "ftpes" | "ftps" | "sftp";
export type Site = {
  id: string; name: string; kind: string; image: string | null; color: string; group: string; protocol: Protocol; host: string; hostname: string; keep_ip: boolean; port: number; user: string;
  auth: "password" | "ask" | "key" | "anonymous"; key_path: string; local_dir: string; remote_dir: string; max_transfers: number; single_connection: boolean;
  active_mode: boolean; encoding: "auto" | "utf8" | "latin1"; legacy: boolean; notes: string; favorite: boolean; folders: string[]; last_used: number; has_password: boolean; temporary?: boolean;
};
export type Settings = {
  theme: "auto" | "dark" | "light"; max_transfers: number; limit_down: number; limit_up: number; conflict: Policy; show_hidden: boolean; editor: string; edit_auto_upload: boolean;
  check_online: boolean; local_dir: string; folder_sizes: boolean; folders: string[];
};
export type Policy = "ask" | "overwrite" | "newer" | "resume" | "skip" | "rename";
export type Entry = { name: string; dir: boolean; link: boolean; size: number; mtime: number | null; perm: string | null };
export type Trust = { host: string; kind: "tls" | "ssh"; fingerprint: string; previous: string | null; reason: string };
export type Boot = { sites: Site[]; settings: Settings; home: string; old_home: string | null; drives: string[]; connected: string[]; filezilla: boolean; pending: Record<string, number> };
export type Update = { available: boolean; version: string; notes: string };
export type Job = {
  id: number; site: string; up: boolean; dir: boolean; name: string; local: string; remote: string; /** De un dispositivo a otro: a cuál y con qué ruta. */ to: string | null; target: string; size: number; done: number; error: string | null; speed: number; tries: number;
  state: "waiting" | "running" | "ask" | "done" | "skipped" | "error"; existing: { size: number; mtime: number | null; new_size: number; new_mtime: number | null } | null;
};
export type Queue = { jobs: Job[]; paused: boolean; speed: number; left: number; waiting: number; running: number; ask: number; done: number; errors: number };
/** Un borrado en marcha en un dispositivo. */
export type Erase = { id: string; site: string; paths: string[]; /** Ya se sabe cuánto hay. */ counted: boolean; found: number; gone: number; over: boolean };
export type Erased = { found: number; gone: number; failed: number; cancelled: boolean; error: string | null };
export type Found = Site & { locked: boolean; already: boolean };

export class Failure extends Error {
  constructor(message: string, public kind: "error" | "lost" | "login" | "trust", public trust?: Trust) { super(message); }
}

declare global {
  interface Window {
    __lapiReply?: (r: { id: number; ok: boolean; data?: unknown; error?: { message: string; kind: Failure["kind"]; trust?: Trust } }) => void;
    __lapiEvent?: (name: string, data: unknown) => void;
  }
}

let next = 1;
const waiting = new Map<number, { ok: (v: never) => void; fail: (e: Failure) => void }>();
const listeners = new Map<string, Set<(data: never) => void>>();

window.__lapiReply = r => {
  const w = waiting.get(r.id);
  waiting.delete(r.id);
  if (r.ok) w?.ok(r.data as never);
  else w?.fail(new Failure(r.error?.message ?? "Falló la operación.", r.error?.kind ?? "error", r.error?.trust));
};
window.__lapiEvent = (name, data) => listeners.get(name)?.forEach(f => f(data as never));

export function call<T = null>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  return new Promise<T>((ok, fail) => {
    const id = next++;
    waiting.set(id, { ok: ok as (v: never) => void, fail });
    window.ipc?.postMessage(JSON.stringify({ id, cmd, args }));
  });
}
export function on<T>(name: string, f: (data: T) => void) {
  const set = listeners.get(name) ?? new Set();
  listeners.set(name, set);
  set.add(f as (data: never) => void);
  return () => { set.delete(f as (data: never) => void); };
}

export const PROTOCOLS: Record<Protocol, { name: string; port: number; help: string }> = {
  auto: { name: "FTP automático", port: 21, help: "Cifra la conexión si el servidor lo permite; si no, sigue sin cifrar." },
  ftp: { name: "FTP simple", port: 21, help: "Sin cifrar. Es lo que usan las consolas; conviene solo dentro de tu red." },
  ftpes: { name: "FTPS", port: 21, help: "FTP siempre cifrado (TLS explícito). Si el servidor no puede, no se conecta." },
  ftps: { name: "FTPS implícito", port: 990, help: "Cifrado desde el primer momento. Lo piden algunos servidores viejos." },
  sftp: { name: "SFTP", port: 22, help: "Por SSH, siempre cifrado. Para Linux, Raspberry, NAS y servidores." },
};

/** Cómo se muestra su dirección: por nombre si se guardó así. */
export const hostOf = (s: Site) => s.hostname || s.host;

export const blankSite = (over: Partial<Site> = {}): Site => ({
  id: "", name: "", kind: "pc", image: null, color: "", group: "", protocol: "auto", host: "", hostname: "", keep_ip: false, port: 21, user: "", auth: "password", key_path: "", local_dir: "", remote_dir: "",
  max_transfers: 2, single_connection: false, active_mode: false, encoding: "auto", legacy: false, notes: "", favorite: false, folders: [], last_used: 0, has_password: false, ...over,
});

/** `sftp://usuario:clave@equipo:puerto/carpeta`, `equipo:2121` o solo la dirección. */
export function parseAddress(text: string): { site: Site; password: string } | null {
  const m = /^(?:(ftp|ftps|ftpes|sftp):\/\/)?(?:([^@/\s]*)@)?(\[[0-9a-f:]+\]|[^:/\s@]+)(?::(\d{1,5}))?(\/.*)?$/i.exec(text.trim());
  if (!m) return null;
  const [, scheme, login, host, portText, dir] = m;
  const port = portText ? +portText : 0;
  if (port > 65535) return null;
  const protocol = (scheme?.toLowerCase() ?? (port === 22 ? "sftp" : port === 990 ? "ftps" : "auto")) as Protocol;
  const plain = (s: string) => { try { return decodeURIComponent(s); } catch { return s; } };
  const [user = "", ...rest] = (login ?? "").split(":");
  return {
    site: blankSite({ name: host, host, protocol, port: port || PROTOCOLS[protocol].port, user: plain(user), auth: user ? "password" : protocol === "sftp" ? "password" : "anonymous", remote_dir: dir && dir !== "/" ? plain(dir) : "", kind: "server" }),
    password: plain(rest.join(":")),
  };
}
