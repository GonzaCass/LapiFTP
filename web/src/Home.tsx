import { Copy, FileDown, FolderHeart, LoaderCircle, Pencil, Plus, Search, Star, Trash2, X, Zap } from "lucide-react";
import { useState, type MouseEvent } from "react";
import { hostOf, parseAddress, PROTOCOLS, type Site } from "./api";
import { colorOf, DeviceIcon, KINDS } from "./devices";
import { cn } from "./kit/lib";
import { Button, Input } from "./kit/ui";
import { folderName } from "./Pane";
import { boot, online, open, sites } from "./state";

const ago = (t: number) => {
  if (!t) return "Todavía no te conectaste";
  const d = Math.floor((Date.now() / 1000 - t) / 86400);
  return d <= 0 ? "Usado hoy" : d === 1 ? "Usado ayer" : d < 30 ? `Usado hace ${d} días` : `Usado el ${new Date(t * 1000).toLocaleDateString("es-AR")}`;
};

type Props = { connecting: string | null; onConnect: (s: Site, password?: string) => void; onEdit: (s: Site | null) => void; onImport: () => void; onFavorite: (s: Site) => void; onFolder: (s: Site, path: string) => void; onDropFolder: (s: Site, path: string) => void; onDuplicate: (s: Site) => void; onRemove: (s: Site) => void; onMenu: (e: MouseEvent, s: Site) => void };

/** Las tarjetas entran una detrás de otra. */
const delay = (i: number) => ({ animationDelay: `${Math.min(i, 12) * 30}ms` });

function Card({ s, i, connecting, onConnect, onEdit, onFavorite, onDuplicate, onRemove, onMenu }: Props & { s: Site; i: number }) {
  const on = online.use()[s.id];
  const connected = open.use().some(o => o.site.id === s.id);
  const busy = connecting === s.id;
  const tool = "grid size-7 place-items-center rounded-md text-muted hover:bg-hover hover:text-fg [&_svg]:size-3.5";
  return (
    <article onContextMenu={e => onMenu(e, s)} className="group relative animate-enter overflow-hidden rounded-2xl border bg-surface transition-[border-color,translate,box-shadow] duration-200 ease-kit hover:-translate-y-0.5 hover:shadow-lg focus-within:border-line-strong hover:border-line-strong" style={{ ...delay(i), backgroundImage: `linear-gradient(150deg, color-mix(in oklab, ${colorOf(s)} 13%, transparent), transparent 55%)` }}>
      <button type="button" disabled={!!connecting} onClick={() => onConnect(s)} className="flex w-full flex-col p-4 text-left outline-offset-[-3px]" aria-label={`Conectar a ${s.name}`}>
        <DeviceIcon site={s} size="lg" className="transition-transform duration-200 ease-kit group-hover:scale-106" />
        <span className="mt-3 block w-full truncate font-display text-[15.5px] font-semibold">{s.name}</span>
        <span className="mt-0.5 block w-full truncate text-[12.5px] text-muted">{PROTOCOLS[s.protocol].name}, {hostOf(s)}:{s.port}</span>
        <span className="mt-3 flex h-5 items-center gap-1.5 text-[12.5px] text-muted">
          {busy ? <><LoaderCircle className="size-3.5 animate-spin" />Conectando…</> : connected ? <><i className="size-2 rounded-full bg-primary" />Conectado</> : on ? <><i className="size-2 rounded-full bg-ok" />Encendido</> : on === false ? <><i className="size-2 rounded-full bg-line-strong" />No responde</> : ago(s.last_used)}
        </span>
      </button>
      <div className="absolute top-3 right-3 flex gap-0.5">
        <div className="flex gap-0.5 opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100">
          <button type="button" className={tool} title="Editar" aria-label={`Editar ${s.name}`} onClick={() => onEdit(s)}><Pencil /></button>
          <button type="button" className={tool} title="Duplicar" aria-label={`Duplicar ${s.name}`} onClick={() => onDuplicate(s)}><Copy /></button>
          <button type="button" className={cn(tool, "hover:text-bad")} title="Borrar" aria-label={`Borrar ${s.name}`} onClick={() => onRemove(s)}><Trash2 /></button>
        </div>
        <button type="button" className={cn(tool, !s.favorite && "opacity-0 group-focus-within:opacity-100 group-hover:opacity-100", s.favorite && "text-warn [&_svg]:fill-current")} title={s.favorite ? "Quitar de favoritos" : "Favorito"} aria-pressed={s.favorite} aria-label={`Favorito: ${s.name}`} onClick={() => onFavorite(s)}><Star /></button>
      </div>
    </article>
  );
}

export function Home(props: Props) {
  const all = sites.use();
  const b = boot.use();
  const [address, setAddress] = useState("");
  const [bad, setBad] = useState(false);
  const [filter, setFilter] = useState("");
  const quick = () => {
    const r = parseAddress(address);
    if (!r) return setBad(true);
    props.onConnect({ ...r.site, id: `rapida-${Date.now()}`, temporary: true }, r.password || (r.site.auth === "password" ? undefined : ""));
  };
  const text = filter.trim().toLowerCase();
  const shown = all.filter(s => !text || `${s.name} ${s.host} ${s.hostname} ${s.group} ${KINDS[s.kind]?.name}`.toLowerCase().includes(text)).sort((a, b_) => +b_.favorite - +a.favorite || a.name.localeCompare(b_.name, "es"));
  const groups = [...new Set(shown.map(s => s.group))].sort((a, b_) => +!a - +!b_ || a.localeCompare(b_, "es"));
  return (
    <div className="mx-auto w-full max-w-6xl px-3 pt-3 pb-8">
      <header className="mb-5 flex flex-wrap items-end justify-between gap-4">
        <div><h1 className="text-[24px] font-semibold">Tus dispositivos</h1><p className="mt-0.5 text-[13.5px] text-muted">Tocá uno para ver sus archivos. Podés abrir varios y tenerlos juntos en la pantalla.</p></div>
        <div className="flex gap-2">
          {b?.filezilla && <Button icon={<FileDown />} onClick={props.onImport}>Importar de FileZilla</Button>}
          <Button variant="primary" icon={<Plus />} onClick={() => props.onEdit(null)}>Agregar dispositivo</Button>
        </div>
      </header>
      <div className="mb-6 flex flex-wrap gap-3">
        <form className="flex min-w-80 flex-1 gap-2" onSubmit={e => { e.preventDefault(); quick(); }}>
          <div className="relative min-w-0 flex-1"><Zap className="absolute top-2.5 left-3 size-4 text-subtle" /><Input id="quick" aria-label="Conexión rápida" aria-invalid={bad} className={cn("pl-9", bad && "border-bad/60")} placeholder="Conexión rápida: 192.168.0.10:2121 o sftp://pi@192.168.0.5" spellCheck={false} value={address} onChange={e => { setAddress(e.target.value); setBad(false); }} />
            {bad && <p role="alert" className="mt-1.5 text-[12.5px] text-bad">Escribí una dirección como 192.168.0.10:2121 o sftp://usuario@equipo.</p>}</div>
          <Button type="submit" disabled={!address.trim() || !!props.connecting}>Conectar</Button>
        </form>
        {all.length > 6 && <div className="relative w-56"><Search className="absolute top-2.5 left-3 size-4 text-subtle" /><Input id="filter" aria-label="Buscar dispositivo" className="pl-9" placeholder="Buscar" value={filter} onChange={e => setFilter(e.target.value)} /></div>}
      </div>
      {!text && all.some(s => s.folders.length > 0) && (
        <section aria-label="Carpetas favoritas" className="mb-6">
          <h2 className="mb-2.5 flex items-center gap-2 text-[14px] font-semibold text-muted"><FolderHeart className="size-4" />Carpetas favoritas</h2>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(214px,1fr))] gap-2">
            {[...all].sort((x, y) => +y.favorite - +x.favorite || x.name.localeCompare(y.name, "es")).flatMap(s => s.folders.map(path => ({ s, path }))).map(({ s, path }, i) => (
              <div key={s.id + path} style={delay(i)} className="group relative animate-enter">
                <button type="button" disabled={!!props.connecting} onClick={() => props.onFolder(s, path)} title={path} className="flex w-full min-w-0 items-center gap-3 rounded-xl border bg-surface p-2.5 pr-9 text-left transition-colors hover:border-line-strong hover:bg-raised">
                  <DeviceIcon site={s} size="sm" />
                  <span className="min-w-0"><span className="block truncate text-[13px] font-medium">{folderName(path)}</span><span className="block truncate text-[12px] text-muted">{s.name}</span></span>
                </button>
                <button type="button" aria-label={`Quitar ${folderName(path)} de favoritas`} title="Quitar de favoritas" onClick={() => props.onDropFolder(s, path)} className="absolute top-3.5 right-2.5 grid size-6 place-items-center rounded-md text-subtle opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 hover:bg-hover hover:text-fg"><X className="size-3.5" /></button>
              </div>
            ))}
          </div>
        </section>
      )}
      {!all.length ? (
        <div className="grid justify-items-center gap-4 rounded-2xl border border-dashed border-line-strong px-6 py-14 text-center">
          <div className="flex gap-2.5">{["ps5", "switch", "pc", "raspberry", "nas", "phone"].map(k => <DeviceIcon key={k} site={{ kind: k, color: "", image: null }} size="lg" />)}</div>
          <div><h2 className="text-[17px] font-semibold">Agregá tu primer dispositivo</h2><p className="mt-1 max-w-md text-[13.5px] text-muted">Consolas, PCs, NAS, servidores o el celular. Queda guardado con su ícono y la próxima vez te conectás con un clic.</p></div>
          <Button variant="primary" icon={<Plus />} onClick={() => props.onEdit(null)}>Agregar dispositivo</Button>
        </div>
      ) : !shown.length ? <p className="py-10 text-center text-[13.5px] text-muted">Ningún dispositivo coincide con «{filter}».</p> : groups.map(g => (
        <section key={g} className="mb-6">
          {(g || groups.length > 1) && <h2 className="mb-2.5 text-[14px] font-semibold text-muted">{g || "Sin grupo"}</h2>}
          <div className="grid grid-cols-[repeat(auto-fill,minmax(214px,1fr))] gap-3">{shown.filter(s => s.group === g).map((s, i) => <Card key={s.id} s={s} i={i} {...props} />)}</div>
        </section>
      ))}
    </div>
  );
}
