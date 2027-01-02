import { Copy, FilePen, FolderDown, FolderInput, FolderOpen, FolderPlus, Laptop, LockKeyhole, Pencil, RefreshCw, Scale, Star, SquareArrowOutUpRight, Trash2, ArrowUp, Send } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type PointerEvent } from "react";
import { call, on, type Entry } from "./api";
import { DeviceIcon } from "./devices";
import { PermsDialog, PromptDialog } from "./dialogs";
import { confirm, toast, toastError } from "./kit/feedback";
import { num, plural } from "./kit/lib";
import { folderName, Pane, same, toggleFolder, type Mark, type Way } from "./Pane";
import type { MenuItem } from "./Menu";
import { useSizes } from "./sizes";
import { boot, erase, erasedPct, erases, open, saveFolders, saveSettings, settings, sites, siteName, views, type Col } from "./state";

export const parentRemote = (p: string) => p.replace(/\/+$/, "").replace(/\/[^/]*$/, "") || "/";
export const inside = (dir: string, name: string, local: boolean) => (local ? dir.replace(/\\?$/, "\\") : dir.replace(/\/?$/, "/")) + name;
/** Cómo se llama un lugar: el dispositivo, o tu PC. */
export const placeName = (src: string | null) => (src ? siteName(src) || "el dispositivo" : "Tu PC");
/** «a la PC», «a PS5». */
export const toPlace = (src: string | null) => (src ? placeName(src) : "tu PC");

/** Se puede mover ahí: no es donde ya está ni adentro de sí misma. */
export const canMove = (src: string | null, dir: string, names: string[], to: string) => {
  const sep = src ? "/" : "\\";
  const plain = (p: string) => (src ? p : p.toLowerCase()).replace(/[\\/]+$/, "") + sep;
  return !same(dir, to) && !names.some(n => plain(to).startsWith(plain(inside(dir, n, !src))));
};

/** Lo que una columna le ofrece a las demás. */
export type Handle = { key: number; src: string | null; path: () => string; open: (path: string) => void; step: (n: 1 | -1) => void; refresh: () => void; changed: (paths: string[]) => void; busy: () => void };
export type Moving = { src: string | null; dir: string; names: string[] };
/** Lugar donde aparece un menú pedido con el teclado o con un botón. */
export type Spot = { clientX: number; clientY: number };

type Props = {
  col: Col; others: Col[]; current: boolean; onCurrent: () => void; marks?: Map<string, Mark>; dropping: boolean; over: string | null; moving: Moving | null;
  register: (key: number, h: Handle | null) => void; onMoving: (m: Moving | null) => void;
  onRelocate: (src: string | null, dir: string, names: string[], to: string) => void;
  /** Copia a otra columna; sin elegir cuál, pregunta si hay más de una. */ onSend: (from: number, list: Entry[], at: Spot, to?: number) => void; onSaveIn: (from: number, list: Entry[], folder: string) => void;
  onDrag: (from: number, list: Entry[], ev: PointerEvent) => void; onClose?: () => void; headMenu: MenuItem[];
};

export function Column({ col, others, current, onCurrent, marks, dropping, over, moving, register, onMoving, onRelocate, onSend, onSaveIn, onDrag, onClose, headMenu }: Props) {
  const { key, src } = col;
  const local = !src;
  const conf = settings.use();
  const erasing = erases.use();
  const saved = sites.use();
  const site = open.use().find(o => o.site.id === src)?.site;
  const [state, setState] = useState<{ path: string; entries: Entry[]; hidden?: Set<string>; parent: string | null; loading: boolean; error: string | null; way?: Way }>({ path: "", entries: [], parent: null, loading: true, error: null });
  const [found, setFound] = useState<{ name: string } | null>(null);
  const [prompt, setPrompt] = useState<Parameters<typeof PromptDialog>[0]["ask"]>(null);
  const [perms, setPerms] = useState<Parameters<typeof PermsDialog>[0]["ask"]>(null);
  // Si se pide otra carpeta antes de que llegue la anterior, vale solo la última.
  const turn = useRef(0);
  const now = useRef("");
  /** Carpetas visitadas. `want` es a la que se está yendo, para poder apretar varias veces seguidas. */
  const trail = useRef({ list: [] as string[], at: -1, want: -1 });
  const [, redraw] = useState(0);

  /** Anota la carpeta que se abrió y dice para qué lado se mueve la lista. */
  const visit = (path: string, step: number): Way | undefined => {
    const before = now.current;
    now.current = path;
    const t = trail.current;
    if (step) return step < 0 ? "back" : "ahead";
    if (before === path && t.at >= 0) return undefined;
    t.list = [...t.list.slice(0, t.at + 1), path].slice(-100);
    t.at = t.want = t.list.length - 1;
    return before.startsWith(path) ? "back" : "ahead";
  };
  /** Devuelve si se pudo abrir, o null si mientras tanto se pidió otra. `step` es para atrás o adelante. */
  const go = useCallback(async (path: string, step = 0) => {
    const t = ++turn.current;
    setState(s => ({ ...s, loading: true }));
    try {
      const r = src ? { entries: await call<Entry[]>("remote", { id: src, op: { op: "list", path } }), hidden: [], parent: path === "/" ? null : parentRemote(path) } : await call<{ entries: Entry[]; hidden: string[]; parent: string | null }>("ls", { path });
      if (t !== turn.current) return null;
      const way = visit(path, step);
      setState(s => ({ path, entries: r.entries, hidden: new Set(r.hidden), parent: r.parent, loading: false, error: null, way: way ?? s.way }));
      if (!src) localStorage.setItem("lapiftp.pc", path);
      return true;
    } catch (e) {
      if (t !== turn.current) return null;
      if (now.current && now.current !== path) { setState(s => ({ ...s, loading: false })); toastError(e); }
      else setState(s => ({ ...s, path: s.path || path, entries: [], loading: false, error: (e as Error).message }));
      return false;
    }
  }, [src]);

  const { sizes, space, measure, changed } = useSizes(`col:${key}`, src ?? "", local, state.path, state.entries, conf?.folder_sizes ?? true);

  // Primera carpeta.
  useEffect(() => {
    if (col.go) return;
    if (src) { go(open.get().find(o => o.site.id === src)?.path ?? "/"); return; }
    const home = boot.get()!.home;
    go(col.start || localStorage.getItem("lapiftp.pc") || settings.get()?.local_dir || home).then(ok => { if (ok === false && !now.current) go(home); });
  }, [src, go]);
  // Carpeta pedida desde afuera: una favorita o «ver el archivo».
  useEffect(() => {
    if (!col.go) return;
    const { path, select } = col.go;
    const t = setTimeout(() => go(path).then(ok => {
      if (!ok) return;
      if (select) setFound({ name: select });
    }), 0);
    return () => clearTimeout(t);
  }, [col.go, go]);
  useEffect(() => { views.set(v => ({ ...v, [key]: { path: state.path, entries: state.entries } })); }, [key, state.path, state.entries]);
  useEffect(() => () => { views.set(v => { const { [key]: _, ...rest } = v; return rest; }); }, [key]);

  // Cuando termina una transferencia se refresca si cambió algo a la vista, agrupando muchas seguidas.
  useEffect(() => {
    let timer = 0;
    const off = on<{ site: string; up: boolean; local?: string; remote: string }>("transferred", t => {
      const where = src ? (t.up && t.site === src ? t.remote : null) : !t.up && t.local ? t.local : null;
      if (!where) return;
      changed(where, false, 3000);
      const [at, sep] = [now.current, src ? "/" : "\\"];
      if (at && (where === at || where.startsWith(at.endsWith(sep) ? at : at + sep)) && !timer) timer = window.setTimeout(() => { timer = 0; go(now.current); }, 900);
    });
    return () => { off(); clearTimeout(timer); };
  }, [src, go, changed]);

  const navigate = (path: string) => {
    if (src && !path.startsWith("/")) path = inside(now.current, path, false);
    if (!src && /^[a-z]:$/i.test(path)) path += "\\";
    go(path);
  };
  /** Atrás (-1) o adelante (1) entre las carpetas visitadas. */
  const step = (n: 1 | -1) => {
    const t = trail.current;
    const i = t.want + n;
    if (i < 0 || i >= t.list.length) return;
    t.want = i;
    go(t.list[i], n).then(ok => {
      if (ok) t.at = i;
      else if (t.want === i) {
        // Si esa carpeta ya no está, se saca del recorrido.
        if (ok === false) { t.list.splice(i, 1); if (i < t.at) t.at--; }
        t.want = t.at;
      }
      redraw(v => v + 1);
    });
  };
  const refresh = () => { go(now.current); };
  const reload = () => { changed(now.current, true); refresh(); };
  const handle = useRef<Handle>(null!);
  handle.current = { key, src, path: () => now.current, open: navigate, step, refresh, changed: paths => paths.forEach(p => changed(p, true)), busy: () => setState(s => ({ ...s, loading: true })) };
  useEffect(() => {
    register(key, { key, src, path: () => handle.current.path(), open: p => handle.current.open(p), step: n => handle.current.step(n), refresh: () => handle.current.refresh(), changed: p => handle.current.changed(p), busy: () => handle.current.busy() });
    return () => register(key, null);
  }, [key, src, register]);

  const favorites = src ? (saved.find(s => s.id === src) ?? site)?.folders ?? [] : conf?.folders ?? [];
  const star = (path: string) => { const next = toggleFolder(favorites, path); (src ? saveFolders(src, next) : saveSettings({ folders: next })).catch(toastError); };
  const full = (e: Entry) => inside(now.current, e.name, local);
  const run = (op: Record<string, unknown>) => call("remote", { id: src, op });
  const newFolder = () => setPrompt({
    title: `Carpeta nueva en ${toPlace(src)}`, label: "Nombre", value: "", ok: "Crear",
    run: async name => { const dir = now.current; if (src) await run({ op: "mkdir", path: inside(dir, name, false) }); else await call("mkdir", { dir, name }); refresh(); },
  });
  const rename = (e: Entry) => setPrompt({
    title: "Cambiar nombre", label: "Nombre nuevo", value: e.name, ok: "Cambiar",
    run: async name => {
      if (name === e.name) return;
      const dir = now.current;
      if (src) await run({ op: "rename", from: inside(dir, e.name, false), to: inside(dir, name, false) }); else await call("rename", { path: inside(dir, e.name, true), name });
      changed(inside(dir, name, local), true);
      refresh();
    },
  });
  const remove = async (list: Entry[]) => {
    const dir = now.current;
    const what = list.length === 1 ? `«${list[0].name}»${list[0].dir && !list[0].link ? " y todo lo que tiene adentro" : ""}` : plural(list.length, "elemento", "elementos") + (list.some(e => e.dir) ? ", con todo lo que hay en las carpetas" : "");
    const yes = await confirm(src
      ? { title: `¿Borrar de ${placeName(src)}?`, body: `Vas a borrar ${what}. En el dispositivo no hay papelera: no se puede deshacer.`, ok: "Borrar", danger: true }
      : { title: "¿Mandar a la papelera?", body: `Vas a mandar a la papelera ${what}.`, ok: "Mandar a la papelera", danger: true });
    if (!yes) return;
    const paths = list.map(e => inside(dir, e.name, local));
    try {
      if (src) {
        const r = await erase(src, list.map((e, i) => ({ path: paths[i], dir: e.dir && !e.link })));
        if (r.cancelled) toast(r.gone ? `Cancelado: se llegaron a borrar ${num(r.gone)} de ${num(r.found)} elementos.` : "Cancelado: no se borró nada.");
        else if (r.error) toast(`No se ${r.failed === 1 ? "pudo borrar 1 elemento" : `pudieron borrar ${num(r.failed)} elementos`} de ${num(r.found)}. ${r.error}`, "err");
        else toast(list.length === 1 ? `Borrado: ${list[0].name}` : `Borrados ${plural(list.length, "elemento", "elementos")}.`);
      } else { setState(s => ({ ...s, loading: true })); await call("trash", { paths }); }
    } catch (e) { toastError(e); }
    paths.forEach(p => changed(p, true));
    // Si mientras tanto se entró a lo que se borró, se vuelve a donde estaba.
    const sep = local ? "\\" : "/";
    if (src && paths.some(p => now.current === p || now.current.startsWith(p + sep))) go(now.current).then(ok => { if (ok === false) go(dir); });
    else refresh();
  };
  /** Lo que se está borrando en esta carpeta, y cuánto lleva. */
  const fading = new Map(src ? erasing.filter(e => e.site === src).flatMap(e => e.paths.filter(p => parentRemote(p) === (state.path.replace(/\/+$/, "") || "/")).map(p => [p.split("/").pop()!, erasedPct(e)] as const)) : []);
  const pick = (list: Entry[]) => onMoving({ src, dir: now.current, names: list.map(e => e.name) });
  const mine = moving && moving.src === src ? moving : null;
  const moveHere = () => {
    if (!mine) return;
    const to = now.current;
    if (canMove(src, mine.dir, mine.names, to)) onRelocate(src, mine.dir, mine.names, to);
    else toast(same(mine.dir, to) ? "Ya está en esta carpeta. Entrá a la carpeta donde lo querés." : "No se puede mover una carpeta adentro de sí misma.", "err");
  };
  const upload = () => { call<string[] | null>("pick_files").then(f => { if (f?.length) return call("enqueue", { id: src, up: true, items: f.map(path => ({ path })), dest: now.current, policy: null }); }).catch(toastError); };

  const twin = (o: Col) => others.filter(x => x.src === o.src).length > 1 || o.src === src;
  const copyLabel = (o: Col) => `Copiar a ${toPlace(o.src)}${twin(o) ? ` (${folderName(views.get()[o.key]?.path ?? "")})` : ""}`;
  const menu = (list: Entry[]): MenuItem[] => {
    const one = list.length === 1 ? list[0] : null;
    if (!list.length) return [
      ...(mine ? [{ label: "Mover acá", icon: <FolderInput />, key: "Ctrl+V", run: moveHere }] : []),
      { label: "Carpeta nueva", icon: <FolderPlus />, key: "F7", run: newFolder }, { label: "Actualizar", icon: <RefreshCw />, key: "F5", run: reload },
      src ? { label: "Traer archivos de tu PC…", icon: <ArrowUp />, run: upload } : { label: "Abrir en el Explorador", icon: <FolderOpen />, run: () => { call("reveal", { path: now.current }).catch(toastError); } },
    ];
    const weigh = list.filter(e => e.dir && !e.link).map(e => e.name);
    return [
      ...(one?.dir ? [{ label: "Abrir", icon: <FolderOpen />, run: () => navigate(full(one)) }] : []),
      ...others.map(o => ({ label: copyLabel(o), icon: <Send />, run: () => onSend(key, list, { clientX: 0, clientY: 0 }, o.key) })),
      ...(src ? [{ label: "Guardar en una carpeta de tu PC…", icon: <FolderDown />, run: () => { call<string | null>("pick_folder").then(f => { if (f) onSaveIn(key, list, f); }, toastError); } }] : []),
      "-",
      ...(!src && one ? [
        ...(one.dir ? [] : [{ label: "Abrir archivo", icon: <FilePen />, run: () => { call("open", { path: full(one) }).catch(toastError); } }]),
        { label: "Mostrar en el Explorador", icon: <SquareArrowOutUpRight />, run: () => { call("reveal", { path: full(one) }).catch(toastError); } }] : []),
      ...(src && one && !one.dir ? [{ label: "Editar", icon: <FilePen />, run: () => { toast(`Abriendo ${one.name}…`); call("edit", { id: src, path: full(one) }).catch(toastError); } }] : []),
      { label: "Mover a otra carpeta", icon: <FolderInput />, key: "Ctrl+X", run: () => pick(list) },
      ...(one ? [
        { label: "Cambiar nombre", icon: <Pencil />, key: "F2", run: () => rename(one) },
        { label: "Copiar ruta", icon: <Copy />, run: () => { navigator.clipboard.writeText(full(one)).then(() => toast("Ruta copiada."), toastError); } }] : []),
      ...(one?.dir ? [{ label: favorites.some(f => same(f, full(one))) ? "Quitar de favoritas" : "Agregar a favoritas", icon: <Star />, run: () => star(full(one)) }] : []),
      ...(weigh.length ? [{ label: "Calcular cuánto ocupa", icon: <Scale />, run: () => measure(weigh) }] : []),
      ...(src ? [{ label: "Permisos", icon: <LockKeyhole />, run: () => setPerms({ name: one ? one.name : plural(list.length, "elemento", "elementos"), mode: list[0].perm ?? (list[0].dir ? "755" : "644"), run: async mode => { await run({ op: "chmod", paths: list.map(full), mode }); refresh(); } }) }] : []),
      "-", { label: src ? "Borrar" : "Mandar a la papelera", icon: <Trash2 />, key: "Supr", danger: true, run: () => { remove(list); } },
    ];
  };

  return (
    <>
      <Pane pane={key} name={placeName(src)} far={!!src} current={current} onCurrent={onCurrent} {...state} marks={marks} dropping={dropping} over={over} moving={mine} fading={fading} sizes={sizes} space={space}
        title={<>{site ? <DeviceIcon site={site} size="sm" /> : <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-raised"><Laptop className="size-4.5 text-muted" /></span>}<span className="min-w-0 truncate" title={placeName(src)}>{placeName(src)}</span></>}
        headMenu={headMenu} onClose={onClose} found={found} canUp={!!state.parent} onUp={() => state.parent && navigate(state.parent)} canBack={trail.current.at > 0} drives={src ? undefined : boot.get()?.drives} favorites={favorites} onFavorite={star}
        sending={others.length === 0 ? null : others.length === 1 ? copyLabel(others[0]) : "Copiar a…"} emptyHint={src ? "Carpeta vacía. Arrastrá archivos acá para copiarlos." : "Carpeta vacía."}
        onStep={step} onOpen={navigate} onRefresh={reload} onSend={(l, at) => onSend(key, l, at)} onDelete={remove} onRename={rename} onNewFolder={newFolder} onMove={pick} onMoveHere={moveHere} onMoveCancel={() => onMoving(null)} menu={menu} onDrag={(l, e) => onDrag(key, l, e)} />
      <PromptDialog ask={prompt} onClose={() => setPrompt(null)} />
      <PermsDialog ask={perms} onClose={() => setPerms(null)} />
    </>
  );
}
