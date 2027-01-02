import { Columns2, Copy, Download, House, LoaderCircle, PanelLeftClose, PanelLeftOpen, Pencil, PlugZap, Plus, Settings2, Star, StarOff, Trash2, Unplug, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { call, Failure, hostOf, on, type Entry, type Site, type Update } from "./api";
import { DeviceIcon } from "./devices";
import { ConflictDialog, ConnectHelp, ImportDialog, newSite, removeSite, ResumeDialog, SettingsDialog, SiteDialog, UpdateDialog } from "./dialogs";
import { Home } from "./Home";
import { confirm, Feedback, toast, toastError } from "./kit/feedback";
import { cn } from "./kit/lib";
import { Button, Loading } from "./kit/ui";
import { ResizeEdges, send, useWindowChrome, WindowControls } from "./kit/window";
import { Logo } from "./Logo";
import { useMenu, type MenuItem } from "./Menu";
import { erases, boot, cols, online, open, probe, queue, saveFolders, settings, showPlace, sites, start, update } from "./state";
import { Transfers } from "./Transfers";
import { disconnect, Workspace } from "./Workspace";

export function App() {
  const maximized = useWindowChrome();
  const ready = boot.use();
  const conf = settings.use();
  const list = sites.use();
  const opened = open.use();
  const lit = online.use();
  const busyQueue = queue.use();
  /** Se ven los archivos; si no, el inicio. */
  const [files, setFiles] = useState(false);
  const shown = cols.use();
  const [connecting, setConnecting] = useState<string | null>(null);
  const [help, setHelp] = useState<{ site: Site; failure: Failure; password?: string } | null>(null);
  const [editing, setEditing] = useState<Site | null>(null);
  const [importing, setImporting] = useState(false);
  const [adjusting, setAdjusting] = useState(false);
  const [narrow, setNarrow] = useState(() => localStorage.getItem("lapiftp.narrow") === "1");
  const attempt = useRef(0);
  const wiping = erases.use().some(e => e.told);
  const [pending, setPending] = useState<Record<string, number> | null>(null);
  const [offer, setOffer] = useState(false);
  const fresh = update.use();
  /** Dispositivos que faltan conectar para seguir la cola: van de a uno, porque pueden pedir contraseña. */
  const todo = useRef<string[]>([]);
  /** Carpeta que hay que abrir al terminar de conectar, y qué dejar elegido ahí. */
  const jump = useRef<{ id: string; path: string; select?: string } | null>(null);

  useEffect(() => {
    start().then(() => { const p = boot.get()!.pending; if (Object.keys(p).length) setPending(p); }, toastError);
    call<Update>("update_check").then(u => { if (u.available) update.set(u); }, () => {});
  }, []);
  useEffect(() => { if (fresh) setOffer(true); }, [fresh]);
  useEffect(() => { localStorage.setItem("lapiftp.narrow", narrow ? "1" : "0"); }, [narrow]);
  // Sin ningún dispositivo en pantalla ni conectado no queda nada para hacer ahí.
  useEffect(() => { if (!opened.length) { cols.set([]); setFiles(false); } }, [opened]);
  useEffect(() => {
    if (!conf) return;
    const media = matchMedia("(prefers-color-scheme: light)");
    const apply = () => { document.documentElement.dataset.theme = conf.theme === "auto" ? (media.matches ? "light" : "dark") : conf.theme; };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [conf?.theme]);
  const count = list.length;
  useEffect(() => {
    if (!conf?.check_online || !count) { online.set({}); return; }
    if (files) return;
    const go = () => { if (!document.hidden) probe().catch(() => {}); };
    go();
    const timer = setInterval(go, 60000);
    return () => clearInterval(timer);
  }, [conf?.check_online, count, files]);
  useEffect(() => {
    const show = () => setImporting(true);
    window.addEventListener("lapi-import", show);
    const block = (e: Event) => { if (!(e.target as Element).closest("input, textarea, .select-text")) e.preventDefault(); };
    const keys = (e: KeyboardEvent) => { if (e.key === "F5" || (e.ctrlKey && ["r", "p", "g"].includes(e.key.toLowerCase()))) e.preventDefault(); };
    document.addEventListener("contextmenu", block);
    window.addEventListener("keydown", keys);
    const offs = [
      on("closing", async () => { if (erases.get().length && !(await confirm({ title: "Todavía se está borrando", body: "Si cerrás ahora, lo que falta borrar queda en el dispositivo.", ok: "Cerrar igual", danger: true }))) return; if (!queue.get().waiting && !queue.get().running && !queue.get().ask) return send("quit"); if (await confirm({ title: "Hay transferencias sin terminar", body: "Se guardan, y la próxima vez que abras LapiFTP podés seguirlas desde donde quedaron." + (open.get().some(o => o.site.temporary) ? " Las de conexiones rápidas que no guardaste se cancelan." : ""), ok: "Guardar y cerrar" })) send("quit"); }),
      on<{ name: string; state: string; error?: string; local?: string }>("edited", e => {
        if (e.state === "ok") toast(`${e.name}: cambios subidos.`);
        else if (e.state === "kept") toast(`${e.name}: guardaste cambios, pero la subida automática está apagada en Ajustes.`);
        else toast(`No se pudieron subir los cambios de ${e.name}: ${e.error} Tu copia está en ${e.local}`, "err");
      }),
    ];
    return () => { window.removeEventListener("lapi-import", show); document.removeEventListener("contextmenu", block); window.removeEventListener("keydown", keys); offs.forEach(f => f()); };
  }, []);

  const connect = useCallback(async (site: Site, password?: string) => {
    if (jump.current?.id !== site.id) jump.current = null;
    const place = () => {
      const go = jump.current;
      jump.current = null;
      showPlace(site.id, go ? { path: go.path, select: go.select } : undefined, site.local_dir || localStorage.getItem(`lapiftp.local.${site.id}`) || undefined);
      setFiles(true);
    };
    if (open.get().some(o => o.site.id === site.id)) return place();
    const mine = ++attempt.current;
    setConnecting(site.id);
    setHelp(null);
    try {
      const r = await call<{ path: string; home: string; entries: Entry[]; host: string }>("connect", { id: site.id, quick: site.temporary ? site : null, password: password ?? null });
      if (mine !== attempt.current) { call("disconnect", { id: site.id }).catch(() => {}); return; }
      const { host, ...rest } = r;
      if (host !== site.host) toast(`${site.name} cambió de IP: ahora es ${host}.`);
      open.set(v => [...v.filter(o => o.site.id !== site.id), { site: { ...site, host }, ...rest }]);
      sites.set(v => v.map(s => (s.id === site.id ? { ...s, host, last_used: Math.floor(Date.now() / 1000) } : s)));
      place();
    } catch (e) {
      if (mine !== attempt.current) return;
      const f = e as Failure;
      if (f.kind === "trust" || (f.kind === "login" && site.auth !== "anonymous")) setHelp({ site, failure: f, password });
      else toast(`${site.name}: ${f.message}`, "err");
    } finally { if (mine === attempt.current) setConnecting(null); }
  }, []);
  const resume = useCallback(() => {
    const id = todo.current[0];
    const s = sites.get().find(x => x.id === id);
    if (!id) return;
    todo.current = todo.current.slice(1);
    if (s && !open.get().some(o => o.site.id === id)) connect(s); else resume();
  }, [connect]);
  // Sigue con el próximo cuando el anterior terminó de conectarse o se descartó su pregunta.
  useEffect(() => { if (!connecting && !help && todo.current.length) resume(); }, [connecting, help, resume]);
  const store = (s: Site) => call<{ sites: Site[] }>("site_save", { site: { ...s, password: null } }).then(r => sites.set(r.sites), toastError);
  const pick = (s: Site) => { if (connecting && !opened.some(o => o.site.id === s.id)) return toast("Esperá a que termine de conectarse el otro."); connect(s); };

  const duplicate = (s: Site) => setEditing({ ...s, id: "", name: `${s.name} (copia)`, has_password: false });
  const remove = (s: Site) => removeSite(s).then(ok => { if (ok) open.set(v => v.filter(o => o.site.id !== s.id)); });
  const menu = useMenu();
  const siteMenu = (s: Site): MenuItem[] => {
    const connected = opened.some(o => o.site.id === s.id);
    const connection: MenuItem[] = [
      { label: connected ? "Ver archivos" : "Conectar", icon: <PlugZap />, run: () => pick(s) },
      ...(connected ? [{ label: "Desconectar", icon: <Unplug />, run: () => { disconnect(s.id); } }] : []),
    ];
    // Las conexiones rápidas todavía no están guardadas: no hay nada que editar ni borrar.
    if (s.temporary) return [...connection, "-", { label: "Guardar este dispositivo", icon: <Plus />, run: () => saveQuick(s) }];
    return [...connection, "-",
      { label: "Editar", icon: <Pencil />, run: () => setEditing(s) },
      { label: "Duplicar", icon: <Copy />, run: () => duplicate(s) },
      { label: s.favorite ? "Quitar de favoritos" : "Agregar a favoritos", icon: s.favorite ? <StarOff /> : <Star />, run: () => { store({ ...s, favorite: !s.favorite }); } },
      "-", { label: "Borrar", icon: <Trash2 />, danger: true, run: () => { remove(s); } }];
  };
  const saveQuick = (s: Site) => setEditing({ ...s, id: "", temporary: false, name: "" });

  /** Muestra un archivo donde está: en esta PC o en un dispositivo, conectándolo si hace falta. */
  const show = (src: string | null, path: string, select: string) => {
    if (!src) { showPlace(null, { path, select }); setFiles(true); return; }
    const s = opened.find(o => o.site.id === src)?.site ?? list.find(x => x.id === src);
    if (!s) return toast("Ese dispositivo ya no está guardado.", "err");
    jump.current = { id: src, path, select };
    pick(s);
  };

  if (!ready) return <div className="grid h-full place-items-center"><Loading>Abriendo…</Loading></div>;
  const fast = opened.find(o => o.site.temporary && shown.some(c => c.src === o.site.id))?.site;
  const side = [...opened.map(o => list.find(s => s.id === o.site.id) ?? o.site), ...list.filter(s => !opened.some(o => o.site.id === s.id)).sort((a, b) => +b.favorite - +a.favorite || b.last_used - a.last_used)];
  const running = busyQueue.waiting + busyQueue.running;
  const item = "flex w-full min-w-0 items-center gap-2.5 rounded-lg p-1.5 text-left text-[13px] transition-colors hover:bg-hover";
  return (
    <div className="flex h-full flex-col bg-bg">
      <ResizeEdges maximized={maximized} />
      <div data-drag className="flex h-10 shrink-0 items-center gap-2 pr-1.5 pl-3"><Logo className="size-5" /><span className="font-display text-[13.5px] font-semibold">LapiFTP</span><span className="flex-1" /><WindowControls maximized={maximized} /></div>
      <div className="flex min-h-0 flex-1 gap-2.5 px-2.5 pb-2.5">
        <nav aria-label="Dispositivos" className={cn("flex shrink-0 flex-col gap-1 overflow-hidden rounded-xl border bg-rail p-2 transition-[width] duration-250 ease-kit", narrow ? "w-15" : "w-56")}>
          <button type="button" title="Inicio" aria-current={!files ? "page" : undefined} onClick={() => setFiles(false)} className={cn(item, "h-9 px-2.5", !files && "bg-raised", narrow && "justify-center px-0")}><House className="size-4 shrink-0 text-muted" />{!narrow && "Inicio"}</button>
          {shown.length > 0 && <button type="button" title="Volver a los archivos" aria-current={files ? "page" : undefined} onClick={() => setFiles(true)} className={cn(item, "h-9 animate-enter px-2.5", files && "bg-raised", narrow && "justify-center px-0")}><Columns2 className="size-4 shrink-0 text-muted" />{!narrow && "Archivos"}</button>}
          <div className="my-1 min-h-0 flex-1 overflow-x-hidden overflow-y-auto border-t pt-2">
            {side.map(s => {
              const connected = opened.some(o => o.site.id === s.id);
              const visible = shown.some(c => c.src === s.id);
              return (
                <div key={s.id} className="group relative" onContextMenu={e => menu.show(e, siteMenu(s))}>
                  <button type="button" title={visible ? s.name : `Ver los archivos de ${s.name}`}  disabled={connecting !== null && !connected} onClick={() => pick(s)} className={cn(item, connected && !narrow && "pr-8", narrow && "justify-center")}>
                    <DeviceIcon site={s} size="sm" online={!connected && lit[s.id]} className={cn(!connected && "opacity-80")} />
                    {!narrow && <span className="min-w-0 flex-1"><span className={cn("block truncate", connected && "font-medium")}>{s.name}</span><span className="block truncate text-[11.5px] text-subtle">{connecting === s.id ? "Conectando…" : connected ? (files && visible ? "En pantalla" : "Conectado") : hostOf(s)}</span></span>}
                    {!narrow && connecting === s.id && <LoaderCircle className="size-3.5 animate-spin text-muted" />}
                  </button>
                  {connected && !narrow && <button type="button" title="Desconectar" aria-label={`Desconectar ${s.name}`} onClick={() => disconnect(s.id)} className="absolute top-3 right-2 grid size-5.5 place-items-center rounded-md text-subtle opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 hover:bg-line-strong hover:text-fg"><X className="size-3.5" /></button>}
                </div>
              );
            })}
          </div>
          <button type="button" title="Agregar dispositivo" onClick={() => setEditing(newSite())} className={cn(item, "h-9 px-2.5 text-muted", narrow && "justify-center px-0")}><Plus className="size-4 shrink-0" />{!narrow && "Agregar"}</button>
          {fresh && <button type="button" title={`Actualizar a ${fresh.version}`} onClick={() => setOffer(true)} className={cn(item, "h-9 bg-primary/18 px-2.5 font-medium text-accent hover:bg-primary/25", narrow && "justify-center px-0")}><Download className="size-4 shrink-0" />{!narrow && `Actualizar a ${fresh.version}`}</button>}
          <div className={cn("flex gap-1", narrow && "flex-col")}>
            <button type="button" title="Ajustes" onClick={() => setAdjusting(true)} className={cn(item, "h-9 flex-1 px-2.5 text-muted", narrow && "justify-center px-0")}><Settings2 className="size-4 shrink-0" />{!narrow && "Ajustes"}</button>
            <Button size="icon" variant="ghost" className={cn("h-9", narrow && "w-full")} title={narrow ? "Agrandar la lista" : "Achicar la lista"} aria-label={narrow ? "Agrandar la lista" : "Achicar la lista"} onClick={() => setNarrow(!narrow)}>{narrow ? <PanelLeftOpen /> : <PanelLeftClose />}</Button>
          </div>
        </nav>
        <main className="flex min-w-0 flex-1 flex-col gap-2.5">
          <div className={cn("min-h-0 flex-1 overflow-y-auto", files ? "hidden" : "animate-enter")}>
            <Home connecting={connecting} onConnect={connect} onEdit={s => setEditing(s ?? newSite())} onImport={() => setImporting(true)} onFolder={(s, path) => { jump.current = { id: s.id, path }; connect(s); }} onDropFolder={(s, path) => { saveFolders(s.id, s.folders.filter(f => f !== path)).catch(toastError); }}
              onFavorite={s => store({ ...s, favorite: !s.favorite })} onDuplicate={duplicate} onRemove={remove} onMenu={(e, s) => menu.show(e, siteMenu(s))} />
          </div>
          <Workspace active={files} onShow={pick} onEdit={setEditing} />
          {(files || running > 0 || busyQueue.ask > 0 || wiping) && <Transfers onShow={show} />}
        </main>
      </div>
      {fast && files && (
        <div className="fixed right-6 bottom-24 z-30 flex animate-enter items-center gap-3 rounded-xl border border-line-strong bg-raised px-3.5 py-2.5 text-[13px] shadow-xl">¿Guardás {fast.name}?<Button size="sm" variant="primary" onClick={() => saveQuick(fast)}>Guardar</Button></div>
      )}
      <SiteDialog initial={editing} onClose={() => setEditing(null)} onSaved={(id, go) => { const s = sites.get().find(x => x.id === id); if (s) open.set(v => v.map(o => (o.site.id === id ? { ...o, site: { ...o.site, name: s.name, kind: s.kind, color: s.color, image: s.image } } : o))); if (go && s) connect(s); else toast("Guardado."); }} />
      <ConnectHelp site={help?.site ?? null} failure={help?.failure ?? null} onClose={() => setHelp(null)} onRetry={p => help && connect(help.site, p ?? help.password)} />
      <ImportDialog open={importing} onClose={() => setImporting(false)} />
      <SettingsDialog open={adjusting} onClose={() => setAdjusting(false)} />
      <ResumeDialog pending={pending} onClose={() => setPending(null)} onResume={ids => { todo.current = ids; resume(); }} />
      <UpdateDialog info={offer && !pending ? fresh : null} onClose={() => setOffer(false)} />
      <ConflictDialog />
      {menu.view}
      <Feedback className="bottom-14" />
    </div>
  );
}
