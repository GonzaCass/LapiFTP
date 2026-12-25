import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { call, on, type Entry } from "./api";

/** Lo que ocupa una carpeta. `partial`: hubo algo adentro que no se pudo leer. */
export type Size = { size: number; done: boolean; partial: boolean };
export type Space = { free: number; total: number | null };
type Kept = Size & { /** Algo cambió adentro: hay que volver a medirla. */ old?: boolean };

let scans = 0;
/** En Linux estas carpetas de la raíz son del sistema, no archivos guardados. */
const VIRTUAL = ["proc", "sys", "dev"];

/** Mide las carpetas a la vista de un panel y el espacio de su disco. */
export function useSizes(pane: string, id: string, local: boolean, path: string, entries: Entry[], auto: boolean) {
  const sep = local ? "\\" : "/";
  const kept = useRef(new Map<string, Kept>());
  const running = useRef<{ scan: number; path: string } | null>(null);
  const [version, redraw] = useState(0);
  const [space, setSpace] = useState<Space | null | undefined>(undefined);
  /** Cambia cuando pasó un rato sin novedades: recién ahí se vuelve a medir lo que cambió. */
  const [again, setAgain] = useState(0);
  // Un panel puede pasar a mostrar otro equipo: lo medido se guarda por equipo.
  const root = local ? "" : `${id}:`;
  const base = root + (path.endsWith(sep) ? path : path + sep);

  const stop = useCallback(() => {
    if (!running.current) return;
    running.current = null;
    kept.current.forEach((v, k) => { if (!v.done) kept.current.delete(k); });
    redraw(v => v + 1);
    call("sizes", { pane, id, local, path: "", names: [], scan: ++scans }).catch(() => {});
  }, [pane, id, local]);

  const measure = useCallback((names: string[]) => {
    if (!names.length) return;
    stop();
    const scan = ++scans;
    running.current = { scan, path: base };
    for (const n of names) kept.current.set(base + n, { size: kept.current.get(base + n)?.size ?? 0, done: false, partial: false });
    redraw(v => v + 1);
    const end = () => { if (running.current?.scan !== scan) return false; stop(); return true; };
    // Al terminar se sigue con lo que haya quedado sin medir. Si falló no: volvería a fallar sin parar.
    call("sizes", { pane, id, local, path, names, scan }).then(() => { const some = names.some(n => kept.current.get(base + n)?.done); if (end() && some) setAgain(n => n + 1); }, end);
  }, [pane, id, local, path, base, stop]);

  useEffect(() => on<{ site: string; local: boolean; scan: number; sizes: Record<string, Size> }>("sizes", r => {
    const now = running.current;
    if (r.site !== id || r.local !== local || now?.scan !== r.scan) return;
    for (const [name, s] of Object.entries(r.sizes)) kept.current.set(now.path + name, { ...s, old: kept.current.get(now.path + name)?.old });
    redraw(v => v + 1);
  }), [id, local]);

  const folders = useMemo(() => {
    const names = entries.filter(e => e.dir && !e.link).map(e => e.name).sort((a, b) => a.localeCompare(b, "es", { numeric: true }));
    return path === "/" && VIRTUAL.every(v => names.includes(v)) ? names.filter(n => !VIRTUAL.includes(n)) : names;
  }, [entries, path]);

  const last = useRef("");
  useEffect(() => {
    if (!auto) return;
    const key = `${base}|${again}`;
    const all = last.current !== key;
    last.current = key;
    const missing = folders.filter(n => { const k = kept.current.get(base + n); return !k || !k.done || (k.old && all); });
    if (missing.every(n => kept.current.get(base + n)?.done === false && !(all && kept.current.get(base + n)?.old))) return;
    measure(missing);
  }, [auto, folders, path, base, again, measure]);
  // Al irse a otra carpeta, o al apagarlo, no se sigue midiendo.
  useEffect(() => stop, [path, auto, stop]);

  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  /** Avisa que cambió algo en `where`: afecta a las carpetas que lo contienen y, con `below`, a todo lo de adentro. */
  const changed = useCallback((where: string, below: boolean, wait = 200) => {
    const at = root + (where.endsWith(sep) ? where : where + sep);
    kept.current.forEach((v, k) => { if (at.startsWith(k + sep) || (below && (k + sep).startsWith(at))) v.old = true; });
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setAgain(n => n + 1), wait);
  }, [sep, root]);

  // El espacio se pide de a uno: con una sola conexión podría estar esperando a una transferencia.
  const asking = useRef<{ next: string | null } | null>(null);
  const current = useRef(root);
  current.current = root;
  useEffect(() => { asking.current = null; setSpace(undefined); }, [root]);
  const ask = useCallback(async (where: string) => {
    if (asking.current) { asking.current.next = where; return; }
    const me = (asking.current = { next: where as string | null });
    while (me.next) {
      const p = me.next;
      me.next = null;
      const r = await call<Space | null>("space", { id, local, path: p }).catch(() => undefined);
      if (current.current !== root) return;
      if (!me.next && r !== undefined) setSpace(r);
    }
    if (asking.current === me) asking.current = null;
  }, [id, local, root]);
  useEffect(() => { if (path) ask(path); }, [path, entries, ask]);

  const sizes = useMemo(() => new Map(folders.flatMap((n): [string, Size][] => { const s = kept.current.get(base + n); return s ? [[n, s]] : []; })), [folders, base, version]);
  return { sizes, space, measure, changed };
}
