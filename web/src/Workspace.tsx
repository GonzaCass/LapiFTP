import { Columns2, GitCompareArrows, Laptop, Pencil, Plus, Unplug } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { call, on, type Entry, type Site } from "./api";
import { canMove, Column, inside, toPlace, type Handle, type Moving, type Spot } from "./Column";
import { DeviceIcon } from "./devices";
import { confirm, toast, toastError } from "./kit/feedback";
import { cn, plural } from "./kit/lib";
import { Button } from "./kit/ui";
import { useMenu, type MenuItem } from "./Menu";
import { folderName, same, type Mark } from "./Pane";
import { addCol, cols, dropCol, open, sites, views } from "./state";

export async function disconnect(id: string) {
  const jobs = await call<{ jobs: { site: string; to: string | null; state: string }[] }>("queue_now").catch(() => ({ jobs: [] }));
  const busy = jobs.jobs.filter(j => (j.site === id || j.to === id) && ["waiting", "running", "ask"].includes(j.state)).length;
  if (busy && !(await confirm({ title: "Hay transferencias en curso", body: `Si te desconectás, se cancelan ${plural(busy, "transferencia", "transferencias")}.`, ok: "Desconectar igual", danger: true }))) return;
  cols.set(v => v.filter(c => c.src !== id));
  open.set(v => v.filter(o => o.site.id !== id));
  call("disconnect", { id }).catch(() => {});
}

const LEGEND = [["bg-ok", "Solo está de ese lado"], ["bg-primary", "Más nuevo"], ["bg-warn", "Más viejo"], ["bg-bad", "Tamaño distinto"]];

/** Todos los lugares abiertos, uno al lado del otro. Se copia arrastrando de cualquiera a cualquiera. */
export function Workspace({ active, onShow, onEdit }: { active: boolean; /** Suma un dispositivo a la pantalla, conectándolo si hace falta. */ onShow: (s: Site) => void; onEdit: (s: Site) => void }) {
  const list = cols.use();
  const opened = open.use();
  const saved = sites.use();
  const seen = views.use();
  const handles = useRef(new Map<number, Handle>());
  const [drop, setDrop] = useState<{ key: number; folder: string | null } | null>(null);
  const [moving, setMoving] = useState<Moving | null>(null);
  const [ghost, setGhost] = useState<{ x: number; y: number; text: string; hint: string } | null>(null);
  const [compare, setCompare] = useState(false);
  const [using, setUsing] = useState(0);
  const menu = useMenu();
  const register = useCallback((key: number, h: Handle | null) => { if (h) handles.current.set(key, h); else handles.current.delete(key); }, []);
  const now = useRef(active);
  now.current = active;

  /** Copia a la carpeta abierta de otra columna, o a `folder`. */
  const pass = (from: Handle, items: Entry[], src: string | null, folder: string) => {
    const dir = from.path();
    if (!from.src && !src) return;
    const what = items.map(e => ({ path: inside(dir, e.name, !from.src), dir: e.dir, size: e.size, mtime: e.mtime }));
    (from.src && src ? call<number>("relay", { id: from.src, to: src, items: what, dest: folder, policy: null }) : call<number>("enqueue", { id: from.src ?? src, up: !from.src, items: what, dest: folder, policy: null })).catch(toastError);
  };
  const send = (from: number, items: Entry[], at: Spot, to?: number) => {
    const a = handles.current.get(from);
    const others = cols.get().filter(c => c.key !== from).map(c => handles.current.get(c.key)).filter(h => !!h);
    if (!a || !items.length) return;
    if (!others.length) return toast("Agregá otro equipo a la pantalla para copiarle archivos.");
    const go = (h: Handle) => pass(a, items, h.src, h.path());
    const target = to === undefined ? (others.length === 1 ? others[0] : null) : others.find(h => h.key === to);
    if (target) return go(target);
    menu.show(at, others.map(h => ({ label: `Copiar a ${toPlace(h.src)} (${folderName(h.path())})`, icon: placeIcon(h.src), run: () => go(h) })));
  };
  const placeIcon = (src: string | null) => { const s = open.get().find(o => o.site.id === src)?.site; return s ? <DeviceIcon site={s} size="sm" className="size-6 rounded-md" /> : <span className="grid size-6 place-items-center"><Laptop className="size-4 text-muted" /></span>; };

  /** Lleva cosas a otra carpeta del mismo equipo. */
  const relocate = async (src: string | null, dir: string, names: string[], to: string, undo = false) => {
    const paths = names.map(n => inside(dir, n, !src));
    const twins = () => [...handles.current.values()].filter(h => h.src === src);
    twins().forEach(h => h.busy());
    setMoving(null);
    try {
      if (src) await call("remote", { id: src, op: { op: "move", paths, dir: to } }); else await call("move", { paths, dir: to });
      const text = names.length === 1 ? `«${names[0]}» ahora está` : `${plural(names.length, "elemento", "elementos")} ahora están`;
      toast(undo ? "Quedó donde estaba." : `${text} en ${folderName(to)}.`, "ok", undo ? undefined : { label: "Deshacer", run: () => { relocate(src, to, names, dir, true); } });
    } catch (e) { toastError(e); }
    twins().forEach(h => { h.changed([...paths, ...names.map(n => inside(to, n, !src))]); h.refresh(); });
  };

  /** Qué hay debajo del puntero: la columna y, si corresponde, la carpeta. */
  const under = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y);
    const key = Number((el?.closest("[data-pane]") as HTMLElement | null)?.dataset.pane);
    const h = handles.current.get(key);
    return h ? { h, folder: (el?.closest("[data-drop]") as HTMLElement | null)?.dataset.drop ?? null } : null;
  };
  const underNow = useRef(under);
  underNow.current = under;

  const drag = (key: number, items: Entry[], start: PointerEvent) => {
    const from = handles.current.get(key);
    if (!from) return;
    const text = items.length === 1 ? items[0].name : plural(items.length, "elemento", "elementos");
    const dir = from.path();
    const names = items.map(e => e.name);
    let hover = 0;
    let hovered = "";
    /** Lo que pasaría al soltar ahí. En la misma columna se mueve; en otra se copia. */
    const plan = (x: number, y: number) => {
      const at = under(x, y);
      if (!at) return null;
      const folder = at.folder ?? at.h.path();
      if (at.h.key === key) return canMove(from.src, dir, names, folder) ? { ...at, kind: "move" as const, dest: folder } : null;
      return at.h.src || from.src ? { ...at, kind: "copy" as const, dest: folder } : null;
    };
    const move = (ev: globalThis.PointerEvent) => {
      const p = plan(ev.clientX, ev.clientY);
      setGhost({ x: ev.clientX, y: ev.clientY, text, hint: p ? `${p.kind === "copy" ? `Copiar a ${toPlace(p.h.src)}` : "Mover"}, en ${folderName(p.dest)}` : "" });
      setDrop(p ? { key: p.h.key, folder: p.folder } : null);
      const spot = p?.folder ? `${p.h.key}|${p.folder}` : "";
      if (spot === hovered) return;
      hovered = spot;
      clearTimeout(hover);
      // Si se queda un momento sobre una carpeta, se abre para seguir adentro.
      if (p?.folder && !same(p.folder, p.h.path())) hover = window.setTimeout(() => p.h.open(p.folder!), 1000);
    };
    const end = (ev: globalThis.PointerEvent) => { const p = plan(ev.clientX, ev.clientY); stop(); if (p?.kind === "copy") passFrom(p.h.src, p.dest); else if (p) relocate(from.src, dir, names, p.dest); };
    // La columna de origen puede haber cambiado de carpeta en el camino: vale la de cuando se empezó a arrastrar.
    const passFrom = (src: string | null, dest: string) => pass({ ...from, path: () => dir }, items, src, dest);
    const esc = (ev: KeyboardEvent) => { if (ev.key === "Escape") stop(); };
    const stop = () => { clearTimeout(hover); setGhost(null); setDrop(null); removeEventListener("pointermove", move); removeEventListener("pointerup", end); removeEventListener("keydown", esc); };
    addEventListener("pointermove", move); addEventListener("pointerup", end); addEventListener("keydown", esc);
    setGhost({ x: start.clientX, y: start.clientY, text, hint: "" });
  };

  // Archivos arrastrados desde el Explorador de Windows.
  useEffect(() => on<{ kind: string; paths: string[]; x: number; y: number }>("files", f => {
    if (!now.current || document.querySelector("dialog[open]")) return;
    const at = f.kind !== "leave" ? underNow.current(f.x / devicePixelRatio, f.y / devicePixelRatio) : null;
    const ok = at?.h.src ? at : null;
    setDrop(f.kind !== "drop" && ok ? { key: ok.h.key, folder: ok.folder } : null);
    if (f.kind !== "drop") return;
    if (ok) call("enqueue", { id: ok.h.src, up: true, items: f.paths.map(path => ({ path })), dest: ok.folder ?? ok.h.path(), policy: null }).catch(toastError);
    else toast("Soltá los archivos sobre el panel de un dispositivo para copiarlos ahí.");
  }), []);
  // Los botones del costado del mouse mueven el panel que está debajo del puntero.
  useEffect(() => {
    if (!active) return;
    const press = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      if (e.type === "mouseup" && !document.querySelector("dialog[open]")) underNow.current(e.clientX, e.clientY)?.h.step(e.button === 3 ? -1 : 1);
    };
    addEventListener("mousedown", press); addEventListener("mouseup", press);
    return () => { removeEventListener("mousedown", press); removeEventListener("mouseup", press); };
  }, [active]);

  // Lo que se suma puede quedar afuera de la vista si hay muchos.
  const strip = useRef<HTMLDivElement>(null);
  const count = useRef(list.length);
  useEffect(() => { if (list.length > count.current) strip.current?.scrollTo({ left: 1e5, behavior: "smooth" }); count.current = list.length; }, [list.length]);

  const two = list.length === 2 && list.every(c => seen[c.key]);
  const marks = useMemo(() => {
    if (!compare || !two) return null;
    const [a, b] = list.map(c => seen[c.key].entries);
    const diff = (mine: Entry[], other: Entry[]) => {
      const map = new Map(other.map(e => [e.name, e]));
      return new Map(mine.flatMap((e): [string, Mark][] => {
        const o = map.get(e.name);
        if (!o || o.dir !== e.dir) return [[e.name, "only"]];
        if (e.dir || e.size === o.size) return [];
        if (e.mtime && o.mtime && Math.abs(e.mtime - o.mtime) > 60) return [[e.name, e.mtime > o.mtime ? "newer" : "older"]];
        return [[e.name, "size"]];
      }));
    };
    return [diff(a, b), diff(b, a)];
  }, [compare, two, list, seen]);

  const addMenu = (): MenuItem[] => {
    const shown = (id: string | null) => list.some(c => c.src === id);
    const ready = opened.map(o => o.site).filter(s => !shown(s.id));
    const rest = saved.filter(s => !opened.some(o => o.site.id === s.id)).sort((a, b) => +b.favorite - +a.favorite || b.last_used - a.last_used);
    const item = (s: Site): MenuItem => ({ label: s.name, icon: <DeviceIcon site={s} size="sm" className="size-6 rounded-md" />, run: () => onShow(s) });
    const all: MenuItem[] = [...(shown(null) ? [] : [{ label: "Tu PC", icon: placeIcon(null), run: () => addCol(null) }]), ...ready.map(item), ...rest.map(item)];
    return all.length ? all : [{ label: "Ya están todos tus equipos en pantalla", icon: <Laptop />, run: () => {} }];
  };
  const headMenu = (src: string | null): MenuItem[] => {
    const site = opened.find(o => o.site.id === src)?.site;
    const again: MenuItem = { label: "Abrir otra carpeta al lado", icon: <Columns2 />, run: () => addCol(src) };
    if (!site) return [];
    const full = saved.find(s => s.id === src);
    return [...(site.single_connection ? [] : [again]), ...(full ? [{ label: "Editar conexión", icon: <Pencil />, run: () => onEdit(full) }] : []), "-", { label: "Desconectar", icon: <Unplug />, run: () => { disconnect(site.id); } }];
  };
  const alone = list.length === 1;
  return (
    <div className={cn("min-h-0 flex-1 flex-col gap-2.5", active ? "flex animate-enter" : "hidden")}>
      <header className="flex min-h-9 items-center gap-2 px-1">
        <p className="min-w-0 flex-1 truncate text-[13px] text-muted">{alone ? "Agregá otro equipo para copiarle archivos." : "Arrastrá archivos de un equipo a otro para copiarlos."}</p>
        {two && <Button size="sm" variant="ghost" aria-pressed={compare} title="Marca con un punto lo que falta o es distinto entre las dos carpetas" icon={<GitCompareArrows />} onClick={() => setCompare(!compare)} className={cn(compare && "bg-primary/18 text-accent hover:bg-primary/25 hover:text-accent")}>Ver diferencias</Button>}
        <Button size="sm" variant={alone ? "primary" : "outline"} icon={<Plus />} aria-haspopup="menu" onClick={e => { const r = e.currentTarget.getBoundingClientRect(); menu.show({ clientX: r.right - 240, clientY: r.bottom + 6 }, addMenu()); }}>Agregar otro equipo</Button>
      </header>
      {marks && <p className="flex animate-enter flex-wrap gap-x-4 gap-y-1 px-1 text-[12px] text-muted">{LEGEND.map(([c, t]) => <span key={t} className="flex items-center gap-1.5"><i className={cn("size-2 rounded-full", c)} />{t}</span>)}</p>}
      <div ref={strip} className="flex min-h-0 flex-1 gap-2.5 overflow-x-auto overflow-y-hidden">
        {list.map((c, i) => (
          <Column key={c.key} col={c} others={list.filter(o => o.key !== c.key && (o.src || c.src))} current={using === c.key} onCurrent={() => setUsing(c.key)} marks={marks?.[i]} dropping={drop?.key === c.key && !drop.folder} over={drop?.key === c.key ? drop.folder : null} moving={moving}
            register={register} onMoving={setMoving} onRelocate={relocate} onSend={send} onSaveIn={(k, l, folder) => { const h = handles.current.get(k); if (h) pass(h, l, null, folder); }} onDrag={drag} onClose={list.length > 1 ? () => dropCol(c.key) : undefined} headMenu={headMenu(c.src)} />
        ))}
      </div>
      {menu.view}
      {ghost && <div className="pointer-events-none fixed z-50 max-w-72 animate-pop rounded-lg border border-primary/50 bg-raised px-3 py-1.5 text-[12.5px] shadow-xl" style={{ left: Math.min(ghost.x + 14, innerWidth - 250), top: ghost.y + 10 }}><span className="block truncate font-medium">{ghost.text}</span>{ghost.hint && <span className="block truncate text-accent">{ghost.hint}</span>}</div>}
    </div>
  );
}
