import type { ReactNode } from "react";
import type { Protocol, Site } from "./api";
import { cn } from "./kit/lib";

type Kind = { name: string; group: "Consolas" | "Computadoras" | "Red y servidores" | "Otros"; color: string; preset: Partial<Pick<Site, "protocol" | "port" | "auth" | "user" | "max_transfers">>; hint?: string; art: ReactNode };

// Cada dibujo va en 48×48: contorno con el color del dispositivo, relleno suave (.f) y detalles llenos (.s).
const r = (x: number, y: number, w: number, h: number, rx = 2, c?: string) => <rect key={`${x},${y},${w}`} x={x} y={y} width={w} height={h} rx={rx} className={c} />;
const c = (cx: number, cy: number, q: number, k?: string) => <circle key={`${cx},${cy},${q}`} cx={cx} cy={cy} r={q} className={k} />;
const p = (d: string, k?: string) => <path key={d} d={d} className={k} />;

const console_ = (port: number, protocol: Protocol = "ftp") => ({ protocol, port, auth: "anonymous" as const, max_transfers: 1 });
const ssh = (user = "") => ({ protocol: "sftp" as const, port: 22, auth: "password" as const, user, max_transfers: 3 });

export const KINDS: Record<string, Kind> = {
  ps5: { name: "PlayStation 5", group: "Consolas", color: "#3b82f6", preset: console_(2121), hint: "Suele ser el puerto 2121 o 1337, según el programa que uses en la consola.", art: <>{p("M15 5c2 9 2 28 0 37h4c2-11 2-27 0-36z", "f")}{p("M33 5c-2 9-2 28 0 37h-4c-2-11-2-27 0-36z", "f")}{p("M20 9h8v31h-8z", "s")}{p("M12 43h24")}</> },
  ps4: { name: "PlayStation 4", group: "Consolas", color: "#4f8dfd", preset: console_(2121), hint: "Suele ser el puerto 2121.", art: <>{p("M7 20h36l-3 13H4z", "f")}{p("M5.5 26h36")}{p("M24 20l-1.5 6")}{p("M9 30h8", "t")}</> },
  ps3: { name: "PlayStation 3", group: "Consolas", color: "#6366f1", preset: console_(21), art: <>{p("M5 24c8-7 30-7 38 0v9H5z", "f")}{p("M5 27h38")}{p("M11 30h12", "t")}{c(37, 30.2, 1, "s")}</> },
  ps2: { name: "PlayStation 2", group: "Consolas", color: "#7c74f5", preset: console_(21), art: <>{p("M15 5h13v38H15z", "f")}{p("M28 9h6v30h-6z", "f")}{p("M19 5v38M23.5 5v38", "t")}{p("M12 43h25")}</> },
  vita: { name: "PS Vita", group: "Consolas", color: "#0ea5e9", preset: console_(1337), hint: "VitaShell usa el puerto 1337.", art: <>{r(3, 14, 42, 20, 10, "f")}{r(13, 17, 22, 14, 1.5)}{c(8, 24, 2, "s")}{c(40, 24, 2, "s")}</> },
  psp: { name: "PSP", group: "Consolas", color: "#64748b", preset: console_(21), art: <>{p("M9 14h30c4 0 6 5 6 10s-2 10-6 10H9c-4 0-6-5-6-10s2-10 6-10z", "f")}{r(13, 17, 22, 13, 1)}{p("M8 21v6M5 24h6")}{c(40, 22, 1.2, "s")}{c(40, 27, 1.2, "s")}{p("M20 32.500h8", "t")}</> },
  xbox: { name: "Xbox", group: "Consolas", color: "#22c55e", preset: console_(21), art: <>{r(13, 4, 22, 39, 2, "f")}{c(24, 9.5, 2.5, "s")}{p("M18 16h12M18 20h12M18 24h12", "t")}{c(18, 38, 1, "s")}</> },
  xbox360: { name: "Xbox 360", group: "Consolas", color: "#84cc16", preset: { protocol: "ftp", port: 21, auth: "password", user: "xbox", max_transfers: 1 }, hint: "Aurora y FSD piden usuario y contraseña: están en los ajustes de FTP de la consola.", art: <>{p("M15 5c3 6 3 32 0 38h18c-3-6-3-32 0-38z", "f")}{c(24, 34, 4)}{c(24, 34, 1.2, "s")}{p("M22 10v14")}</> },
  switch: { name: "Nintendo Switch", group: "Consolas", color: "#ef4444", preset: console_(5000), hint: "Suele ser el puerto 5000.", art: <>{p("M12 11H9a6 6 0 0 0-6 6v14a6 6 0 0 0 6 6h3z", "s")}{p("M36 11h3a6 6 0 0 1 6 6v14a6 6 0 0 1-6 6h-3z", "f")}{r(12, 11, 24, 26, 0, "f")}{c(7.5, 19, 1.8, "h")}{c(40.5, 29, 1.8, "s")}</> },
  wiiu: { name: "Wii U", group: "Consolas", color: "#06b6d4", preset: console_(21), art: <>{r(3, 12, 42, 24, 7, "f")}{r(13, 16, 22, 14, 1)}{c(8, 19, 1.8, "s")}{c(40, 19, 1.8, "s")}{p("M8 25v5M5.5 27.500h5")}{c(24, 33, 1, "s")}</> },
  wii: { name: "Wii", group: "Consolas", color: "#38bdf8", preset: console_(21), art: <>{p("M17 5h13v35H17z", "f")}{p("M21 9v18")}{c(26.5, 35, 1.2, "s")}{p("M13 43l3-6h16l3 6z", "f")}</> },
  "3ds": { name: "Nintendo 3DS", group: "Consolas", color: "#f43f5e", preset: console_(5000), hint: "ftpd usa el puerto 5000.", art: <>{r(7, 4, 34, 19, 3, "f")}{r(12, 8, 24, 11, 1)}{r(7, 25, 34, 19, 3, "f")}{r(16, 28, 16, 12, 1)}{c(11.5, 32, 2, "s")}{c(36.5, 32, 2, "s")}{p("M7 24h34", "t")}</> },
  deck: { name: "Steam Deck", group: "Consolas", color: "#8b5cf6", preset: ssh("deck"), hint: "Activá SSH en el modo escritorio.", art: <>{p("M10 13h28c5 0 7 3 7 8v5c0 6-2 10-5 10-2 0-3-2-5-2H13c-2 0-3 2-5 2-3 0-5-4-5-10v-5c0-5 2-8 7-8z", "f")}{r(14, 17, 20, 13, 1)}{c(8.5, 20, 2)}{c(39.5, 20, 2)}{r(7, 25.5, 3.5, 3.5, 0.8, "s")}{r(37.5, 25.5, 3.5, 3.5, 0.8, "s")}</> },
  retro: { name: "Consola retro", group: "Consolas", color: "#a855f7", preset: console_(21), art: <>{r(3, 15, 42, 19, 4, "f")}{p("M13 20v9M8.5 24.500h9")}{c(32, 27, 2.5, "s")}{c(39, 22, 2.5, "s")}{p("M21 28h5", "t")}</> },

  pc: { name: "PC", group: "Computadoras", color: "#60a5fa", preset: { protocol: "auto", port: 21, auth: "password", max_transfers: 3 }, art: <>{r(3, 9, 28, 20, 2, "f")}{p("M17 29v6M10 35.500h14")}{r(34, 9, 11, 27, 2, "f")}{p("M37 14h5M37 18h5", "t")}{c(39.5, 31, 1.2, "s")}</> },
  laptop: { name: "Notebook", group: "Computadoras", color: "#818cf8", preset: ssh(), art: <>{r(9, 10, 30, 20, 2, "f")}{p("M3 34h42l-2 4H5z", "s")}</> },
  mac: { name: "Mac", group: "Computadoras", color: "#94a3b8", preset: ssh(), art: <>{r(4, 7, 40, 27, 2.5, "f")}{p("M4 28h40", "t")}{p("M20 34l-1.5 7h11L28 34M14 41.500h20")}</> },
  linux: { name: "Linux", group: "Computadoras", color: "#eab308", preset: ssh(), art: <>{r(4, 8, 40, 32, 3, "f")}{p("M4 15h40", "t")}{p("M11 22l5 4-5 4M20 31h9")}{c(9, 11.5, 1, "s")}{c(13, 11.5, 1, "s")}</> },
  raspberry: { name: "Raspberry Pi", group: "Computadoras", color: "#ec4899", preset: ssh("pi"), art: <>{r(4, 11, 40, 27, 3, "f")}{r(16, 19, 11, 11, 1, "s")}{r(37, 15, 9, 7, 1, "f")}{r(37, 26, 9, 7, 1, "f")}{p("M9 15h22", "d")}{p("M10 38v3M16 38v3")}</> },

  server: { name: "Servidor", group: "Red y servidores", color: "#14b8a6", preset: ssh(), art: <>{r(6, 6, 36, 10, 2, "f")}{r(6, 19, 36, 10, 2, "f")}{r(6, 32, 36, 10, 2, "f")}{[11, 24, 37].map(y => c(12, y, 1.5, "s"))}{p("M27 11h10M27 24h10M27 37h10", "t")}</> },
  nas: { name: "NAS", group: "Red y servidores", color: "#f59e0b", preset: ssh(), art: <>{r(7, 5, 34, 37, 3, "f")}{r(12, 11, 6.5, 20, 1)}{r(20.8, 11, 6.5, 20, 1)}{r(29.5, 11, 6.5, 20, 1)}{p("M15.2 15v5M24 15v5M32.7 15v5", "t")}{c(13.5, 36.5, 1.2, "s")}{c(18.5, 36.5, 1.2, "s")}</> },
  router: { name: "Router", group: "Red y servidores", color: "#22d3ee", preset: ssh("root"), art: <>{r(4, 27, 40, 13, 3, "f")}{p("M11 27V8M37 27V8")}{c(12, 33.5, 1.4, "s")}{c(18, 33.5, 1.4, "s")}{p("M27 33.500h11", "t")}{p("M19 19c3-3 7-3 10 0M22 23c1.2-1 2.8-1 4 0", "t")}</> },
  web: { name: "Sitio web", group: "Red y servidores", color: "#10b981", preset: { protocol: "auto", port: 21, auth: "password", max_transfers: 3 }, art: <>{c(24, 24, 19, "f")}{p("M5 24h38M24 5c-11 11-11 27 0 38M24 5c11 11 11 27 0 38")}</> },
  cloud: { name: "Nube o VPS", group: "Red y servidores", color: "#7dd3fc", preset: ssh(), art: <>{p("M14 37a9.5 9.5 0 0 1-1-19 13 13 0 0 1 25 3 8 8 0 0 1-1 16z", "f")}{p("M24 34V24M20 28l4-4 4 4")}</> },
  drive: { name: "Disco de red", group: "Red y servidores", color: "#fb923c", preset: { protocol: "auto", port: 21, auth: "password", max_transfers: 2 }, art: <>{r(9, 5, 30, 38, 3, "f")}{c(24, 20, 10)}{c(24, 20, 2, "s")}{p("M24 20l-6 14")}{c(34, 38, 1.2, "s")}</> },

  phone: { name: "Celular", group: "Otros", color: "#34d399", preset: console_(2121), hint: "El puerto lo muestra la app de FTP del celular.", art: <>{r(13, 4, 22, 40, 4, "f")}{p("M21 8.500h6", "t")}{c(24, 38.5, 1.8, "s")}</> },
  tablet: { name: "Tablet", group: "Otros", color: "#2dd4bf", preset: console_(2121), art: <>{r(8, 5, 32, 38, 4, "f")}{r(12, 10, 24, 26, 1)}{c(24, 39.5, 1.3, "s")}</> },
  tv: { name: "TV o TV Box", group: "Otros", color: "#f472b6", preset: console_(2121), art: <>{r(3, 8, 42, 27, 2.5, "f")}{p("M15 41h18M24 35v6")}{p("M21 17l8 4.5-8 4.500z", "s")}</> },
  camera: { name: "Cámara", group: "Otros", color: "#fbbf24", preset: { protocol: "ftp", port: 21, auth: "password", max_transfers: 1 }, art: <>{p("M6 14h9l3-5h12l3 5h9v26H6z", "f")}{c(24, 26, 8)}{c(24, 26, 3, "s")}{c(37, 19, 1.2, "s")}</> },
  printer3d: { name: "Impresora 3D", group: "Otros", color: "#fb7185", preset: ssh("pi"), art: <>{p("M8 42V6h32v36z", "f")}{p("M8 15h32")}{r(19, 12, 10, 7, 1, "s")}{p("M24 19v4")}{p("M18 36v-7l6-3 6 3v7z", "f")}{p("M13 38h22")}</> },
  other: { name: "Otro", group: "Otros", color: "#a3a3a3", preset: {}, art: <>{r(7, 7, 34, 34, 6, "f")}{p("M17 21l7-6 7 6M17 27l7 6 7-6")}</> },
};
/** Palabras que delatan qué equipo es. Van en orden: gana la primera que aparece. */
const WORDS: [string, RegExp][] = [
  ["deck", /\bsteam ?(deck|os)|\bdeck\b/],
  ["ps5", /\b(ps|play|play ?station) ?5(?!\d)/], ["ps4", /\b(ps|play|play ?station) ?4(?!\d)/], ["ps3", /\b(ps|play|play ?station) ?3(?!\d)/], ["ps2", /\b(ps|play|play ?station) ?2(?!\d)/],
  ["vita", /\b(ps ?)?vita\b/], ["psp", /\bpsp/],
  ["xbox360", /\bx(box)? ?360/], ["xbox", /\bxbox/],
  ["wiiu", /\bwii ?u\b/], ["wii", /\bwii/], ["3ds", /\b(new )?[23]ds/], ["switch", /\b(nintendo|switch|nsw)\b/],
  ["retro", /\b(retro|batocera|recalbox|arcade|mame|emulador)/],
  ["printer3d", /\b(impresora|octoprint|octopi|klipper|ender|prusa|bambu|voron)/],
  ["raspberry", /\b(raspberry|raspi|rpi|pi ?hole|pi ?[345]?\b)/],
  ["nas", /\b(nas\b|synology|diskstation|qnap|truenas|unraid|openmediavault)/],
  ["router", /\b(router|openwrt|mikrotik|modem|unifi)/],
  ["cloud", /\b(vps|nube|cloud|aws|azure|hetzner)\b/],
  ["tv", /\b(tv|tele|televisor|smart ?tv|android ?tv|tv ?box|chromecast|fire ?stick|roku)\b/],
  ["tablet", /\b(tablet|ipad|galaxy tab)/],
  ["phone", /\b(celu|telefono|movil|phone|iphone|android|samsung|galaxy|xiaomi|redmi|motorola|moto|pixel)/],
  ["camera", /\b(camara|camera|gopro|canon|nikon)/],
  ["mac", /\b(mac|macbook|macos|imac|mac ?mini)\b/],
  ["laptop", /\b(notebook|laptop|portatil|thinkpad)/],
  ["server", /\b(server|servidor|srv|proxmox|homelab|docker)/],
  ["linux", /\b(linux|ubuntu|debian|fedora|arch|mint)\b/],
  ["web", /\b(web|hosting|www|sitio)\b/],
  ["drive", /\b(disco|hdd|ssd)\b/],
  ["pc", /\b(pc|desktop|escritorio|windows|gamer)\b/],
];
/** Qué dispositivo parece ser por su nombre: «steamdeck», «Steam Deck» y «steam-deck» son lo mismo. */
export function guessKind(name: string): string | null {
  const text = name.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, " ").trim();
  return WORDS.find(([, re]) => re.test(text))?.[0] ?? null;
}
export const kindOf = (kind: string) => KINDS[kind] ?? KINDS.other;
export const colorOf = (s: Pick<Site, "kind" | "color">) => s.color || kindOf(s.kind).color;

const SIZE = { sm: "size-8 rounded-lg", md: "size-10 rounded-xl", lg: "size-16 rounded-2xl" };

/** Ícono del dispositivo: el dibujo sobre un fondo de su color, o la imagen que eligió el usuario. */
export function DeviceIcon({ site, size = "md", online, className }: { site: Pick<Site, "kind" | "color" | "image">; size?: keyof typeof SIZE; online?: boolean; className?: string }) {
  const color = colorOf(site);
  return (
    <span className={cn("relative grid shrink-0 place-items-center", SIZE[size], className)} style={{ color, background: `color-mix(in oklab, ${color} 16%, transparent)` }}>
      {site.image ? <img src={site.image} alt="" className="size-full rounded-[inherit] object-contain p-[12%]" /> : <svg viewBox="0 0 48 48" className="device size-[72%]" aria-hidden>{kindOf(site.kind).art}</svg>}
      {online && <i className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-2 border-bg bg-ok" title="Encendido" />}
    </span>
  );
}
