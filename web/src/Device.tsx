import { ArrowDown, ArrowUp, Copy, FilePen, FolderDown, FolderInput, FolderOpen, FolderPlus, GitCompareArrows, Laptop, Link2, LockKeyhole, Pencil, Scale, RefreshCw, Star, SquareArrowOutUpRight, Trash2, Unplug } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { call, hostOf, on, PROTOCOLS, type Entry } from "./api";
import { DeviceIcon } from "./devices";
import { PermsDialog, PromptDialog } from "./dialogs";
import { confirm, toast, toastError } from "./kit/feedback";
import { cn, plural } from "./kit/lib";
import { Button } from "./kit/ui";
import { folderName, Pane, same, toggleFolder, type Mark, type MenuItem, type Way } from "./Pane";
import { useSizes } from "./sizes";
import { boot, open, saveFolders, saveSettings, settings, sites, type Open } from "./state";

type Side = { path: string; entries: Entry[]; hidden?: Set<string>; loading: boolean; error: string | null; way?: Way };
type Name = "local" | "remote";
const memory = (id: string) => `lapiftp.local.${id}`;
const parentRemote = (p: string) => p.replace(/\/+$/, "").replace(/\/[^/]*$/, "") || "/";
const inside = (dir: string, name: string, local: boolean) => (local ? dir.replace(/\\?$/, "\\") : dir.replace(/\/?$/, "/")) + name;

export async function disconnect(id: string) {
  const jobs = await call<{ jobs: { site: string; state: string }[] }>("queue_now").catch(() => ({ jobs: [] }));
  const busy = jobs.jobs.filter(j => j.site === id && ["waiting", "running", "ask"].includes(j.state)).length;
  if (busy && !(await confirm({ title: "Hay transferencias en curso", body: `Si te desconectás, se cancelan ${plural(busy, "transferencia", "transferencias")}.`, ok: "Desconectar igual", danger: true }))) return;
  open.set(v => v.filter(o => o.site.id !== id));
  call("disconnect", { id }).catch(() => {});
}

export function DeviceView({ data, active }: { data: Open; active: boolean }) {
  const { site } = data;
  const folders = sites.use().find(s => s.id === site.id)?.folders ?? site.folders;
  const localFolders = settings.use()?.folders ?? [];
  const id = site.id;
  const [local, setLocal] = useState<Side>({ path: "", entries: [], loading: true, error: null });
  const [remote, setRemote] = useState<Side>({ path: data.path, entries: data.entries, loading: false, error: null });
  const [parent, setParent] = useState<string | null>(null);
  const [drop, setDrop] = useState<"local" | "remote" | null>(null);
  const [over, setOver] = useState<{ side: Name; path: string } | null>(null);
  const [moving, setMoving] = useState<{ side: Name; dir: string; names: string[] } | null>(null);
  const [ghost, setGhost] = useState<{ x: number; y: number; text: string } | null>(null);
  const [compare, setCompare] = useState(false);
  const [linked, setLinked] = useState(false);
  const [prompt, setPrompt] = useState<Parameters<typeof PromptDialog>[0]["ask"]>(null);
  const [perms, setPerms] = useState<Parameters<typeof PermsDialog>[0]["ask"]>(null);
  // Si se pide otra carpeta antes de que llegue la anterior, vale solo la última.
  const turn = useRef({ local: 0, remote: 0 });
  const now = useRef({ local: "", remote: data.path });
  /** Carpetas visitadas en cada panel. `want` es a la que se está yendo, para poder apretar varias veces seguidas. */
  const trail = useRef({ local: { list: [] as string[], at: -1, want: -1 }, remote: { list: [data.path], at: 0, want: 0 } });
  /** Anota la carpeta que se abrió y dice para qué lado se mueve la lista. */
  const visit = (side: Name, path: string, step: number): Way | undefined => {
    const before = now.current[side];
    now.current[side] = path;
    const t = trail.current[side];
    if (step) return step < 0 ? "back" : "ahead";
    if (before === path && t.at >= 0) return undefined;
    t.list = [...t.list.slice(0, t.at + 1), path].slice(-100);
    t.at = t.want = t.list.length - 1;
    return before.startsWith(path) ? "back" : "ahead";
  };
  const show = useRef(active);
  show.current = active;

  /** Devuelve si se pudo abrir, o null si mientras tanto se pidió otra. `step` es para atrás o adelante. */
  const openLocal = useCallback(async (path: string, step = 0) => {
    const t = ++turn.current.local;
    setLocal(s => ({ ...s, loading: true }));
    try {
      const r = await call<{ entries: Entry[]; hidden: string[]; parent: string | null }>("ls", { path });
      if (t !== turn.current.local) return null;
      const way = visit("local", path, step);
      setLocal(s => ({ path, entries: r.entries, hidden: new Set(r.hidden), loading: false, error: null, way: way ?? s.way }));
      setParent(r.parent);
      localStorage.setItem(memory(id), path);
      return true;
    } catch (e) {
      if (t !== turn.current.local) return null;
      if (now.current.local && now.current.local !== path) { setLocal(s => ({ ...s, loading: false })); toastError(e); }
      else setLocal(s => ({ ...s, path: s.path || path, entries: [], loading: false, error: (e as Error).message }));
      return false;
    }
  }, [id]);
  const openRemote = useCallback(async (path: string, step = 0) => {
    const t = ++turn.current.remote;
    setRemote(s => ({ ...s, loading: true }));
    try {
      const entries = await call<Entry[]>("remote", { id, op: { op: "list", path } });
      if (t !== turn.current.remote) return null;
      const way = visit("remote", path, step);
      setRemote(s => ({ path, entries, loading: false, error: null, way: way ?? s.way }));
      return true;
    } catch (e) {
      if (t !== turn.current.remote) return null;
      if (now.current.remote !== path) { setRemote(s => ({ ...s, loading: false })); toastError(e); }
      else setRemote(s => ({ ...s, entries: [], loading: false, error: (e as Error).message }));
      return false;
    }
  }, [id]);

  const auto = settings.use()?.folder_sizes ?? true;
  const mine = useSizes(id, true, local.path, local.entries, auto);
  const theirs = useSizes(id, false, remote.path, remote.entries, auto);
  const { changed: localChanged } = mine;
  const { changed: remoteChanged } = theirs;

  useEffect(() => {
    const home = boot.get()!.home;
    const wanted = site.local_dir || localStorage.getItem(memory(id)) || settings.get()?.local_dir || home;
    openLocal(wanted).then(ok => { if (!ok && !now.current.local) { now.current.local = ""; openLocal(home); } });
  }, [id, site.local_dir, openLocal]);

  // Cuando termina una transferencia se refresca el lado que cambió, agrupando muchas seguidas.
  useEffect(() => {
    let timer = 0;
    const need = { local: false, remote: false };
    const off = on<{ site: string; up: boolean; local?: string; remote: string }>("transferred", t => {
      if (t.site !== id) return;
      if (t.up) remoteChanged(t.remote, false, 3000); else if (t.local) localChanged(t.local, false, 3000);
      const under = (dir: string, base: string, sep: string) => dir === base || dir.startsWith(base.endsWith(sep) ? base : base + sep);
      if (t.up && under(t.remote, now.current.remote, "/")) need.remote = true;
      if (!t.up && t.local && under(t.local, now.current.local, "\\")) need.local = true;
      if ((need.local || need.remote) && !timer) timer = window.setTimeout(() => {
        timer = 0;
        if (need.local) openLocal(now.current.local);
        if (need.remote) openRemote(now.current.remote);
        need.local = need.remote = false;
      }, 900);
    });
    return () => { off(); clearTimeout(timer); };
  }, [id, openLocal, openRemote, localChanged, remoteChanged]);

  const navigate = (side: "local" | "remote", path: string) => {
    const before = now.current[side];
    const go = side === "local" ? openLocal : openRemote;
    if (side === "remote" && !path.startsWith("/")) path = inside(before, path, false);
    if (side === "local" && /^[a-z]:$/i.test(path)) path += "\\";
    go(path).then(ok => { if (ok) follow(side, before, path); });
  };
  const follow = (side: Name, before: string, path: string) => {
    if (!linked) return;
    // Navegación en paralelo: si del otro lado existe la misma carpeta, también se abre.
    const sep = side === "local" ? "\\" : "/";
    const base = before.endsWith(sep) ? before : before + sep;
    const other = side === "local" ? "remote" : "local";
    const at = now.current[other];
    const openOther = other === "local" ? openLocal : openRemote;
    if (path.startsWith(base)) {
      const name = path.slice(base.length);
      const list = other === "local" ? local.entries : remote.entries;
      if (name.includes(sep) || !list.some(e => e.dir && e.name === name)) { setLinked(false); toast("Del otro lado no está esa carpeta. Se dejó de navegar en paralelo."); }
      else openOther(inside(at, name, other === "local"));
    } else if (before.startsWith(path)) { const up = other === "local" ? parent : at === "/" ? null : parentRemote(at); if (up) openOther(up); }
  };
  /** Atrás (-1) o adelante (1) entre las carpetas visitadas de un panel. */
  const step = (side: Name, n: 1 | -1) => {
    const t = trail.current[side];
    const i = t.want + n;
    if (i < 0 || i >= t.list.length) return;
    const before = now.current[side];
    const path = t.list[i];
    t.want = i;
    (side === "local" ? openLocal : openRemote)(path, n).then(ok => {
      if (ok) { t.at = i; follow(side, before, path); return; }
      if (t.want !== i) return;
      // Si esa carpeta ya no está, se saca del recorrido.
      if (ok === false) { t.list.splice(i, 1); if (i < t.at) t.at--; }
      t.want = t.at;
    });
  };
  const stepNow = useRef(step);
  stepNow.current = step;
  // Los botones del costado del mouse mueven el panel que está debajo del puntero.
  useEffect(() => {
    if (!active) return;
    const press = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      const side = target(e.clientX, e.clientY);
      if (e.type === "mouseup" && side && !document.querySelector("dialog[open]")) stepNow.current(side, e.button === 3 ? -1 : 1);
    };
    addEventListener("mousedown", press); addEventListener("mouseup", press);
    return () => { removeEventListener("mousedown", press); removeEventListener("mouseup", press); };
  }, [active]);

  useEffect(() => {
    if (!data.go) return;
    const path = data.go;
    open.set(v => v.map(o => (o.site.id === id ? { ...o, go: undefined } : o)));
    openRemote(path);
  }, [data.go, id, openRemote]);

  const star = (path: string) => { saveFolders(id, toggleFolder(folders, path)).catch(toastError); };
  const starLocal = (path: string) => { saveSettings({ folders: toggleFolder(localFolders, path) }).catch(toastError); };
  const starItem = (list: Entry[], dir: string, isLocal: boolean): MenuItem[] => {
    if (list.length !== 1 || !list[0].dir) return [];
    const path = inside(dir, list[0].name, isLocal);
    const all = isLocal ? localFolders : folders;
    return [{ label: toggleFolder(all, path).length < all.length ? "Quitar de favoritas" : "Agregar a favoritas", icon: <Star />, run: () => (isLocal ? starLocal : star)(path) }];
  };

  const send = useCallback((up: boolean, items: { path: string; dir?: boolean; size?: number; mtime?: number | null }[], dest?: string) => {
    call<number>("enqueue", { id, up, items, dest: dest ?? (up ? now.current.remote : now.current.local), policy: null }).catch(toastError);
  }, [id]);
  const upload = (list: Entry[], dest?: string) => send(true, list.map(e => ({ path: inside(now.current.local, e.name, true), dir: e.dir })), dest);
  const download = (list: Entry[], dest?: string) => send(false, list.map(e => ({ path: inside(now.current.remote, e.name, false), dir: e.dir, size: e.size, mtime: e.mtime })), dest);

  /** Carpeta sobre la que está el puntero, para soltar adentro. */
  const target = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y);
    return (el?.closest("[data-pane]") as HTMLElement | null)?.dataset.pane as "local" | "remote" | undefined;
  };
  const canMove = (side: Name, dir: string, names: string[], to: string) => {
    const isLocal = side === "local";
    const sep = isLocal ? "\\" : "/";
    const plain = (p: string) => (isLocal ? p.toLowerCase() : p).replace(/[\\/]+$/, "") + sep;
    return !same(dir, to) && !names.some(n => plain(to).startsWith(plain(inside(dir, n, isLocal))));
  };
  /** Lleva cosas a otra carpeta del mismo lado. */
  const relocate = async (side: Name, dir: string, names: string[], to: string, undo = false) => {
    const isLocal = side === "local";
    const paths = names.map(n => inside(dir, n, isLocal));
    const busy = isLocal ? setLocal : setRemote;
    busy(s => ({ ...s, loading: true }));
    setMoving(null);
    try {
      if (isLocal) await call("move", { paths, dir: to }); else await call("remote", { id, op: { op: "move", paths, dir: to } });
      const text = names.length === 1 ? `«${names[0]}»` : plural(names.length, "elemento", "elementos");
      toast(undo ? "Quedó donde estaba." : `${text} ahora está en ${folderName(to)}.`.replace(/^(\d+ elementos) ahora está/, "$1 ahora están"), "ok", undo ? undefined : { label: "Deshacer", run: () => relocate(side, to, names, dir, true) });
    } catch (e) { toastError(e); }
    const changed = isLocal ? localChanged : remoteChanged;
    for (const n of names) { changed(inside(dir, n, isLocal), true); changed(inside(to, n, isLocal), true); }
    (isLocal ? openLocal : openRemote)(now.current[side]);
  };
  const moveHere = () => {
    if (!moving) return;
    const to = now.current[moving.side];
    if (canMove(moving.side, moving.dir, moving.names, to)) relocate(moving.side, moving.dir, moving.names, to);
    else toast(same(moving.dir, to) ? "Ya está en esta carpeta. Entrá a la carpeta donde lo querés." : "No se puede mover una carpeta adentro de sí misma.", "err");
  };
  const pick = (side: Name, list: Entry[]) => setMoving({ side, dir: now.current[side], names: list.map(e => e.name) });
  const paneMove = (side: Name) => ({ over: over?.side === side ? over.path : null, moving: moving?.side === side ? moving : null, onMove: (l: Entry[]) => pick(side, l), onMoveHere: moveHere, onMoveCancel: () => setMoving(null) });
  const moveItem = (side: Name, list: Entry[]): MenuItem => ({ label: "Mover a otra carpeta", icon: <FolderInput />, key: "Ctrl+X", run: () => pick(side, list) });
  const hereItem = (side: Name): MenuItem[] => (moving?.side === side ? [{ label: "Mover acá", icon: <FolderInput />, key: "Ctrl+V", run: moveHere }] : []);
  const drag = (from: "local" | "remote", list: Entry[], start: PointerEvent) => {
    const text = list.length === 1 ? list[0].name : plural(list.length, "elemento", "elementos");
    const to = from === "local" ? "remote" : "local";
    // En el mismo panel se mueve: a la carpeta señalada o, si se cambió de carpeta en el camino, a la que está abierta.
    const dir = now.current[from];
    const names = list.map(e => e.name);
    let dest: string | null = null;
    let hover = 0;
    let hovered: string | undefined;
    const aim = (x: number, y: number) => {
      const el = document.elementFromPoint(x, y);
      const mine = target(x, y) === from;
      const folder = mine ? (el?.closest("[data-drop]") as HTMLElement | null)?.dataset.drop : undefined;
      const wanted = folder ?? (mine ? now.current[from] : null);
      dest = wanted && canMove(from, dir, names, wanted) ? wanted : null;
      setOver(dest && folder ? { side: from, path: dest } : null);
      setDrop(target(x, y) === to ? to : dest && !folder ? from : null);
      if (folder === hovered) return;
      hovered = folder;
      clearTimeout(hover);
      // Si se queda un momento sobre una carpeta, se abre para seguir adentro.
      if (folder && !same(folder, now.current[from]) && !names.some(n => same(inside(dir, n, from === "local"), folder))) hover = window.setTimeout(() => (from === "local" ? openLocal : openRemote)(folder), 1000);
    };
    const move = (ev: globalThis.PointerEvent) => { setGhost({ x: ev.clientX, y: ev.clientY, text }); aim(ev.clientX, ev.clientY); };
    const end = (ev: globalThis.PointerEvent) => { stop(); if (target(ev.clientX, ev.clientY) === to) (to === "remote" ? upload : download)(list); else if (dest) relocate(from, dir, names, dest); };
    const esc = (ev: KeyboardEvent) => ev.key === "Escape" && stop();
    const stop = () => { clearTimeout(hover); setGhost(null); setDrop(null); setOver(null); removeEventListener("pointermove", move); removeEventListener("pointerup", end); removeEventListener("keydown", esc); };
    addEventListener("pointermove", move); addEventListener("pointerup", end); addEventListener("keydown", esc);
    setGhost({ x: start.clientX, y: start.clientY, text });
  };

  // Archivos arrastrados desde el Explorador de Windows.
  useEffect(() => on<{ kind: string; paths: string[]; x: number; y: number }>("files", f => {
    if (!show.current || document.querySelector("dialog[open]")) return;
    const over = f.kind !== "leave" && target(f.x / devicePixelRatio, f.y / devicePixelRatio) === "remote";
    setDrop(over && f.kind !== "drop" ? "remote" : null);
    if (f.kind === "drop") { if (over) send(true, f.paths.map(path => ({ path }))); else toast("Soltá los archivos sobre el panel del dispositivo para subirlos."); }
  }), [send]);

  const run = (op: Record<string, unknown>) => call("remote", { id, op });
  const refreshRemote = () => openRemote(now.current.remote);
  const refreshLocal = () => openLocal(now.current.local);
  const reloadRemote = () => { remoteChanged(now.current.remote, true); refreshRemote(); };
  const reloadLocal = () => { localChanged(now.current.local, true); refreshLocal(); };
  /** Clic derecho en carpetas: medirlas de nuevo, o por primera vez si el cálculo automático está apagado. */
  const weigh = (list: Entry[], side: typeof mine): MenuItem[] => {
    const names = list.filter(e => e.dir && !e.link).map(e => e.name);
    return names.length ? [{ label: "Calcular cuánto ocupa", icon: <Scale />, run: () => side.measure(names) }] : [];
  };
  const newFolder = (side: "local" | "remote") => setPrompt({
    title: "Carpeta nueva", label: "Nombre", value: "", ok: "Crear",
    run: async name => { if (side === "local") { await call("mkdir", { dir: now.current.local, name }); refreshLocal(); } else { await run({ op: "mkdir", path: inside(now.current.remote, name, false) }); refreshRemote(); } },
  });
  const rename = (side: "local" | "remote", e: Entry) => setPrompt({
    title: "Cambiar nombre", label: "Nombre nuevo", value: e.name, ok: "Cambiar",
    run: async name => {
      if (name === e.name) return;
      if (side === "local") { await call("rename", { path: inside(now.current.local, e.name, true), name }); localChanged(inside(now.current.local, name, true), true); refreshLocal(); }
      else { await run({ op: "rename", from: inside(now.current.remote, e.name, false), to: inside(now.current.remote, name, false) }); remoteChanged(inside(now.current.remote, name, false), true); refreshRemote(); }
    },
  });
  const what = (list: Entry[]) => (list.length === 1 ? `«${list[0].name}»${list[0].dir && !list[0].link ? " y todo lo que tiene adentro" : ""}` : plural(list.length, "elemento", "elementos") + (list.some(e => e.dir) ? ", con todo lo que hay en las carpetas" : ""));
  const removeRemote = async (list: Entry[]) => {
    if (!(await confirm({ title: `¿Borrar de ${site.name}?`, body: `Vas a borrar ${what(list)}. En el dispositivo no hay papelera: no se puede deshacer.`, ok: "Borrar", danger: true }))) return;
    setRemote(s => ({ ...s, loading: true }));
    try { await run({ op: "remove", paths: list.map(e => ({ path: inside(now.current.remote, e.name, false), dir: e.dir && !e.link })) }); toast("Borrado."); } catch (e) { toastError(e); }
    list.forEach(e => remoteChanged(inside(now.current.remote, e.name, false), true));
    refreshRemote();
  };
  const removeLocal = async (list: Entry[]) => {
    if (!(await confirm({ title: "¿Mandar a la papelera?", body: `Vas a mandar a la papelera ${what(list)}.`, ok: "Mandar a la papelera", danger: true }))) return;
    try { await call("trash", { paths: list.map(e => inside(now.current.local, e.name, true)) }); } catch (e) { toastError(e); }
    list.forEach(e => localChanged(inside(now.current.local, e.name, true), true));
    refreshLocal();
  };
  const edit = (e: Entry) => { toast(`Abriendo ${e.name}…`); call("edit", { id, path: inside(now.current.remote, e.name, false) }).catch(toastError); };
  const copyPath = (text: string) => navigator.clipboard.writeText(text).then(() => toast("Ruta copiada."), toastError);

  const localMenu = (list: Entry[]): MenuItem[] => (list.length ? [
    { label: "Subir", icon: <ArrowUp />, run: () => upload(list) },
    moveItem("local", list),
    ...(list.length === 1 ? [
      { label: "Mostrar en el Explorador", icon: <SquareArrowOutUpRight />, run: () => { call("reveal", { path: inside(local.path, list[0].name, true) }).catch(toastError); } },
      { label: "Copiar ruta", icon: <Copy />, run: () => copyPath(inside(local.path, list[0].name, true)) },
      { label: "Cambiar nombre", icon: <Pencil />, key: "F2", run: () => rename("local", list[0]) }] : []),
    ...starItem(list, local.path, true), ...weigh(list, mine),
    "-", { label: "Mandar a la papelera", icon: <Trash2 />, key: "Supr", danger: true, run: () => removeLocal(list) },
  ] : [
    ...hereItem("local"),
    { label: "Carpeta nueva", icon: <FolderPlus />, key: "F7", run: () => newFolder("local") }, { label: "Actualizar", icon: <RefreshCw />, key: "F5", run: reloadLocal },
    { label: "Abrir en el Explorador", icon: <FolderOpen />, run: () => { call("reveal", { path: local.path }).catch(toastError); } },
  ]);
  const remoteMenu = (list: Entry[]): MenuItem[] => (list.length ? [
    { label: "Bajar", icon: <ArrowDown />, run: () => download(list) },
    { label: "Bajar en otra carpeta…", icon: <FolderDown />, run: () => { call<string | null>("pick_folder").then(f => { if (f) download(list, f); }, toastError); } },
    moveItem("remote", list),
    ...(list.length === 1 && !list[0].dir ? [{ label: "Editar", icon: <FilePen />, run: () => edit(list[0]) }] : []),
    ...(list.length === 1 ? [{ label: "Copiar ruta", icon: <Copy />, run: () => copyPath(inside(remote.path, list[0].name, false)) }, { label: "Cambiar nombre", icon: <Pencil />, key: "F2", run: () => rename("remote", list[0]) }] : []),
    ...starItem(list, remote.path, false), ...weigh(list, theirs),
    { label: "Permisos", icon: <LockKeyhole />, run: () => setPerms({ name: list.length === 1 ? list[0].name : plural(list.length, "elemento", "elementos"), mode: list[0].perm ?? (list[0].dir ? "755" : "644"), run: async mode => { await run({ op: "chmod", paths: list.map(e => inside(now.current.remote, e.name, false)), mode }); refreshRemote(); } }) },
    "-", { label: "Borrar", icon: <Trash2 />, key: "Supr", danger: true, run: () => removeRemote(list) },
  ] : [
    ...hereItem("remote"),
    { label: "Carpeta nueva", icon: <FolderPlus />, key: "F7", run: () => newFolder("remote") }, { label: "Actualizar", icon: <RefreshCw />, key: "F5", run: reloadRemote },
    { label: "Subir archivos…", icon: <ArrowUp />, run: () => { call<string[] | null>("pick_files").then(f => { if (f?.length) send(true, f.map(path => ({ path }))); }, toastError); } },
  ]);

  const marks = useMemo(() => {
    if (!compare) return null;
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
    return { local: diff(local.entries, remote.entries), remote: diff(remote.entries, local.entries) };
  }, [compare, local.entries, remote.entries]);

  const Toggle = ({ on: active_, onClick, icon, children, title }: { on: boolean; onClick: () => void; icon: React.ReactNode; children: string; title: string }) => (
    <Button size="sm" variant="ghost" aria-pressed={active_} title={title} icon={icon} onClick={onClick} className={cn(active_ && "bg-primary/18 text-accent hover:bg-primary/25 hover:text-accent")}>{children}</Button>
  );
  return (
    <div className={cn("min-h-0 flex-1 flex-col gap-2.5", active ? "flex animate-enter" : "hidden")}>
      <header className="flex items-center gap-3 px-1">
        <DeviceIcon site={site} />
        <div className="min-w-0 flex-1"><h1 className="truncate text-[17px] leading-tight font-semibold">{site.name}</h1><p className="truncate text-[12.5px] text-muted">{PROTOCOLS[site.protocol].name}, {site.user && site.auth !== "anonymous" ? `${site.user} en ` : ""}<span title={site.hostname && `IP ${site.host}`}>{hostOf(site)}:{site.port}</span></p></div>
        <Toggle on={compare} onClick={() => setCompare(!compare)} icon={<GitCompareArrows />} title="Marca con un punto lo que falta o es distinto entre las dos carpetas">Comparar</Toggle>
        <Toggle on={linked} onClick={() => setLinked(!linked)} icon={<Link2 />} title="Al entrar a una carpeta de un lado, abre la misma del otro">Navegar en paralelo</Toggle>
        <Button size="sm" icon={<Unplug />} onClick={() => disconnect(id)}>Desconectar</Button>
      </header>
      {compare && <p className="flex animate-enter flex-wrap gap-x-4 gap-y-1 px-1 text-[12px] text-muted">{[["bg-ok", "Solo está de ese lado"], ["bg-primary", "Más nuevo"], ["bg-warn", "Más viejo"], ["bg-bad", "Tamaño distinto"]].map(([c, t]) => <span key={t} className="flex items-center gap-1.5"><i className={cn("size-2 rounded-full", c)} />{t}</span>)}</p>}
      <div className="flex min-h-0 flex-1 gap-2.5">
        <Pane side="local" {...paneMove("local")} title={<><Laptop className="size-4 text-muted" />Esta PC</>} {...local} drives={boot.get()?.drives} favorites={localFolders} onFavorite={starLocal} marks={marks?.local} dropping={drop === "local"} canUp={!!parent} onUp={() => parent && navigate("local", parent)}
          onStep={n => step("local", n)} onOpen={p => navigate("local", p)} onRefresh={reloadLocal} sizes={mine.sizes} space={mine.space} onFile={e => upload([e])} onSend={upload} onDelete={removeLocal} onRename={e => rename("local", e)} onNewFolder={() => newFolder("local")} menu={localMenu} onDrag={(l, e) => drag("local", l, e)} />
        <Pane side="remote" {...paneMove("remote")} title={<><DeviceIcon site={site} size="sm" className="size-5.5 rounded-md" /><span className="max-w-32 truncate">{site.name}</span></>} {...remote} favorites={folders} onFavorite={star} marks={marks?.remote} dropping={drop === "remote"} canUp={remote.path !== "/"} onUp={() => navigate("remote", parentRemote(remote.path))}
          onStep={n => step("remote", n)} onOpen={p => navigate("remote", p)} onRefresh={reloadRemote} sizes={theirs.sizes} space={theirs.space} onFile={e => download([e])} onSend={download} onDelete={removeRemote} onRename={e => rename("remote", e)} onNewFolder={() => newFolder("remote")} menu={remoteMenu} onDrag={(l, e) => drag("remote", l, e)} />
      </div>
      {ghost && <div className="pointer-events-none fixed z-50 max-w-64 animate-pop truncate rounded-lg border border-primary/50 bg-raised px-3 py-1.5 text-[12.5px] font-medium shadow-xl" style={{ left: ghost.x + 14, top: ghost.y + 10 }}>{ghost.text}</div>}
      <PromptDialog ask={prompt} onClose={() => setPrompt(null)} />
      <PermsDialog ask={perms} onClose={() => setPerms(null)} />
    </div>
  );
}
