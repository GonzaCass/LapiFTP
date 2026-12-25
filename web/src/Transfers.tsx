import { ArrowDown, ArrowRight, ArrowUp, Check, ChevronDown, ChevronUp, CircleAlert, CircleHelp, Clock, ListX, Pause, Play, RotateCcw, SkipForward, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { call, type Job } from "./api";
import { toastError } from "./kit/feedback";
import { cn, fmtBytes, plural } from "./kit/lib";
import { Button, Progress } from "./kit/ui";
import { logs, open, queue, siteName } from "./state";

const act = (action: string, ids: number[] = []) => { call("queue", { action, ids }).catch(toastError); };
const eta = (s: number) => (!isFinite(s) || s > 360000 ? "" : s < 60 ? `${Math.ceil(s)} s` : s < 3600 ? `${Math.ceil(s / 60)} min` : `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min`);

function Row({ j }: { j: Job }) {
  const opened = open.use();
  const online = [j.site, j.to].every(id => !id || opened.some(o => o.site.id === id));
  const pct = j.size ? (j.done / j.size) * 100 : j.state === "done" ? 100 : 0;
  const icon = { running: j.to ? <ArrowRight className="text-accent" /> : j.up ? <ArrowUp className="text-ok" /> : <ArrowDown className="text-[#f472b6]" />, waiting: <Clock className="text-subtle" />, ask: <CircleHelp className="text-warn" />, done: <Check className="text-ok" />, skipped: <SkipForward className="text-subtle" />, error: <CircleAlert className="text-bad" /> }[j.state];
  const status = j.state === "running" ? (j.dir ? "Leyendo la carpeta" : `${fmtBytes(j.speed)}/s`) : j.state === "error" ? j.error : { waiting: !online ? "Sigue al conectarte" : j.tries ? "Reintentando" : "En espera", ask: "Ya existe: falta tu respuesta", done: j.to ? "Copiado" : j.up ? "Subido" : "Bajado", skipped: "Salteado" }[j.state];
  return (
    <li className="grid h-9 animate-enter grid-cols-[18px_minmax(0,1.3fr)_minmax(0,.8fr)_150px_minmax(0,1fr)_56px] items-center gap-3 rounded-md px-2 text-[12.5px] hover:bg-raised [&>svg]:size-4">
      {icon}
      <span className="truncate" title={j.to ? j.target : j.up ? j.remote : j.local}>{j.name}</span>
      <span className="truncate text-muted">{j.to ? `de ${siteName(j.site)} a ${siteName(j.to)}` : `${j.up ? "a" : "de"} ${siteName(j.site) || "dispositivo"}`}</span>
      {j.state === "running" && !j.dir ? <Progress value={pct} /> : <span className="text-muted tabular-nums">{j.dir ? "Carpeta" : fmtBytes(j.size)}</span>}
      <span className={cn("truncate text-muted tabular-nums", j.state === "error" && "text-bad")} title={j.error ?? undefined}>{status}</span>
      <span className="flex justify-end">
        {j.state === "error" && <Button size="icon" variant="ghost" className="size-7" title="Reintentar" aria-label={`Reintentar ${j.name}`} onClick={() => act("retry", [j.id])}><RotateCcw /></Button>}
        {["running", "waiting", "ask", "error"].includes(j.state) && <Button size="icon" variant="ghost" className="size-7" title={j.state === "error" ? "Quitar" : "Cancelar"} aria-label={`Quitar ${j.name}`} onClick={() => act("cancel", [j.id])}><X /></Button>}
      </span>
    </li>
  );
}

export function Transfers({ site }: { site: string | null }) {
  const q = queue.use();
  const log = logs.use();
  const [tab, setTab] = useState<"queue" | "log" | null>(null);
  const active = q.waiting + q.running + q.ask;
  const was = useRef(0);
  const busy = useRef(false);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const lines = log.filter(l => !site || l.site === site).slice(-500);
  useEffect(() => { if (stick.current && box.current && tab === "log") box.current.scrollTop = box.current.scrollHeight; }, [log, tab]);
  const total = active + q.done + q.errors;
  // Al empezar una tanda se abre sola; si la cerrás mientras corre, queda cerrada.
  useEffect(() => { if (total > was.current && (!was.current || !busy.current)) setTab(t => t ?? "queue"); was.current = total; busy.current = active > 0; }, [total, active]);
  const Tab = ({ id, children }: { id: "queue" | "log"; children: React.ReactNode }) => <button type="button" aria-expanded={tab === id} onClick={() => setTab(tab === id ? null : id)} className={cn("h-7 rounded-md px-2.5 text-[12.5px] font-medium text-muted hover:text-fg", tab === id && "bg-raised text-fg")}>{children}</button>;
  return (
    <section className="shrink-0 overflow-hidden rounded-xl border bg-surface" aria-label="Transferencias y registro">
      <header className="flex h-10 items-center gap-1 px-2">
        <Tab id="queue">Transferencias{total > 0 && <span className="ml-1.5 text-subtle tabular-nums">{total}</span>}</Tab><Tab id="log">Registro</Tab>
        <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5 text-[12.5px] text-muted tabular-nums">
          {active > 0 && <span className="truncate pr-1.5">{q.paused ? "En pausa" : q.running ? `${fmtBytes(q.speed)}/s` : ""}{q.left > 0 && `, faltan ${fmtBytes(q.left)}`}{!q.paused && q.speed > 1000 && eta(q.left / q.speed) && ` (${eta(q.left / q.speed)})`}</span>}
          {q.errors > 0 && <Button size="sm" variant="ghost" icon={<RotateCcw />} onClick={() => act("retry")}>Reintentar {plural(q.errors, "falla", "fallas")}</Button>}
          {(active > 0 || q.paused) && <Button size="sm" variant="ghost" icon={q.paused ? <Play /> : <Pause />} onClick={() => act(q.paused ? "resume" : "pause")}>{q.paused ? "Seguir" : "Pausar"}</Button>}
          {active > 0 && <Button size="sm" variant="ghost" icon={<X />} onClick={() => act("cancel")}>Cancelar todo</Button>}
          {!active && total > 0 && <Button size="sm" variant="ghost" icon={<ListX />} onClick={() => act("clear")}>Limpiar lista</Button>}
          <Button size="icon" variant="ghost" className="size-7" aria-label={tab ? "Achicar" : "Mostrar"} onClick={() => setTab(tab ? null : "queue")}>{tab ? <ChevronDown /> : <ChevronUp />}</Button>
        </div>
      </header>
      {tab === "queue" && <div className="h-[min(11rem,24vh)] animate-unfold overflow-y-auto border-t p-1.5">{q.jobs.length ? <ul>{q.jobs.map(j => <Row key={j.id} j={j} />)}{total > q.jobs.length && <li className="px-2 py-2 text-[12.5px] text-subtle">y {plural(total - q.jobs.length, "más", "más")}</li>}</ul> : <p className="py-12 text-center text-[13px] text-muted">Arrastrá archivos de un panel al otro, o hacé doble clic en uno.</p>}</div>}
      {tab === "log" && <div ref={box} onScroll={e => { const t = e.currentTarget; stick.current = t.scrollHeight - t.scrollTop - t.clientHeight < 30; }} className="h-[min(11rem,24vh)] animate-unfold overflow-y-auto border-t p-2.5 font-mono text-[12px] leading-relaxed select-text">{lines.map(l => (
        <div key={l.id} className={cn("break-all whitespace-pre-wrap", { ">": "text-accent", "<": "text-muted", "!": "text-bad", i: "text-fg" }[l.kind])}><span className="text-subtle">{l.at.toLocaleTimeString("es-AR", { hour12: false })} </span>{l.kind === ">" ? "→ " : l.kind === "<" ? "← " : ""}{l.text}</div>
      ))}{!lines.length && <p className="py-11 text-center font-sans text-[13px] text-muted">Acá vas a ver lo que se dicen tu PC y el dispositivo.</p>}</div>}
    </section>
  );
}
