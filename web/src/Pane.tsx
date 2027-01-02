import { ArrowDown, ArrowLeft, ArrowUp, ChevronRight, CornerLeftUp, Ellipsis, File, FileArchive, FileCode, FileImage, FileMusic, FileText, FileVideo, Folder, FolderInput, FolderPlus, HardDrive, Package, RefreshCw, Search, Send, Star, X, type LucideIcon } from "lucide-react";
import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import type { Entry } from "./api";
import { fmtDate } from "./dialogs";
import { cn, fmtBytes, plural } from "./kit/lib";
import { Button, Loading } from "./kit/ui";
import type { Size, Space } from "./sizes";
import { useMenu, type MenuItem } from "./Menu";
import { settings } from "./state";

const ROW = 30;
type Sort = { key: "name" | "size" | "mtime" | "perm"; desc: boolean };
export type Mark = "only" | "newer" | "older" | "size";
/** Hacia dónde se navegó: marca de qué lado entra la lista. */
export type Way = "back" | "ahead";
export type PaneHandle = { focus: () => void };

type Props = {
  pane: number; /** Cómo se llama el lugar que muestra. */ name: string; /** Es el panel que se está usando: solo ahí queda algo elegido. */ current: boolean; onCurrent: () => void; /** Muestra un dispositivo, no esta PC. */ far: boolean; /** Texto del botón para copiar lo elegido; null si no hay a dónde. */ sending: string | null; title: ReactNode; headMenu: MenuItem[]; onClose?: () => void; /** Archivo que hay que dejar elegido y a la vista. */ found: { name: string } | null; emptyHint: string; canBack: boolean; path: string; entries: Entry[]; hidden?: Set<string>; loading: boolean; error: string | null; marks?: Map<string, Mark>;
  /** Lo que se está borrando, con cuánto lleva. */ fading?: Map<string, number | null>;
  sizes: Map<string, Size>; /** `null`: el equipo no lo informa. */ space?: Space | null;
  drives?: string[]; favorites: string[]; onFavorite: (path: string) => void; dropping: boolean; onOpen: (path: string) => void; onStep: (n: 1 | -1) => void; way?: Way; onRefresh: () => void; onUp: () => void; canUp: boolean;
  onNewFolder: () => void; onDelete: (e: Entry[]) => void; onRename: (e: Entry) => void; onSend: (e: Entry[], at: { clientX: number; clientY: number }) => void; menu: (e: Entry[]) => MenuItem[]; onDrag: (e: Entry[], ev: PointerEvent) => void;
  /** Carpeta de este panel sobre la que se está por soltar. */ over?: string | null; /** Lo elegido para mover, hasta que se diga a dónde. */ moving?: { dir: string; names: string[] } | null;
  onMove: (e: Entry[]) => void; onMoveHere: () => void; onMoveCancel: () => void;
};

const EXT: [RegExp, LucideIcon, string][] = [
  [/\.(png|jpe?g|gif|webp|bmp|svg|ico|heic|tiff?|dds|psd)$/i, FileImage, "text-[#c084fc]"], [/\.(mp4|mkv|avi|mov|webm|wmv|m4v|ts)$/i, FileVideo, "text-[#f472b6]"],
  [/\.(mp3|flac|wav|ogg|m4a|aac|opus)$/i, FileMusic, "text-[#22d3ee]"], [/\.(zip|rar|7z|t?gz|tar|xz|bz2|zst)$/i, FileArchive, "text-[#fbbf24]"],
  [/\.(pkg|iso|nsp|xci|nsz|exe|msi|apk|deb|rpm|cia|vpk|bin|img|wbfs|chd|elf)$/i, Package, "text-[#fb923c]"],
  [/\.(jsx?|tsx?|py|rs|c|cpp|h|cs|java|php|html?|css|json|xml|ya?ml|toml|sh|bat|ps1|sql|lua|go)$/i, FileCode, "text-[#4ade80]"], [/\.(txt|md|pdf|docx?|rtf|log|cfg|conf|ini|csv|xlsx?)$/i, FileText, "text-[#60a5fa]"],
];
function FileIcon({ e }: { e: Entry }) {
  if (e.dir) return <Folder className="size-4 shrink-0 fill-primary/25 text-accent" />;
  const [, Icon, color] = EXT.find(([re]) => re.test(e.name)) ?? [null, File, "text-subtle"];
  return <Icon className={cn("size-4 shrink-0", color)} />;
}

const MARK: Record<Mark, { text: string; cls: string }> = {
  only: { text: "Solo acá", cls: "bg-ok" }, newer: { text: "Más nuevo que el del otro lado", cls: "bg-primary" }, older: { text: "Más viejo que el del otro lado", cls: "bg-warn" }, size: { text: "Tamaño distinto", cls: "bg-bad" },
};

/** Lo que ocupa una carpeta: mientras se calcula va subiendo. */
function FolderSize({ s }: { s?: Size }) {
  if (!s) return null;
  if (!s.done) return <span className="animate-pulse text-subtle" title="Calculando…">{s.size ? fmtBytes(s.size) : "…"}</span>;
  if (s.partial) return <span title="Hay carpetas adentro que no se pudieron leer: puede ocupar más">{s.size ? `${fmtBytes(s.size)}+` : "?"}</span>;
  return <span className="animate-fade">{fmtBytes(s.size)}</span>;
}

/** Nombre corto de una carpeta: lo último de la ruta. */
export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? "/";
export const same = (a: string, b: string) => { const plain = (p: string) => p.replace(/(.)[\\/]+$/, "$1"); return a.includes("\\") ? plain(a).toLowerCase() === plain(b).toLowerCase() : plain(a) === plain(b); };
/** Agrega o quita una carpeta de la lista. */
export const toggleFolder = (list: string[], path: string) => (list.some(f => same(f, path)) ? list.filter(f => !same(f, path)) : [...list, path]);

const crumbs = (path: string, local: boolean) => {
  const parts = path.split(local ? "\\" : "/").filter(Boolean);
  const list = parts.map((name, i) => ({ name, path: local ? parts.slice(0, i + 1).join("\\") + (i === 0 ? "\\" : "") : "/" + parts.slice(0, i + 1).join("/") }));
  return local ? list : [{ name: "/", path: "/" }, ...list];
};

export const Pane = forwardRef<PaneHandle, Props>(function Pane(props, ref) {
  const { path, entries, loading, error, marks, sizes, space } = props;
  const conf = settings.use();
  const [sort, setSort] = useState<Sort>({ key: "name", desc: false });
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [cursor, setCursor] = useState<string | null>(null);
  const anchor = useRef<string | null>(null);
  const [filter, setFilter] = useState("");
  const [filtering, setFiltering] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const menu = useMenu();
  const [view, setView] = useState({ top: 0, height: 400 });
  const box = useRef<HTMLDivElement>(null);
  const trail = useRef<HTMLDivElement>(null);
  useImperativeHandle(ref, () => ({ focus: () => box.current?.focus() }));

  const rows = useMemo(() => {
    const text = filter.trim().toLowerCase();
    const list = entries.filter(e => (conf?.show_hidden || !(e.name.startsWith(".") || props.hidden?.has(e.name))) && (!text || e.name.toLowerCase().includes(text)));
    const cmp = new Intl.Collator("es", { numeric: true, sensitivity: "base" });
    const way = sort.desc ? -1 : 1;
    const value = (e: Entry) => (sort.key === "size" && e.dir ? sizes.get(e.name)?.size ?? 0 : sort.key === "mtime" ? e.mtime ?? 0 : e.size);
    return list.sort((a, b) => +b.dir - +a.dir || (sort.key === "name" ? 0 : sort.key === "perm" ? cmp.compare(a.perm ?? "", b.perm ?? "") : value(a) - value(b)) * way || cmp.compare(a.name, b.name) * (sort.key === "name" ? way : 1));
  }, [entries, filter, sort, conf?.show_hidden, props.hidden, sort.key === "size" && sizes]);
  const selected = useMemo(() => rows.filter(e => picked.has(e.name)), [rows, picked]);

  // Al cambiar de carpeta se empieza de cero; al refrescar se conserva la selección.
  useEffect(() => { setPicked(new Set()); setCursor(null); setFilter(""); setFiltering(false); setEditing(null); if (box.current) box.current.scrollTop = 0; }, [path]);
  useLayoutEffect(() => {
    const el = box.current!;
    const measure = () => setView({ top: el.scrollTop, height: el.clientHeight });
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    el.addEventListener("scroll", measure, { passive: true });
    return () => { ro.disconnect(); el.removeEventListener("scroll", measure); };
  }, []);
  // La ruta se ve siempre desde el final, también cuando el panel cambia de ancho.
  useEffect(() => {
    const el = trail.current;
    if (!el) return;
    const end = () => el.scrollTo(99999, 0);
    const ro = new ResizeObserver(end);
    ro.observe(el); end();
    return () => ro.disconnect();
  }, [path, editing === null]);
  useEffect(() => { if (!props.current) setPicked(p => (p.size ? new Set() : p)); }, [props.current]);

  const range = useCallback((to: string) => {
    const a = rows.findIndex(r => r.name === anchor.current);
    const b = rows.findIndex(r => r.name === to);
    return new Set(rows.slice(Math.min(Math.max(a, 0), b), Math.max(a, b) + 1).map(r => r.name));
  }, [rows]);
  const choose = (name: string, ev: { ctrlKey: boolean; shiftKey: boolean }) => {
    props.onCurrent();
    setCursor(name);
    if (ev.shiftKey && anchor.current) return setPicked(range(name));
    anchor.current = name;
    if (ev.ctrlKey) setPicked(p => { const n = new Set(p); if (!n.delete(name)) n.add(name); return n; });
    else setPicked(new Set([name]));
  };
  const full = (name: string) => (props.far ? path.replace(/\/?$/, "/") : path.replace(/\\?$/, "\\")) + name;
  const aimed = (to: string) => !!props.over && same(props.over, to) && "bg-primary/30 text-fg ring-1 ring-primary ring-inset";
  const enter = (e: Entry, at: { clientX: number; clientY: number }) => (e.dir ? props.onOpen(full(e.name)) : props.onSend([e], at));
  /** Lugar para un menú pedido con el teclado: al lado de la fila elegida. */
  const spot = () => { const r = box.current!.getBoundingClientRect(); const i = Math.max(0, rows.findIndex(x => x.name === cursor)); return { clientX: r.left + 40, clientY: Math.min(r.bottom - 20, r.top + (i + 1) * ROW - box.current!.scrollTop) }; };
  // Un archivo que se pidió ver desde las transferencias.
  useEffect(() => {
    if (!props.found) return;
    const i = rows.findIndex(r => r.name === props.found!.name);
    if (i < 0) return;
    props.onCurrent(); setPicked(new Set([props.found.name])); setCursor(props.found.name); anchor.current = props.found.name;
    box.current!.scrollTop = Math.max(0, i * ROW - box.current!.clientHeight / 2);
    box.current!.focus();
  }, [props.found]);

  const press = (e: Entry, ev: PointerEvent) => {
    if (ev.button !== 0) return;
    box.current?.focus();
    const already = picked.has(e.name) && !ev.ctrlKey && !ev.shiftKey;
    if (!already) choose(e.name, ev);
    if (ev.ctrlKey || ev.shiftKey) return;
    const items = already ? selected : [e];
    const { clientX: x, clientY: y } = ev;
    const move = (m: globalThis.PointerEvent) => { if (Math.hypot(m.clientX - x, m.clientY - y) > 6) { done(); props.onDrag(items, ev); } };
    const up = () => { done(); if (already) choose(e.name, { ctrlKey: false, shiftKey: false }); };
    const done = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); };
    addEventListener("pointermove", move); addEventListener("pointerup", up);
  };
  const context = (ev: MouseEvent, e?: Entry) => {
    ev.preventDefault();
    let list = selected;
    if (e && !picked.has(e.name)) { choose(e.name, { ctrlKey: false, shiftKey: false }); list = [e]; }
    if (!e) { setPicked(new Set()); list = []; }
    menu.show(ev, props.menu(list));
  };
  const key = (ev: KeyboardEvent) => {
    if (ev.target !== box.current) return;
    const i = rows.findIndex(r => r.name === cursor);
    const go = (n: number) => {
      const next = rows[Math.max(0, Math.min(rows.length - 1, n))];
      if (!next) return;
      choose(next.name, { ctrlKey: false, shiftKey: ev.shiftKey });
      const at = rows.indexOf(next) * ROW;
      const el = box.current!;
      if (at < el.scrollTop) el.scrollTop = at; else if (at + ROW > el.scrollTop + el.clientHeight) el.scrollTop = at + ROW - el.clientHeight;
    };
    const page = Math.floor(view.height / ROW) - 1;
    const keys: Record<string, () => void> = {
      ArrowDown: () => go(i + 1), ArrowUp: () => go(i < 0 ? 0 : i - 1), PageDown: () => go(i + page), PageUp: () => go(i - page), Home: () => go(0), End: () => go(rows.length - 1),
      Enter: () => { if (selected.length === 1) enter(selected[0], spot()); else if (selected.length) props.onSend(selected, spot()); },
      Backspace: () => props.canUp && props.onUp(), F5: props.onRefresh, Delete: () => selected.length && props.onDelete(selected),
      F2: () => selected.length === 1 && props.onRename(selected[0]), F7: props.onNewFolder, Escape: () => { props.onMoveCancel(); setPicked(new Set()); setFilter(""); setFiltering(false); },
    };
    if (ev.ctrlKey && ev.key.toLowerCase() === "a") { ev.preventDefault(); props.onCurrent(); return setPicked(new Set(rows.map(r => r.name))); }
    if (ev.ctrlKey && ev.key.toLowerCase() === "f") { ev.preventDefault(); return setFiltering(true); }
    if (ev.ctrlKey && ev.key.toLowerCase() === "x" && selected.length) { ev.preventDefault(); return props.onMove(selected); }
    if (ev.ctrlKey && ev.key.toLowerCase() === "v" && props.moving) { ev.preventDefault(); return props.onMoveHere(); }
    if (ev.ctrlKey && ev.key.toLowerCase() === "l") { ev.preventDefault(); return setEditing(path); }
    if (ev.altKey && (ev.key === "ArrowLeft" || ev.key === "ArrowRight")) { ev.preventDefault(); return props.onStep(ev.key === "ArrowLeft" ? -1 : 1); }
    if (keys[ev.key]) { ev.preventDefault(); return keys[ev.key](); }
    if (ev.key.length === 1 && !ev.ctrlKey && !ev.altKey && ev.key !== " ") {
      const from = rows.slice(i + 1).concat(rows.slice(0, i + 1));
      const hit = from.find(r => r.name.toLowerCase().startsWith(ev.key.toLowerCase()));
      if (hit) go(rows.indexOf(hit));
    }
  };

  const first = Math.max(0, Math.floor(view.top / ROW) - 6);
  const visible = rows.slice(first, first + Math.ceil(view.height / ROW) + 12);
  const starred = props.favorites.some(f => same(f, path));
  // Sin nada elegido se suma toda la carpeta, solo cuando ya se sabe lo que ocupa cada una.
  const counted = selected.length ? selected : rows;
  const total = counted.reduce((n, e) => n + (e.dir ? sizes.get(e.name)?.size ?? 0 : e.size), 0);
  const known = counted.every(e => !e.dir || e.link || sizes.get(e.name)?.done);
  const used = space?.total ? 1 - space.free / space.total : 0;
  const remote = props.far;
  const trailTo = crumbs(path, !remote);
  const above = trailTo[trailTo.length - 2]?.path;
  const taken = props.moving && same(props.moving.dir, path) ? props.moving.names : [];
  const cols = cn("grid-cols-[minmax(0,1fr)_72px] @min-[400px]:grid-cols-[minmax(0,1fr)_78px_100px]", remote && "@min-[470px]:grid-cols-[minmax(0,1fr)_78px_100px_38px]");
  const wide = "hidden @min-[400px]:block";
  const widest = "hidden @min-[470px]:block";
  const Head = ({ id, children, className }: { id: Sort["key"]; children: ReactNode; className?: string }) => (
    <button type="button" onClick={() => setSort(s => ({ key: id, desc: s.key === id ? !s.desc : id === "size" || id === "mtime" }))} aria-label={`Ordenar por ${children}`} className={cn("flex items-center gap-1 truncate hover:text-fg", sort.key === id && "text-fg", className)}>
      {children}{sort.key === id && (sort.desc ? <ArrowDown className="size-3" /> : <ArrowUp className="size-3" />)}
    </button>
  );

  return (
    <section data-pane={props.pane} data-name={props.name} aria-label={props.name} className={cn("@container relative flex min-w-68 flex-1 animate-enter flex-col overflow-hidden rounded-xl border bg-surface transition-[border-color,box-shadow] duration-200", props.dropping && "border-primary ring-2 ring-primary/40")}>
      <header className="flex h-12 shrink-0 items-center gap-0.5 pr-2 pl-2.5" onContextMenu={e => props.headMenu.length && menu.show(e, props.headMenu)}>
        <h2 className="mr-auto flex min-w-0 items-center gap-2.5 pr-1 text-[14.5px] font-semibold">{props.title}</h2>
        <Button size="icon" variant="ghost" className="size-7" title="Buscar en esta carpeta (Ctrl+F)" aria-label="Buscar en esta carpeta" onClick={() => { setFiltering(!filtering); setFilter(""); }}><Search /></Button>
        <Button size="icon" variant="ghost" className="size-7" title="Carpeta nueva (F7)" aria-label="Carpeta nueva" onClick={props.onNewFolder}><FolderPlus /></Button>
        <Button size="icon" variant="ghost" className="size-7" title="Actualizar (F5)" aria-label="Actualizar" onClick={props.onRefresh}><RefreshCw className={cn(loading && "animate-spin")} /></Button>
        {props.headMenu.length > 0 && <Button size="icon" variant="ghost" className="size-7" title="Más opciones" aria-label={`Más opciones de ${props.name}`} aria-haspopup="menu" onClick={e => { const r = e.currentTarget.getBoundingClientRect(); menu.show({ clientX: r.right - 260, clientY: r.bottom + 4 }, props.headMenu); }}><Ellipsis /></Button>}
        {props.onClose && <Button size="icon" variant="ghost" className="size-7" title={props.far ? "Sacar de la pantalla (sigue conectado)" : "Sacar de la pantalla"} aria-label={`Sacar ${props.name} de la pantalla`} onClick={props.onClose}><X /></Button>}
      </header>
      <div className="flex h-9.5 shrink-0 items-center gap-1 border-b px-2.5 pb-2">
        <Button size="icon" variant="ghost" className="size-7" title="Atrás (Alt+←)" aria-label="Atrás" disabled={!props.canBack} onClick={() => props.onStep(-1)}><ArrowLeft /></Button>
        <Button size="icon" variant="ghost" data-drop={above} className={cn("size-7", above && aimed(above))} title="Subir un nivel (Retroceso)" aria-label="Subir un nivel" disabled={!props.canUp} onClick={props.onUp}><CornerLeftUp /></Button>
        {editing === null ? (
          <div ref={trail} className="no-bar flex h-7 min-w-0 flex-1 cursor-text items-center overflow-x-auto rounded-md bg-rail px-1.5 text-[12.5px]" onClick={e => e.target === e.currentTarget && setEditing(path)} title="Clic para escribir la carpeta (Ctrl+L)">
            {trailTo.map((c, i, all) => (
              <span key={c.path} className="flex shrink-0 items-center">{i > (remote ? 1 : 0) && <ChevronRight className="size-3 text-subtle" />}<button type="button" data-drop={c.path} onClick={() => props.onOpen(c.path)} className={cn("rounded px-1 py-0.5 whitespace-pre hover:bg-hover", i === all.length - 1 ? "text-fg" : "text-muted", aimed(c.path))}>{c.name}</button></span>
            ))}
          </div>
        ) : (
          <form className="min-w-0 flex-1" onSubmit={e => { e.preventDefault(); props.onOpen(editing.trim() || path); setEditing(null); box.current?.focus(); }}>
            <input autoFocus aria-label="Carpeta" value={editing} spellCheck={false} onFocus={e => e.target.select()} onChange={e => setEditing(e.target.value)} onBlur={() => setEditing(null)} onKeyDown={e => e.key === "Escape" && setEditing(null)}
              className="h-7 w-full rounded-md border border-primary/60 bg-rail px-2 text-[12.5px] outline-none select-text" />
          </form>
        )}
        <Button size="icon" variant="ghost" className={cn("size-7", starred && "text-warn hover:text-warn [&_svg]:fill-current")} title={starred ? "Quitar de carpetas favoritas" : "Agregar a carpetas favoritas"} aria-label="Carpeta favorita" aria-pressed={starred} disabled={!path} onClick={() => props.onFavorite(path)}><Star key={+starred} className={cn(starred && "animate-pop")} /></Button>
      </div>
      {props.drives && props.drives.length > 1 && (
        <nav aria-label="Discos" className="no-bar flex shrink-0 gap-1 overflow-x-auto border-b px-2.5 py-1.5">{props.drives.map(d => (
          <button key={d} type="button" data-drop={d} onClick={() => props.onOpen(d)} className={cn("flex shrink-0 items-center gap-1 rounded-md px-2 py-0.5 text-[12px] text-muted hover:bg-hover hover:text-fg", path.toUpperCase().startsWith(d) && "bg-raised text-fg", aimed(d))}><HardDrive className="size-3" />{d.slice(0, 2)}</button>
        ))}</nav>
      )}
      {props.favorites.length > 0 && (
        <nav aria-label="Carpetas favoritas" className="flex max-h-17 shrink-0 flex-wrap gap-1 overflow-y-auto border-b px-2.5 py-1.5">
          <Star className="mt-1 mr-0.5 size-3.5 shrink-0 fill-current text-warn" />
          {props.favorites.map(f => <button key={f} type="button" data-drop={f} title={f} onClick={() => props.onOpen(f)} className={cn("max-w-44 shrink-0 truncate rounded-md px-2 py-0.5 text-[12px] text-muted hover:bg-hover hover:text-fg", same(f, path) && "bg-raised text-fg", aimed(f))}>{folderName(f)}</button>)}
        </nav>
      )}
      {props.moving && (
        <div className="flex shrink-0 animate-enter items-center gap-2 border-b bg-primary/12 px-3 py-1.5 text-[12.5px]">
          <FolderInput className="size-4 shrink-0 text-accent" />
          <span className="min-w-0 flex-1 truncate" title={props.moving.names.join("\n")}>{taken.length ? "Entrá a la carpeta donde lo querés." : <>Mover {props.moving.names.length === 1 ? `«${props.moving.names[0]}»` : plural(props.moving.names.length, "elemento", "elementos")} a esta carpeta</>}</span>
          <Button size="sm" variant="primary" disabled={!!taken.length || loading} title="Mover acá (Ctrl+V)" onClick={props.onMoveHere}>Mover acá</Button>
          <Button size="sm" variant="ghost" onClick={props.onMoveCancel}>Cancelar</Button>
        </div>
      )}
      {filtering && (
        <div className="flex shrink-0 animate-enter items-center gap-2 border-b px-3 py-1.5"><Search className="size-3.5 text-subtle" /><input autoFocus aria-label="Buscar en esta carpeta" placeholder="Buscar en esta carpeta" value={filter} onChange={e => setFilter(e.target.value)} onKeyDown={e => { if (e.key === "Escape") { setFiltering(false); setFilter(""); box.current?.focus(); } if (e.key === "Enter" || e.key === "ArrowDown") { e.preventDefault(); box.current?.focus(); } }} className="h-6 min-w-0 flex-1 bg-transparent text-[13px] outline-none select-text placeholder:text-subtle" />
          <button type="button" aria-label="Cerrar búsqueda" onClick={() => { setFiltering(false); setFilter(""); }} className="text-subtle hover:text-fg"><X className="size-3.5" /></button></div>
      )}
      <div className={cn("grid h-7 shrink-0 items-center gap-2 border-b px-3 text-[12px] text-subtle", cols)}>
        <Head id="name">Nombre</Head><Head id="size" className="justify-end">Tamaño</Head><Head id="mtime" className="hidden @min-[400px]:flex">Modificado</Head>{remote && <Head id="perm" className="hidden @min-[470px]:flex">Perm.</Head>}
      </div>
      <div ref={box} tabIndex={0} role="listbox" aria-multiselectable aria-label={`Archivos de ${props.name}`} onKeyDown={key} onContextMenu={e => context(e)} onPointerDown={e => e.target === e.currentTarget && setPicked(new Set())}
        className="relative min-h-0 flex-1 overflow-x-hidden overflow-y-auto outline-none focus-visible:outline-none">
        <div key={path} className={props.way === "back" ? "animate-back" : "animate-ahead"} onPointerDown={e => e.target === e.currentTarget && setPicked(new Set())}>
        {error ? (
          <div className="grid place-items-center gap-3 px-6 py-10 text-center"><p className="text-[13px] text-muted">{error}</p><Button size="sm" icon={<RefreshCw />} onClick={props.onRefresh}>Reintentar</Button></div>
        ) : loading && !entries.length ? <Loading /> : !rows.length ? (
          <p className="pointer-events-none px-6 py-10 text-center text-[13px] text-muted">{filter ? "Nada coincide con la búsqueda." : props.emptyHint}</p>
        ) : (
          <div style={{ height: rows.length * ROW }} className="relative" onPointerDown={e => e.target === e.currentTarget && setPicked(new Set())}>
            {visible.map((e, i) => {
              const on = picked.has(e.name);
              const mark = marks?.get(e.name);
              const fade = props.fading?.get(e.name);
              return (
                <div key={e.name} role="option" aria-selected={on} data-drop={e.dir ? full(e.name) : undefined} style={{ top: (first + i) * ROW, height: ROW }} onPointerDown={ev => press(e, ev)} onDoubleClick={ev => enter(e, ev)} onContextMenu={ev => { ev.stopPropagation(); context(ev, e); }}
                  className={cn("absolute inset-x-1 grid items-center gap-2 rounded-md px-2 text-[13px] transition-[background-color,opacity] duration-100", cols, on ? "bg-primary/22" : "hover:bg-raised", props.current && cursor === e.name && "ring-1 ring-primary/50 ring-inset", (loading || taken.includes(e.name) || fade !== undefined) && "opacity-60", e.dir && aimed(full(e.name)))}>
                  <span className="flex min-w-0 items-center gap-2"><FileIcon e={e} /><span className="truncate whitespace-pre" title={e.name.length > 30 ? e.name : undefined}>{e.name}</span>{e.link && <span className="shrink-0 text-[11px] text-subtle">enlace</span>}{fade !== undefined && <span className="shrink-0 text-[11px] text-bad tabular-nums">{fade === null ? "Borrando…" : `Borrando ${Math.floor(fade)}%`}</span>}{mark && <i title={MARK[mark].text} className={cn("size-2 shrink-0 rounded-full", MARK[mark].cls)} />}</span>
                  <span className="text-right text-[12.5px] whitespace-nowrap text-muted tabular-nums">{e.dir ? <FolderSize s={sizes.get(e.name)} /> : fmtBytes(e.size)}</span>
                  <span className={cn("truncate text-[12.5px] text-muted tabular-nums", wide)}>{fmtDate(e.mtime)}</span>
                  {remote && <span className={cn("text-[12px] text-subtle tabular-nums", widest)}>{e.perm}</span>}
                </div>
              );
            })}
          </div>
        )}
        </div>
      </div>
      {selected.length > 0 && props.sending && (
        <div className="flex shrink-0 animate-enter items-center gap-2 border-t bg-primary/10 px-3 py-1.5 text-[12.5px]">
          <span className="min-w-0 flex-1 truncate">{plural(selected.length, "elegido", "elegidos")}{total > 0 && `, ${fmtBytes(total)}${known ? "" : "…"}`}</span>
          <Button size="sm" variant="primary" icon={<Send />} className="max-w-52 min-w-0 [&>span]:truncate" onClick={e => { const r = e.currentTarget.getBoundingClientRect(); props.onSend(selected, { clientX: r.right - 260, clientY: r.top - 40 }); }}>{props.sending}</Button>
        </div>
      )}
      <footer className="flex h-7.5 shrink-0 items-center justify-between gap-2 border-t px-3 text-[12px] text-muted">
        <span className="min-w-0 flex-1 truncate">{selected.length && !props.sending ? plural(selected.length, "elegido", "elegidos") : `${plural(rows.filter(r => r.dir).length, "carpeta", "carpetas")}, ${plural(rows.filter(r => !r.dir).length, "archivo", "archivos")}`}{total > 0 && !selected.length && known && `, ${fmtBytes(total)}`}</span>
        {space && (
          <span className="flex shrink-0 items-center gap-2 tabular-nums" title={space.total ? `Ocupado: ${fmtBytes(space.total - space.free)} de ${fmtBytes(space.total)}` : "El dispositivo solo informa cuánto queda libre"}>
            {space.total && <span aria-hidden className="hidden h-1.5 w-16 overflow-hidden rounded-full bg-line-strong @min-[400px]:block"><i className={cn("block h-full rounded-full transition-[width] duration-500", used > 0.97 ? "bg-bad" : used > 0.9 ? "bg-warn" : "bg-primary")} style={{ width: `${used * 100}%` }} /></span>}
            <span>{fmtBytes(space.free)} libres{space.total && <span className="hidden text-subtle @min-[400px]:inline"> de {fmtBytes(space.total)}</span>}</span>
          </span>
        )}
        {remote && space === null && <span className="hidden shrink-0 text-subtle @min-[400px]:block" title="Este servidor no tiene forma de decir cuánto espacio le queda">Sin dato de espacio</span>}
              </footer>
      {menu.view}
    </section>
  );
});
