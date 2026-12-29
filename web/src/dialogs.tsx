import { FileDown, FileKey, FolderOpen, ImagePlus, KeyRound, LoaderCircle, ShieldAlert, ShieldCheck, TriangleAlert } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { blankSite, call, Failure, PROTOCOLS, type Found, type Job, type Policy, type Protocol, type Settings, type Site, type Trust, type Update } from "./api";
import { colorOf, DeviceIcon, guessKind, KINDS } from "./devices";
import { confirm, toast, toastError } from "./kit/feedback";
import { cn, fmtBytes, plural } from "./kit/lib";
import { send } from "./kit/window";
import { Button, Empty, Field, Input, Loading, Modal, SettingRow, Switch, Tabs, Tag } from "./kit/ui";
import { boot, queue, saveSettings, settings, siteName, sites, update } from "./state";

export const fmtDate = (t: number | null) => (t ? new Date(t * 1000).toLocaleString("es-AR", { day: "2-digit", month: "2-digit", year: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false }).replace(",", "") : "");
export const Select = ({ className, ...props }: React.ComponentProps<"select">) => (
  <select className={cn("h-9 w-full min-w-0 rounded-lg border border-line-strong bg-rail px-2.5 text-[13.5px] text-fg outline-none focus:border-primary/60 focus:ring-3 focus:ring-primary/20 [&_option]:bg-raised", className)} {...props} />
);

const COLORS = ["#3b82f6", "#22d3ee", "#14b8a6", "#22c55e", "#eab308", "#f97316", "#ef4444", "#ec4899", "#8b5cf6", "#94a3b8"];

/** Achica la imagen elegida para que el archivo de configuración siga siendo liviano. */
async function shrink(url: string) {
  const img = new Image();
  img.src = url;
  await img.decode().catch(() => { throw new Error("No se pudo abrir esa imagen."); });
  const size = 128;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = size;
  const k = Math.min(size / img.width, size / img.height);
  canvas.getContext("2d")!.drawImage(img, (size - img.width * k) / 2, (size - img.height * k) / 2, img.width * k, img.height * k);
  return canvas.toDataURL("image/png");
}

const Section = ({ title, children }: { title: string; children: ReactNode }) => <section className="mt-5 first:mt-0"><h4 className="mb-2.5 text-[13px] font-semibold">{title}</h4>{children}</section>;

export function SiteDialog({ initial, onClose, onSaved }: { initial: Site | null; onClose: () => void; onSaved: (id: string, connect: boolean) => void }) {
  return initial && <SiteForm key={initial.id || "nuevo"} initial={initial} onClose={onClose} onSaved={onSaved} />;
}

function SiteForm({ initial, onClose, onSaved }: { initial: Site; onClose: () => void; onSaved: (id: string, connect: boolean) => void }) {
  const [s, setS] = useState(initial);
  const [password, setPassword] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [more, setMore] = useState(false);
  const host = s.host.trim();
  const isIp = /^(10|192\.168|172\.(1[6-9]|2\d|3[01])|169\.254)(\.\d{1,3}){2,3}$/.test(host) && host.split(".").length === 4;
  /** Nombre del equipo que tiene esa IP. undefined: todavía se está buscando. */
  const [name, setName] = useState<{ host: string; name: string | null | undefined }>({ host: initial.host, name: initial.hostname || undefined });
  const search = useRef<{ host: string; result: Promise<string | null> } | null>(null);
  const find = (ip: string) => {
    if (search.current?.host !== ip) search.current = {
      host: ip,
      // Si no contesta porque está apagado, sigue valiendo el nombre que ya tenía.
      result: call<string | null>("name_of", { host: ip }).catch(() => null).then(n => n ?? (ip === initial.host && initial.hostname ? initial.hostname : null)),
    };
    return search.current.result;
  };
  useEffect(() => {
    if (!isIp) return;
    let alive = true;
    const timer = setTimeout(() => { find(host).then(n => { if (alive) setName({ host, name: n }); }); }, 450);
    return () => { alive = false; clearTimeout(timer); };
  }, [host, isIp]);
  const found = name.host === host ? name.name : undefined;
  // Si ya tocaste el puerto o el protocolo, elegir otro dibujo no los pisa.
  const [touched, setTouched] = useState(!!initial.id || !!initial.host);
  const set = (change: Partial<Site>) => { setS(v => ({ ...v, ...change })); setError(""); };
  const groups = useMemo(() => [...new Set(sites.get().map(x => x.group).filter(Boolean))], []);
  const kind = KINDS[s.kind] ?? KINDS.other;

  const pickKind = (k: string) => set({ kind: k, image: null, ...(touched ? {} : { user: "", ...KINDS[k].preset, ...(KINDS[k].preset.auth ? {} : { auth: "password" as const }) }) });
  // El dibujo sale del nombre mientras no elijas uno. En los ya guardados, solo si cambiás el nombre y tenían uno genérico.
  const [auto, setAuto] = useState(!initial.image && (initial.id || initial.name ? ["pc", "server", "other"].includes(initial.kind) : true));
  const fresh = !initial.id && !initial.name;
  const guess = auto && (fresh || s.name !== initial.name) ? guessKind(s.name) ?? (fresh ? guessKind(isIp ? found ?? "" : host) : null) ?? initial.kind : null;
  useEffect(() => { if (guess && guess !== s.kind) pickKind(guess); }, [guess]);
  const pickProtocol = (protocol: Protocol) => {
    const standard = Object.values(PROTOCOLS).some(x => x.port === s.port);
    setTouched(true);
    set({ protocol, ...(standard ? { port: PROTOCOLS[protocol].port } : {}), ...(protocol === "sftp" && s.auth === "anonymous" ? { auth: "password" as const } : {}), ...(protocol !== "sftp" && s.auth === "key" ? { auth: "password" as const } : {}) });
  };
  const save = async (connect: boolean) => {
    if (!s.host.trim()) return setError("Escribí la dirección del equipo. Por ejemplo, 192.168.0.10.");
    if (!(s.port > 0 && s.port < 65536)) return setError("El puerto va de 1 a 65535.");
    if (s.auth === "key" && !s.key_path) return setError("Elegí el archivo de la clave privada.");
    setBusy(true);
    try {
      const hostname = !isIp ? (host === initial.host ? s.hostname : "") : s.keep_ip ? "" : (await find(host)) ?? "";
      const r = await call<{ id: string; sites: Site[] }>("site_save", { site: { ...s, hostname, name: s.name.trim() || kind.name, password } });
      sites.set(r.sites);
      onClose();
      onSaved(r.id, connect);
    } catch (e) { setError((e as Error).message); setBusy(false); }
  };
  const image = async () => {
    try { const url = await call<string | null>("pick_image"); if (url) { setAuto(false); set({ image: await shrink(url) }); } } catch (e) { toastError(e); }
  };
  const folder = async () => { const f = await call<string | null>("pick_folder").catch(() => null); if (f) set({ local_dir: f }); };

  return (
    <Modal open wide onClose={onClose} title={initial.id ? `Editar ${initial.name}` : "Agregar un dispositivo"}
      footer={<>{error && <p role="alert" className="mr-auto self-center text-[13px] text-bad">{error}</p>}<Button onClick={() => save(false)} disabled={busy}>Guardar</Button><Button variant="primary" busy={busy} onClick={() => save(true)}>Guardar y conectar</Button></>}>
      <div className="grid grid-cols-[1fr_272px] gap-6">
        <form className="grid content-start gap-3.5" onSubmit={e => { e.preventDefault(); save(true); }}>
          <div className="flex items-end gap-3">
            <DeviceIcon site={s} size="lg" />
            <div className="min-w-0 flex-1"><Field label="Nombre"><Input id="site-name" autoFocus={!initial.id} value={s.name} maxLength={60} placeholder={kind.name} onChange={e => set({ name: e.target.value })} /></Field></div>
          </div>
          <Field label="Protocolo"><Select id="site-protocol" value={s.protocol} onChange={e => pickProtocol(e.target.value as Protocol)}>{Object.entries(PROTOCOLS).map(([k, v]) => <option key={k} value={k}>{v.name}</option>)}</Select></Field>
          <p className="-mt-1.5 text-[12.5px] text-subtle">{PROTOCOLS[s.protocol].help}</p>
          <div className="grid grid-cols-[1fr_92px] gap-3">
            <Field label="Dirección"><Input id="site-host" value={s.host} placeholder="192.168.0.10" spellCheck={false} onChange={e => set({ host: e.target.value })} /></Field>
            <Field label="Puerto"><Input id="site-port" inputMode="numeric" value={s.port || ""} onChange={e => { setTouched(true); set({ port: +e.target.value.replace(/\D/g, "").slice(0, 5) }); }} /></Field>
          </div>
          {isIp && (
            <div className="-mt-1 min-h-5 text-[12.5px] text-subtle" aria-live="polite">
              {found === undefined ? <span className="flex items-center gap-1.5"><LoaderCircle className="size-3.5 animate-spin" />Buscando el nombre del equipo…</span>
                : found ? (
                  <label className="flex cursor-pointer items-start gap-2 text-fg"><input id="site-by-name" type="checkbox" checked={!s.keep_ip} onChange={e => set({ keep_ip: !e.target.checked })} className="mt-0.5 size-4 shrink-0 accent-primary" />
                    <span>Guardar por nombre: <strong className="font-semibold">{found}</strong><span className="block text-subtle">Si el router le cambia la IP, LapiFTP lo encuentra igual.</span></span></label>
                ) : "Este equipo no informa un nombre en la red, así que se guarda con la IP. Para que no cambie, podés reservarla en el router."}
            </div>
          )}
          {kind.hint && <p className="-mt-1.5 text-[12.5px] text-subtle">{kind.hint}</p>}
          <Field label="Cómo entrás">
            <Select id="site-auth" value={s.auth} onChange={e => { setTouched(true); set({ auth: e.target.value as Site["auth"] }); }}>
              <option value="password">Usuario y contraseña</option>
              <option value="ask">Pedirme la contraseña cada vez</option>
              {s.protocol === "sftp" ? <option value="key">Clave privada</option> : <option value="anonymous">Sin usuario (anónimo)</option>}
            </Select>
          </Field>
          {s.auth !== "anonymous" && (
            <div className="grid grid-cols-2 gap-3">
              <Field label="Usuario"><Input id="site-user" value={s.user} autoComplete="off" spellCheck={false} onChange={e => { setTouched(true); set({ user: e.target.value }); }} /></Field>
              {s.auth !== "ask" && <Field label={s.auth === "key" ? "Contraseña de la clave (si tiene)" : "Contraseña"}><Input id="site-password" type="password" autoComplete="new-password" value={password ?? ""} placeholder={s.has_password && password === null ? "Guardada" : ""} onChange={e => setPassword(e.target.value)} /></Field>}
            </div>
          )}
          {s.auth === "key" && <Field label="Clave privada (OpenSSH o PuTTY)"><div className="flex gap-2"><Input id="site-key" value={s.key_path} spellCheck={false} onChange={e => set({ key_path: e.target.value })} /><Button icon={<FileKey />} onClick={() => call<string | null>("pick_key").then(f => { if (f) set({ key_path: f }); }, toastError)}>Elegir</Button></div></Field>}
          {s.auth === "password" || s.auth === "key" ? <p className="flex items-center gap-1.5 text-[12.5px] text-subtle"><ShieldCheck className="size-3.5 shrink-0 text-ok" />La contraseña se guarda cifrada con tu cuenta de Windows.</p> : null}

          <button type="button" className="mt-1 justify-self-start text-[13px] font-medium text-accent hover:underline" aria-expanded={more} onClick={() => setMore(!more)}>{more ? "Ocultar opciones avanzadas" : "Opciones avanzadas"}</button>
          {more && (
            <div className="grid gap-3.5">
              <Field label="Carpeta de tu PC al conectar"><div className="flex gap-2"><Input id="site-local" value={s.local_dir} placeholder="La última que usaste" spellCheck={false} onChange={e => set({ local_dir: e.target.value })} /><Button icon={<FolderOpen />} onClick={folder}>Elegir</Button></div></Field>
              <Field label="Carpeta del dispositivo al conectar"><Input id="site-remote" value={s.remote_dir} placeholder="/ o la que indique el servidor" spellCheck={false} onChange={e => set({ remote_dir: e.target.value })} /></Field>
              <div>
                <SettingRow title="Una sola conexión" detail="Para equipos que no aceptan dos a la vez. Mientras transfiere, no se puede navegar."><Switch label="Una sola conexión" checked={s.single_connection} onChange={v => set({ single_connection: v })} /></SettingRow>
                <SettingRow title="Transferencias a la vez" detail="Con consolas conviene 1."><Select id="site-max" className="w-18" disabled={s.single_connection} value={s.max_transfers} onChange={e => set({ max_transfers: +e.target.value })}>{[1, 2, 3, 4, 5, 6, 8, 10].map(n => <option key={n}>{n}</option>)}</Select></SettingRow>
                {s.protocol === "sftp"
                  ? <SettingRow title="Compatibilidad con equipos viejos" detail="Permite cifrados antiguos y menos seguros."><Switch label="Compatibilidad con equipos viejos" checked={s.legacy} onChange={v => set({ legacy: v })} /></SettingRow>
                  : <>
                    <SettingRow title="Modo activo" detail="El dispositivo se conecta a tu PC. Usalo solo si el modo normal no lista carpetas."><Switch label="Modo activo" checked={s.active_mode} onChange={v => set({ active_mode: v })} /></SettingRow>
                    <SettingRow title="Letras con acento" detail="Cambialo si los nombres se ven con símbolos raros."><Select id="site-encoding" className="w-36" value={s.encoding} onChange={e => set({ encoding: e.target.value as Site["encoding"] })}><option value="auto">Automático</option><option value="utf8">UTF-8</option><option value="latin1">Latin-1</option></Select></SettingRow>
                  </>}
              </div>
              <Field label="Notas"><textarea id="site-notes" rows={2} value={s.notes} maxLength={500} onChange={e => set({ notes: e.target.value })} className="w-full resize-none rounded-lg border border-line-strong bg-rail px-3 py-2 text-[13.5px] text-fg outline-none select-text focus:border-primary/60 focus:ring-3 focus:ring-primary/20" /></Field>
            </div>
          )}
          <button type="submit" hidden />
        </form>

        <aside>
          <h4 className="mb-2 text-[12.5px] text-muted">Qué dispositivo es</h4>
          <div className="max-h-88 overflow-y-auto rounded-xl border bg-rail p-2">
            {[...new Set(Object.values(KINDS).map(k => k.group))].map(g => (
              <div key={g} className="mb-2 last:mb-0">
                <div className="px-1 py-1 text-[11.5px] text-subtle">{g}</div>
                <div className="grid grid-cols-4 gap-1">
                  {Object.entries(KINDS).filter(([, k]) => k.group === g).map(([id, k]) => (
                    <button key={id} type="button" title={k.name} aria-label={k.name} aria-pressed={s.kind === id && !s.image} onClick={() => { setAuto(false); pickKind(id); }}
                      className={cn("grid place-items-center rounded-lg p-1.5 transition-colors hover:bg-hover", s.kind === id && !s.image && "bg-raised ring-2 ring-primary")}>
                      <DeviceIcon site={{ kind: id, color: "", image: null }} />
                    </button>
                  ))}
                </div>
              </div>
            ))}
          </div>
          <Button size="sm" className="mt-2 w-full" icon={<ImagePlus />} onClick={image}>Usar una imagen mía</Button>
          <h4 className="mt-4 mb-2 text-[12.5px] text-muted">Color</h4>
          <div className="flex justify-between pr-1">
            {[kind.color, ...COLORS.filter(x => x !== kind.color)].slice(0, 10).map((x, i) => (
              <button key={x} type="button" aria-label={i ? `Color ${x}` : "Color del dispositivo"} aria-pressed={colorOf(s) === x} onClick={() => set({ color: i ? x : "" })} style={{ background: x }} className={cn("size-5 rounded-full", colorOf(s) === x && "ring-2 ring-fg ring-offset-2 ring-offset-surface")} />
            ))}
          </div>
          <div className="mt-4"><Field label="Grupo"><Input id="site-group" list="groups" value={s.group} maxLength={40} placeholder="Ej.: Consolas" onChange={e => set({ group: e.target.value })} /></Field><datalist id="groups">{groups.map(g => <option key={g} value={g} />)}</datalist></div>
        </aside>
      </div>
    </Modal>
  );
}

/** Pide la contraseña o la confirmación de identidad y vuelve a intentar la conexión. */
export function ConnectHelp({ site, failure, onRetry, onClose }: { site: Site | null; failure: Failure | null; onRetry: (password?: string) => void; onClose: () => void }) {
  const [password, setPassword] = useState("");
  useEffect(() => setPassword(""), [failure]);
  const t: Trust | undefined = failure?.trust;
  const accept = async () => { try { await call("trust", { trust: t }); onRetry(); } catch (e) { toastError(e); } };
  return (
    <>
      <Modal open={!!site && failure?.kind === "trust"} onClose={onClose} title={t?.previous ? <><ShieldAlert className="size-5 text-bad" />La identidad de este equipo cambió</> : <><ShieldCheck className="size-5 text-accent" />Confirmá que es tu equipo</>}
        footer={<><Button onClick={onClose}>Cancelar</Button><Button variant={t?.previous ? "danger" : "primary"} onClick={accept}>{t?.previous ? "Confiar igual" : "Confiar y conectar"}</Button></>}>
        <div className="grid gap-3 text-[13.5px] leading-relaxed text-muted">
          {t?.previous
            ? <p>Antes, <strong className="text-fg">{t.host}</strong> se identificaba con otra clave. Pasa si reinstalaste el sistema, pero también si otro equipo se está haciendo pasar por este. Si no cambiaste nada, cancelá.</p>
            : <p>{t?.reason} Si <strong className="text-fg">{t?.host}</strong> es tuyo y estás en tu red, podés confiar. LapiFTP te avisa si después cambia.</p>}
          <div className="rounded-lg border bg-rail p-3"><div className="text-[12px] text-subtle">Huella {t?.kind === "tls" ? "del certificado" : "de la clave"}</div><code className="mt-1 block font-mono text-[12px] break-all text-fg select-text">{t?.fingerprint}</code>
            {t?.previous && <><div className="mt-2.5 text-[12px] text-subtle">La de antes</div><code className="mt-1 block font-mono text-[12px] break-all select-text">{t.previous}</code></>}</div>
        </div>
      </Modal>
      <Modal open={!!site && failure?.kind === "login"} onClose={onClose} title={<><KeyRound className="size-5 text-accent" />Contraseña de {site?.name}</>}
        footer={<><Button onClick={onClose}>Cancelar</Button><Button variant="primary" onClick={() => onRetry(password)}>Conectar</Button></>}>
        <form onSubmit={e => { e.preventDefault(); onRetry(password); }} className="grid gap-3">
          <p className="text-[13.5px] text-muted">{failure?.message}</p>
          <Field label={site?.auth === "key" ? "Contraseña de la clave privada" : `Contraseña de ${site?.user || "tu usuario"}`}><Input id="ask-password" type="password" autoFocus autoComplete="off" value={password} onChange={e => setPassword(e.target.value)} /></Field>
        </form>
      </Modal>
    </>
  );
}

const CHOICES: { value: Policy; label: string; detail: string }[] = [
  { value: "overwrite", label: "Reemplazar", detail: "Queda el que estás transfiriendo." },
  { value: "newer", label: "Reemplazar si es más nuevo", detail: "Compara fecha y tamaño." },
  { value: "resume", label: "Continuar", detail: "Agrega lo que falta, si se había cortado." },
  { value: "rename", label: "Guardar los dos", detail: "Al nuevo le agrega un número." },
  { value: "skip", label: "Saltear", detail: "Deja el que ya estaba." },
];

export function ConflictDialog() {
  const q = queue.use();
  const job: Job | undefined = q.jobs.find(j => j.state === "ask");
  const [all, setAll] = useState(false);
  const [hidden, setHidden] = useState<number | null>(null);
  if (!job || job.id === hidden) return null;
  const e = job.existing;
  const answer = (policy: Policy) => { setHidden(all ? null : job.id); call("queue", { action: "resolve", ids: all ? [] : [job.id], policy }).catch(toastError); };
  const Side = ({ title, size, time, newer }: { title: string; size?: number; time?: number | null; newer?: boolean }) => (
    <div className="rounded-lg border bg-rail p-3"><div className="flex items-center gap-2 text-[12px] text-subtle">{title}{newer && <Tag tone="accent">Más nuevo</Tag>}</div><div className="mt-1 text-[14px] font-semibold">{fmtBytes(size)}</div><div className="text-[12.5px] text-muted">{fmtDate(time ?? null) || "Fecha desconocida"}</div></div>
  );
  return (
    <Modal open onClose={() => answer("skip")} title={<><TriangleAlert className="size-5 text-warn" />Ya existe ese archivo</>}>
      <p className="mb-3 text-[13.5px] break-words text-muted"><strong className="text-fg">{job.name}</strong> ya está en {job.to ? siteName(job.to) : job.up ? siteName(job.site) : "tu PC"}.</p>
      <div className="mb-4 grid grid-cols-2 gap-3">
        <Side title="El que ya está" size={e?.size} time={e?.mtime} newer={!!e?.mtime && !!e.new_mtime && e.mtime > e.new_mtime + 2} />
        <Side title="El que llega" size={e?.new_size} time={e?.new_mtime} newer={!!e?.mtime && !!e.new_mtime && e.new_mtime > e.mtime + 2} />
      </div>
      <div className="grid gap-1.5">{CHOICES.map(c => (
        <button key={c.value} type="button" onClick={() => answer(c.value)} className="flex items-baseline justify-between gap-4 rounded-lg border px-3.5 py-2.5 text-left transition-colors hover:border-primary/50 hover:bg-hover"><span className="text-[13.5px] font-medium">{c.label}</span><span className="text-[12.5px] text-muted">{c.detail}</span></button>
      ))}</div>
      <label className="mt-4 flex items-center gap-2 text-[13px]"><input id="conflict-all" type="checkbox" checked={all} onChange={x => setAll(x.target.checked)} />Hacer lo mismo con todos los que falten</label>
    </Modal>
  );
}

export function PromptDialog({ ask, onClose }: { ask: { title: string; label: string; value: string; ok: string; run: (v: string) => Promise<unknown> } | null; onClose: () => void }) {
  const [value, setValue] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => { setValue(ask?.value ?? ""); setError(""); setBusy(false); }, [ask]);
  const go = async () => {
    const v = value.trim();
    if (!v || v === "." || v === ".." || v.includes("/")) return setError("Ese nombre no se puede usar.");
    setBusy(true);
    try { await ask!.run(v); onClose(); } catch (e) { setError((e as Error).message); setBusy(false); }
  };
  return (
    <Modal open={!!ask} onClose={onClose} title={ask?.title} footer={<><Button onClick={onClose}>Cancelar</Button><Button variant="primary" busy={busy} onClick={go}>{ask?.ok}</Button></>}>
      <form onSubmit={e => { e.preventDefault(); go(); }}>
        <Field label={ask?.label ?? ""}><Input id="prompt" autoFocus value={value} spellCheck={false} onChange={e => { setValue(e.target.value); setError(""); }}
          onFocus={e => { const dot = e.target.value.lastIndexOf("."); e.target.setSelectionRange(0, dot > 0 ? dot : e.target.value.length); }} /></Field>
        {error && <p role="alert" className="mt-2 text-[13px] text-bad">{error}</p>}
      </form>
    </Modal>
  );
}

export function PermsDialog({ ask, onClose }: { ask: { name: string; mode: string; run: (mode: number) => Promise<unknown> } | null; onClose: () => void }) {
  const [mode, setMode] = useState(0);
  const [busy, setBusy] = useState(false);
  useEffect(() => { setMode(parseInt(ask?.mode || "644", 8)); setBusy(false); }, [ask]);
  const go = async () => { setBusy(true); try { await ask!.run(mode); toast("Permisos cambiados."); onClose(); } catch (e) { toastError(e); setBusy(false); } };
  return (
    <Modal open={!!ask} onClose={onClose} title={`Permisos de ${ask?.name ?? ""}`} footer={<><Button onClick={onClose}>Cancelar</Button><Button variant="primary" busy={busy} onClick={go}>Aplicar</Button></>}>
      <table className="w-full text-[13.5px] [&_td]:py-1.5 [&_td]:text-center [&_th]:pb-1 [&_th]:font-medium [&_th]:text-muted">
        <thead><tr><td /><th>Leer</th><th>Escribir</th><th>Ejecutar</th></tr></thead>
        <tbody>{["Dueño", "Grupo", "Los demás"].map((who, i) => (
          <tr key={who}><td className="!text-left">{who}</td>{[4, 2, 1].map(bit => { const b = bit << (6 - i * 3); return <td key={bit}><input type="checkbox" aria-label={`${who}: ${{ 4: "leer", 2: "escribir", 1: "ejecutar" }[bit]}`} checked={(mode & b) > 0} onChange={() => setMode(mode ^ b)} /></td>; })}</tr>
        ))}</tbody>
      </table>
      <div className="mt-3 w-28"><Field label="En números"><Input id="perm-octal" value={mode.toString(8).padStart(3, "0")} onChange={e => { const v = e.target.value.replace(/[^0-7]/g, "").slice(-4); setMode(v ? parseInt(v, 8) : 0); }} /></Field></div>
    </Modal>
  );
}

export function ImportDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [file, setFile] = useState<string | null>(null);
  const [found, setFound] = useState<Found[] | null>(null);
  const [pick, setPick] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const scan = async (f: string | null) => {
    setFound(null);
    try {
      const list = await call<Found[]>("import_scan", { file: f });
      setFile(f);
      setFound(list);
      setPick(new Set(list.flatMap((x, i) => (x.already ? [] : [i]))));
    } catch (e) { toastError(e); setFound([]); }
  };
  useEffect(() => { if (open) { setBusy(false); scan(null); } }, [open]);
  const go = async () => {
    setBusy(true);
    try {
      const r = await call<{ count: number; sites: Site[] }>("import_apply", { file, pick: [...pick] });
      sites.set(r.sites);
      toast(`Se ${r.count === 1 ? "importó" : "importaron"} ${plural(r.count, "conexión", "conexiones")}.`);
      onClose();
    } catch (e) { toastError(e); setBusy(false); }
  };
  return (
    <Modal open={open} wide onClose={onClose} title={<><FileDown className="size-5 text-accent" />Importar de FileZilla</>}
      footer={<><Button className="mr-auto" onClick={() => call<string | null>("pick_xml").then(f => { if (f) scan(f); }, toastError)}>Elegir otro archivo</Button><Button variant="primary" busy={busy} disabled={!pick.size} onClick={go}>Importar {pick.size || ""}</Button></>}>
      {!found ? <Loading>Leyendo…</Loading> : !found.length ? <Empty>No encontré conexiones de FileZilla en esta PC. Podés elegir un archivo exportado desde FileZilla.</Empty> : (
        <ul className="grid gap-1">{found.map((f, i) => (
          <li key={i}><label className={cn("flex items-center gap-3 rounded-lg px-2.5 py-2 hover:bg-hover", f.already && "opacity-55")}>
            <input type="checkbox" checked={pick.has(i)} disabled={f.already} onChange={() => setPick(p => { const n = new Set(p); if (!n.delete(i)) n.add(i); return n; })} />
            <DeviceIcon site={f} size="sm" />
            <span className="min-w-0 flex-1"><span className="block truncate text-[13.5px] font-medium">{f.name}</span><span className="block truncate text-[12.5px] text-muted">{f.user && `${f.user} en `}{f.host}:{f.port}</span></span>
            {f.already ? <Tag>Ya está</Tag> : f.locked ? <Tag tone="warn">Sin contraseña: FileZilla la protege</Tag> : f.has_password ? <Tag tone="ok">Con contraseña</Tag> : null}
          </label></li>
        ))}</ul>
      )}
    </Modal>
  );
}

export function SettingsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const s = settings.use();
  const [checking, setChecking] = useState(false);
  if (!s) return null;
  const save = (c: Partial<Settings>) => saveSettings(c).catch(toastError);
  const Limit = ({ id, value, onChange }: { id: string; value: number; onChange: (v: number) => void }) => (
    <div className="flex w-36 items-center gap-2"><Input id={id} inputMode="numeric" defaultValue={value || ""} placeholder="Sin límite" onBlur={e => onChange(Math.min(+e.target.value.replace(/\D/g, "") || 0, 10_000_000))} /><span className="text-[12.5px] text-muted">KB/s</span></div>
  );
  return (
    <Modal open={open} onClose={onClose} title="Ajustes">
      <Section title="Transferencias">
        <SettingRow title="A la vez, en total"><Select id="set-max" className="w-18" value={s.max_transfers} onChange={e => save({ max_transfers: +e.target.value })}>{[1, 2, 3, 4, 5, 6, 8, 10, 12, 16].map(n => <option key={n}>{n}</option>)}</Select></SettingRow>
        <SettingRow title="Si el archivo ya existe"><Select id="set-conflict" className="w-60" value={s.conflict} onChange={e => save({ conflict: e.target.value as Policy })}><option value="ask">Preguntarme</option>{CHOICES.map(c => <option key={c.value} value={c.value}>{c.label}</option>)}</Select></SettingRow>
        <SettingRow title="Límite de bajada"><Limit id="set-down" value={s.limit_down} onChange={v => save({ limit_down: v })} /></SettingRow>
        <SettingRow title="Límite de subida"><Limit id="set-up" value={s.limit_up} onChange={v => save({ limit_up: v })} /></SettingRow>
      </Section>
      <Section title="Archivos">
        <SettingRow title="Mostrar archivos ocultos"><Switch label="Mostrar archivos ocultos" checked={s.show_hidden} onChange={v => save({ show_hidden: v })} /></SettingRow>
        <SettingRow title="Calcular cuánto ocupan las carpetas" detail="Recorre las carpetas que tenés a la vista, en esta PC y en el dispositivo. Si lo apagás, podés calcularlas con el clic derecho."><Switch label="Calcular cuánto ocupan las carpetas" checked={s.folder_sizes} onChange={v => save({ folder_sizes: v })} /></SettingRow>
        <SettingRow title="Editor para archivos del dispositivo" detail={s.editor || "Bloc de notas"}><div className="flex gap-2">{s.editor && <Button size="sm" onClick={() => save({ editor: "" })}>Volver al Bloc de notas</Button>}<Button size="sm" onClick={() => call<string | null>("pick_exe").then(f => { if (f) save({ editor: f }); }, toastError)}>Elegir</Button></div></SettingRow>
        <SettingRow title="Subir los cambios al guardar" detail="Cuando editás un archivo del dispositivo, se sube solo cada vez que lo guardás."><Switch label="Subir los cambios al guardar" checked={s.edit_auto_upload} onChange={v => save({ edit_auto_upload: v })} /></SettingRow>
      </Section>
      <Section title="Aplicación">
        <SettingRow title="Tema"><Tabs value={s.theme} onChange={v => save({ theme: v })} options={[{ value: "auto", label: "Automático" }, { value: "dark", label: "Oscuro" }, { value: "light", label: "Claro" }]} /></SettingRow>
        <SettingRow title="Mostrar cuáles están encendidos" detail="Cada minuto prueba si responden los dispositivos de tu red. A los de internet no los consulta."><Switch label="Mostrar cuáles están encendidos" checked={s.check_online} onChange={v => save({ check_online: v })} /></SettingRow>
        <SettingRow title="Conexiones de FileZilla" detail={boot.get()?.filezilla ? "Hay una configuración de FileZilla en esta PC." : undefined}><Button size="sm" onClick={() => { onClose(); window.dispatchEvent(new Event("lapi-import")); }}>Importar</Button></SettingRow>
      </Section>
      <div className="mt-4 flex items-center justify-between"><p className="text-[12.5px] text-subtle">LapiFTP {__APP_VERSION__}</p><Button size="sm" variant="ghost" busy={checking} onClick={async () => { setChecking(true); try { const u = await call<Update>("update_check"); if (u.available) { onClose(); update.set(u); } else toast("Ya tenés la última versión."); } catch (e) { toastError(e); } setChecking(false); }}>Buscar actualización</Button></div>
    </Modal>
  );
}

/** Transferencias que quedaron de la vez anterior. */
export function ResumeDialog({ pending, onClose, onResume }: { pending: Record<string, number> | null; onClose: () => void; onResume: (ids: string[]) => void }) {
  const list = sites.use().filter(s => pending?.[s.id]);
  const total = list.reduce((n, s) => n + pending![s.id], 0);
  const discard = async () => {
    if (!(await confirm({ title: "¿Descartar lo que falta?", body: "Se vacía la cola. Los archivos que ya se transfirieron no se tocan.", ok: "Descartar", danger: true }))) return;
    call("queue", { action: "cancel", ids: [] }).then(onClose, toastError);
  };
  return (
    <Modal open={total > 0} onClose={onClose} title="Quedaron transferencias sin terminar"
      footer={<><Button variant="ghost" className="mr-auto" onClick={discard}>Descartar</Button><Button onClick={onClose}>Más tarde</Button><Button variant="primary" onClick={() => { onClose(); onResume(list.map(s => s.id)); }}>Conectar y seguir</Button></>}>
      <ul className="grid gap-2">{list.map(s => (
        <li key={s.id} className="flex items-center gap-3"><DeviceIcon site={s} size="sm" /><span className="min-w-0 flex-1 truncate text-[13.5px] font-medium">{s.name}</span><span className="text-[13px] text-muted">{plural(pending![s.id], "pendiente", "pendientes")}</span></li>
      ))}</ul>
      <p className="mt-4 text-[13px] text-muted">Los archivos cortados siguen desde donde quedaron. Si lo dejás para más tarde, continúan solos cuando te conectes al dispositivo.</p>
    </Modal>
  );
}

export function UpdateDialog({ info, onClose }: { info: Update | null; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const go = async () => {
    setBusy(true); setFailed("");
    try { await call("update_install"); send("quit"); } catch (e) { setFailed((e as Error).message); setBusy(false); }
  };
  return (
    <Modal open={!!info} onClose={() => { if (!busy) onClose(); }} title={`LapiFTP ${info?.version ?? ""} está disponible`}
      footer={<><Button variant="ghost" className="mr-auto" onClick={() => call("update_page").catch(toastError)}>Ver en GitHub</Button><Button disabled={busy} onClick={onClose}>Más tarde</Button><Button variant="primary" busy={busy} onClick={go}>Actualizar ahora</Button></>}>
      <div className="max-h-72 overflow-y-auto text-[13.5px] leading-relaxed whitespace-pre-wrap text-muted select-text">{info?.notes.split(/^## Descargas/m)[0].replace(/^#+ /gm, "").replace(/\*\*|`/g, "").trim()}</div>
      <p className="mt-3 text-[13px] text-muted">LapiFTP se cierra y se vuelve a abrir. Si hay transferencias en curso, se guardan para seguirlas después.</p>
      {failed && <p role="alert" className="mt-3 text-[13px] text-bad">{failed}</p>}
    </Modal>
  );
}

export async function removeSite(site: Site) {
  if (!(await confirm({ title: `¿Borrar ${site.name}?`, body: "Se borran la conexión y su contraseña guardada. Los archivos del dispositivo no se tocan.", ok: "Borrar conexión", danger: true }))) return false;
  try { sites.set((await call<{ sites: Site[] }>("site_delete", { id: site.id })).sites); return true; } catch (e) { toastError(e); return false; }
}
export const newSite = (over: Partial<Site> = {}) => blankSite({ kind: "ps5", ...KINDS.ps5.preset, ...over });
