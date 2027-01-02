import { ArrowRight, Check, ChevronDown, ChevronUp, CircleAlert, CircleHelp, Clock, Copy, FileSymlink, FolderSearch, Laptop, ListX, Pause, Play, RotateCcw, SkipForward, SquareArrowOutUpRight, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { call, type Job } from "./api";
import { toast, toastError } from "./kit/feedback";
import { cn, fmtBytes, num, plural } from "./kit/lib";
import { Button, Progress } from "./kit/ui";
import { placeName, toPlace } from "./Column";
import { useMenu, type MenuItem } from "./Menu";
import { cols, erasedPct, erases, logs, open, queue, stopErase } from "./state";

const act = (action: string, ids: number[] = []) => { call("queue", { action, ids }).catch(toastError); };
const eta = (s: number) => (!isFinite(s) || s > 360000 ? "" : s < 60 ? `${Math.ceil(s)} s` : s < 3600 ? `${Math.ceil(s / 60)} min` : `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min`);

function Row({ j, onMenu, onFind }: { j: Job; onMenu: (e: React.MouseEvent) => void; onFind: () => void }) {
  const opened = open.use();
  const online = [j.site, j.to].every(id => !id || opened.some(o => o.site.id === id));
  const pct = j.size ? (j.done / j.size) * 100 : j.state === "done" ? 100 : 0;
  const icon = { running: <ArrowRight className="text-accent" />, waiting: <Clock className="text-subtle" />, ask: <CircleHelp className="text-warn" />, done: <Check className="text-ok" />, skipped: <SkipForward className="text-subtle" />, error: <CircleAlert className="text-bad" /> }[j.state];
  const status = j.state === "running" ? (j.dir ? "Leyendo la carpeta" : `${fmtBytes(j.speed)}/s`) : j.state === "error" ? j.error : { waiting: !online ? "Sigue al conectarte" : j.tries ? "Reintentando" : "En espera", ask: "Ya existe: falta tu respuesta", done: "Copiado", skipped: "Salteado" }[j.state];
  return (
    <li onContextMenu={onMenu} onDoubleClick={e => { if (!(e.target as Element).closest("button")) onFind(); }} className="group grid h-9 animate-enter grid-cols-[18px_minmax(0,1.3fr)_minmax(0,1fr)_110px_minmax(0,1fr)_84px] items-center gap-3 rounded-md px-2 text-[12.5px] hover:bg-raised [&>svg]:size-4">
      {icon}
      <span className="truncate" title={j.to ? j.target : j.up ? j.remote : j.local}>{j.name}</span>
      <span className="truncate text-muted">{placeName(ends(j).from.src)} → {placeName(ends(j).to.src)}</span>
      {j.state === "running" && !j.dir ? <Progress value={pct} /> : <span className="text-muted tabular-nums">{j.dir ? "Carpeta" : fmtBytes(j.size)}</span>}
      <span className={cn("truncate text-muted tabular-nums", j.state === "error" && "text-bad")} title={j.error ?? undefined}>{status}</span>
      <span className="flex justify-end">
        <Button size="icon" variant="ghost" className="size-7 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100" title={`Ver en ${toPlace(landed(j).src)}`} aria-label={`Ver dónde está ${j.name}`} onClick={onFind}><FolderSearch /></Button>
        {j.state === "error" && <Button size="icon" variant="ghost" className="size-7" title="Reintentar" aria-label={`Reintentar ${j.name}`} onClick={() => act("retry", [j.id])}><RotateCcw /></Button>}
        {["running", "waiting", "ask", "error"].includes(j.state) && <Button size="icon" variant="ghost" className="size-7" title={j.state === "error" ? "Quitar" : "Cancelar"} aria-label={`Quitar ${j.name}`} onClick={() => act("cancel", [j.id])}><X /></Button>}
      </span>
    </li>
  );
}

/** Un borrado en marcha: primero cuenta y después borra. */
function EraseRow({ e, onMenu }: { e: ReturnType<typeof erases.get>[number]; onMenu: (ev: React.MouseEvent) => void }) {
  const from = useRef({ at: 0, gone: 0 });
  if (e.counted && !from.current.at) from.current = { at: Date.now(), gone: e.gone };
  const spent = (Date.now() - from.current.at) / 1000;
  const rate = from.current.at && spent > 2 ? (e.gone - from.current.gone) / spent : 0;
  const left = rate > 0 ? eta((e.found - e.gone) / rate) : "";
  const pct = erasedPct(e);
  const name = e.paths.length === 1 ? nameOf(e.paths[0]) : plural(e.paths.length, "elemento", "elementos");
  return (
    <li onContextMenu={onMenu} className="grid h-9 animate-enter grid-cols-[18px_minmax(0,1.3fr)_minmax(0,1fr)_110px_minmax(0,1fr)_84px] items-center gap-3 rounded-md px-2 text-[12.5px] hover:bg-raised [&>svg]:size-4">
      <Trash2 className="text-bad" />
      <span className="truncate" title={e.paths.join("\n")}>{name}</span>
      <span className="truncate text-muted">Borrando de {placeName(e.site)}</span>
      {pct === null ? <span className="animate-pulse text-muted">Contando…</span> : <Progress value={pct} />}
      <span className="truncate text-muted tabular-nums">{e.stopping ? "Cancelando…" : pct === null ? `${num(e.found)} hasta ahora` : `${num(e.gone)} de ${num(e.found)}${left && ` (${left})`}`}</span>
      <span className="flex justify-end"><Button size="icon" variant="ghost" className="size-7" disabled={e.stopping} title="Cancelar" aria-label={`Cancelar el borrado de ${name}`} onClick={() => { stopErase(e.id).catch(toastError); }}><X /></Button></span>
    </li>
  );
}

/** Carpeta de una ruta, sea de esta PC o de un dispositivo. */
const dirOf = (p: string) => { const local = p.includes("\\"); const d = p.replace(/[\\/][^\\/]*$/, ""); return local ? (/^[a-z]:$/i.test(d) ? d + "\\" : d) : d || "/"; };
const nameOf = (p: string) => p.split(/[\\/]/).pop() ?? p;
type Show = (src: string | null, path: string, select: string) => void;
/** De dónde sale y a dónde va cada transferencia. */
const ends = (j: Job) => {
  const pc = { src: null as string | null, path: j.local };
  const dev = { src: j.site as string | null, path: j.remote };
  return j.to ? { from: dev, to: { src: j.to as string | null, path: j.target } } : j.up ? { from: pc, to: dev } : { from: dev, to: pc };
};
/** Lo más útil al hacer doble clic: ver dónde quedó. Si todavía no llegó, de dónde sale. */
const landed = (j: Job) => { const e = ends(j); return ["done", "running"].includes(j.state) ? e.to : e.from; };

export function Transfers({ onShow }: { onShow: Show }) {
  const menu = useMenu();
  const shown = cols.use();
  const q = queue.use();
  const log = logs.use();
  // Un borrado corto termina antes de que valga la pena mostrarlo.
  const erasing = erases.use().filter(e => e.told);
  const [tab, setTab] = useState<"queue" | "log" | null>(null);
  const active = q.waiting + q.running + q.ask;
  const was = useRef(0);
  const busy = useRef(false);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  // Con equipos en pantalla, el registro muestra lo de esos.
  const lines = log.filter(l => !shown.length || shown.some(c => c.src === l.site)).slice(-500);
  const options = (j: Job): MenuItem[] => {
    const e = ends(j);
    const see = (at: { src: string | null; path: string }): MenuItem => ({ label: `Ver en ${toPlace(at.src)}`, icon: at.src ? <FolderSearch /> : <Laptop />, run: () => onShow(at.src, dirOf(at.path), nameOf(at.path)) });
    const pending = ["running", "waiting", "ask", "error"].includes(j.state);
    return [
      see(e.to), see(e.from),
      ...(j.to ? [] : [{ label: "Abrir la carpeta en el Explorador", icon: <SquareArrowOutUpRight />, run: () => { call("reveal", { path: j.local }).catch(toastError); } }]),
      ...(!j.to && !j.dir && (j.up || j.state === "done") ? [{ label: "Abrir archivo", icon: <FileSymlink />, run: () => { call("open", { path: j.local }).catch(toastError); } }] : []),
      { label: "Copiar ruta de destino", icon: <Copy />, run: () => { navigator.clipboard.writeText(e.to.path).then(() => toast("Ruta copiada."), toastError); } },
      "-",
      ...(j.state === "error" ? [{ label: "Reintentar", icon: <RotateCcw />, run: () => act("retry", [j.id]) }] : []),
      pending && j.state !== "error" ? { label: "Cancelar", icon: <X />, danger: true, run: () => act("cancel", [j.id]) } : { label: "Quitar de la lista", icon: <X />, run: () => act("cancel", [j.id]) },
    ];
  };
  const general = (): MenuItem[] => [
    ...(active > 0 || q.paused ? [{ label: q.paused ? "Seguir" : "Pausar todo", icon: q.paused ? <Play /> : <Pause />, run: () => act(q.paused ? "resume" : "pause") }] : []),
    ...(q.errors > 0 ? [{ label: `Reintentar ${plural(q.errors, "falla", "fallas")}`, icon: <RotateCcw />, run: () => act("retry") }] : []),
    ...(total > active ? [{ label: "Limpiar las terminadas", icon: <ListX />, run: () => act("clear") }] : []),
    ...(active > 0 ? ["-" as const, { label: "Cancelar todo", icon: <X />, danger: true, run: () => act("cancel") }] : []),
  ];
  useEffect(() => { if (stick.current && box.current && tab === "log") box.current.scrollTop = box.current.scrollHeight; }, [log, tab]);
  const total = active + q.done + q.errors;
  // Al empezar una tanda se abre sola; si la cerrás mientras corre, queda cerrada.
  useEffect(() => { if (total > was.current && (!was.current || !busy.current)) setTab(t => t ?? "queue"); was.current = total; busy.current = active > 0; }, [total, active]);
  const wiping = erasing.length > 0;
  useEffect(() => { if (wiping) setTab(t => t ?? "queue"); }, [wiping]);
  const Tab = ({ id, children }: { id: "queue" | "log"; children: React.ReactNode }) => <button type="button" aria-expanded={tab === id} onClick={() => setTab(tab === id ? null : id)} className={cn("h-7 rounded-md px-2.5 text-[12.5px] font-medium text-muted hover:text-fg", tab === id && "bg-raised text-fg")}>{children}</button>;
  return (
    <section className="shrink-0 overflow-hidden rounded-xl border bg-surface" aria-label="Transferencias y registro">
      <header className="flex h-10 items-center gap-1 px-2">
        <Tab id="queue">Transferencias{total + erasing.length > 0 && <span className="ml-1.5 text-subtle tabular-nums">{total + erasing.length}</span>}</Tab><Tab id="log">Registro</Tab>
        <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5 text-[12.5px] text-muted tabular-nums">
          {wiping && <span className="truncate pr-1.5 text-bad">Borrando{erasing.length === 1 && erasedPct(erasing[0]) !== null ? ` ${Math.floor(erasedPct(erasing[0])!)}%` : "…"}</span>}
          {active > 0 && <span className="truncate pr-1.5">{q.paused ? "En pausa" : q.running ? `${fmtBytes(q.speed)}/s` : ""}{q.left > 0 && `, faltan ${fmtBytes(q.left)}`}{!q.paused && q.speed > 1000 && eta(q.left / q.speed) && ` (${eta(q.left / q.speed)})`}</span>}
          {q.errors > 0 && <Button size="sm" variant="ghost" icon={<RotateCcw />} onClick={() => act("retry")}>Reintentar {plural(q.errors, "falla", "fallas")}</Button>}
          {(active > 0 || q.paused) && <Button size="sm" variant="ghost" icon={q.paused ? <Play /> : <Pause />} onClick={() => act(q.paused ? "resume" : "pause")}>{q.paused ? "Seguir" : "Pausar"}</Button>}
          {active > 0 && <Button size="sm" variant="ghost" icon={<X />} onClick={() => act("cancel")}>Cancelar todo</Button>}
          {!active && total > 0 && <Button size="sm" variant="ghost" icon={<ListX />} onClick={() => act("clear")}>Limpiar lista</Button>}
          <Button size="icon" variant="ghost" className="size-7" aria-label={tab ? "Achicar" : "Mostrar"} onClick={() => setTab(tab ? null : "queue")}>{tab ? <ChevronDown /> : <ChevronUp />}</Button>
        </div>
      </header>
      {tab === "queue" && <div onContextMenu={e => { const g = general(); if (g.length) menu.show(e, g); }} className="h-[min(11rem,24vh)] animate-unfold overflow-y-auto border-t p-1.5">{q.jobs.length || wiping ? <ul>{erasing.map(e => <EraseRow key={e.id} e={e} onMenu={ev => { ev.stopPropagation(); menu.show(ev, [{ label: "Cancelar el borrado", icon: <X />, danger: true, run: () => { stopErase(e.id).catch(toastError); } }]); }} />)}{q.jobs.map(j => <Row key={j.id} j={j} onMenu={e => { e.stopPropagation(); menu.show(e, options(j)); }} onFind={() => { const at = landed(j); onShow(at.src, dirOf(at.path), nameOf(at.path)); }} />)}{total > q.jobs.length && <li className="px-2 py-2 text-[12.5px] text-subtle">y {plural(total - q.jobs.length, "más", "más")}</li>}</ul> : <p className="py-12 text-center text-[13px] text-muted">Acá vas a ver lo que se copia. Arrastrá archivos de un equipo a otro para empezar.</p>}</div>}
      {tab === "log" && <div ref={box} onScroll={e => { const t = e.currentTarget; stick.current = t.scrollHeight - t.scrollTop - t.clientHeight < 30; }} className="h-[min(11rem,24vh)] animate-unfold overflow-y-auto border-t p-2.5 font-mono text-[12px] leading-relaxed select-text">{lines.map(l => (
        <div key={l.id} className={cn("break-all whitespace-pre-wrap", { ">": "text-accent", "<": "text-muted", "!": "text-bad", i: "text-fg" }[l.kind])}><span className="text-subtle">{l.at.toLocaleTimeString("es-AR", { hour12: false })} </span>{l.kind === ">" ? "→ " : l.kind === "<" ? "← " : ""}{l.text}</div>
      ))}{!lines.length && <p className="py-11 text-center font-sans text-[13px] text-muted">Acá vas a ver lo que se dicen tu PC y el dispositivo.</p>}</div>}
      {menu.view}
    </section>
  );
}
