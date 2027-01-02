import { useSyncExternalStore } from "react";
import { call, on, type Boot, type Entry, type Erase, type Erased, type Queue, type Settings, type Site, type Update } from "./api";

function store<T>(value: T) {
  const subs = new Set<() => void>();
  return {
    get: () => value,
    set(next: T | ((v: T) => T)) { value = typeof next === "function" ? (next as (v: T) => T)(value) : next; subs.forEach(f => f()); },
    use: () => useSyncExternalStore(cb => { subs.add(cb); return () => { subs.delete(cb); }; }, () => value),
  };
}

export type Open = { site: Site; path: string; home: string; entries: Entry[] };
/** Una columna de la pantalla de archivos: un dispositivo, o esta PC si `src` es null. */
export type Col = { key: number; src: string | null; /** Carpeta de esta PC para empezar. */ start?: string; /** Carpeta a la que hay que ir, y qué dejar elegido ahí. */ go?: { path: string; select?: string } };
export type LogLine = { id: number; site: string; kind: string; text: string; at: Date };

export const sites = store<Site[]>([]);
export const settings = store<Settings | null>(null);
export const boot = store<Boot | null>(null);
/** Dispositivos conectados, en orden de apertura. */
export const open = store<Open[]>([]);
/** Lo que está en pantalla, de izquierda a derecha. */
export const cols = store<Col[]>([]);
/** Lo que muestra cada columna ahora. */
export const views = store<Record<number, { path: string; entries: Entry[] }>>({});
let nextCol = 1;
/** Suma una columna. Esta PC va siempre primera. */
export function addCol(src: string | null, over: Partial<Col> = {}) {
  const col = { key: nextCol++, src, ...over };
  cols.set(v => (src ? [...v, col] : [col, ...v]));
}
export const dropCol = (key: number) => cols.set(v => v.filter(c => c.key !== key));
/** Muestra un lugar: si ya está en pantalla lo usa, y si no lo suma. La primera vez pone también esta PC. */
export function showPlace(src: string | null, go?: Col["go"], start?: string) {
  if (!cols.get().length && src) addCol(null, { start });
  const there = cols.get().find(c => c.src === src);
  if (!there) return addCol(src, { go });
  if (go) cols.set(v => v.map(c => (c.key === there.key ? { ...c, go: { ...go } } : c)));
}
export const online = store<Record<string, boolean>>({});
export const queue = store<Queue>({ jobs: [], paused: false, speed: 0, left: 0, waiting: 0, running: 0, ask: 0, done: 0, errors: 0 });
/** Borrados en marcha. `told`: ya lleva un rato, conviene mostrarlo abajo. */
export const erases = store<(Erase & { told: boolean; stopping?: boolean })[]>([]);
on<Erase>("erase", e => erases.set(v => (e.over ? v.filter(x => x.id !== e.id) : v.map(x => (x.id === e.id ? { ...x, ...e, told: true } : x)))));
let nextErase = 1;
/** Borra en un dispositivo. Se puede seguir usando el programa mientras tanto. */
export async function erase(site: string, paths: { path: string; dir: boolean }[]) {
  const id = `b${nextErase++}`;
  erases.set(v => [...v, { id, site, paths: paths.map(p => p.path), counted: false, found: 0, gone: 0, over: false, told: false }]);
  try { return await call<Erased>("erase", { id: site, task: id, paths }); } finally { erases.set(v => v.filter(x => x.id !== id)); }
}
export const stopErase = (id: string) => { erases.set(v => v.map(x => (x.id === id ? { ...x, stopping: true } : x))); return call("erase_cancel", { task: id }); };
/** Cuánto lleva, de 0 a 100. Mientras cuenta todavía no se sabe. */
export const erasedPct = (e: Erase) => (e.counted && e.found ? Math.min(100, (e.gone / e.found) * 100) : null);

/** Versión nueva para ofrecer. */
export const update = store<Update | null>(null);
export const logs = store<LogLine[]>([]);

let line = 0;
let pending: LogLine[] = [];
on<Omit<LogLine, "id" | "at">>("log", l => {
  pending.push({ ...l, id: ++line, at: new Date() });
  // Miles de archivos generan miles de líneas: se agrupan para no frenar la ventana.
  if (pending.length === 1) setTimeout(() => { const add = pending; pending = []; logs.set(v => [...v, ...add].slice(-1500)); }, 120);
});
on<Queue>("queue", queue.set);

export async function start() {
  const b = await call<Boot>("boot");
  // Hasta la 0.2.0 se abría siempre la Descargas del perfil, aunque Windows usara otra: esa carpeta recordada se olvida una vez.
  if (!localStorage.getItem("lapiftp.descargas")) {
    for (const key of Object.keys(localStorage)) if (b.old_home && key.startsWith("lapiftp.local.") && localStorage.getItem(key)?.toLowerCase() === b.old_home.toLowerCase()) localStorage.removeItem(key);
    localStorage.setItem("lapiftp.descargas", "1");
  }
  boot.set(b);
  sites.set(b.sites);
  settings.set(b.settings);
}
export async function saveSettings(change: Partial<Settings>) {
  const next = { ...settings.get()!, ...change };
  settings.set(next);
  await call("settings_save", { settings: next });
}
/** Guarda las carpetas favoritas de un dispositivo. En una conexión rápida quedan en memoria hasta que lo guardes. */
export async function saveFolders(id: string, folders: string[]) {
  const saved = sites.get().find(s => s.id === id);
  open.set(v => v.map(o => (o.site.id === id ? { ...o, site: { ...o.site, folders } } : o)));
  if (saved) sites.set((await call<{ sites: Site[] }>("site_save", { site: { ...saved, folders, password: null } })).sites);
}
export async function probe() { online.set(await call<Record<string, boolean>>("probe")); }
export const siteName = (id: string) => open.get().find(o => o.site.id === id)?.site.name ?? sites.get().find(s => s.id === id)?.name ?? "";
