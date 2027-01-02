// Motor de mentira para desarrollar la interfaz en el navegador. No entra en el programa final.
import { blankSite, type Entry, type Site } from "./api";
import { KINDS } from "./devices";

const s = (id: string, name: string, kind: string, host: string, over: Partial<Site> = {}) => blankSite({ id, name, kind, host, ...KINDS[kind].preset, ...over });
const now = Math.floor(Date.now() / 1000);
let sites: Site[] = location.hash === "#vacio" ? [] : [
  s("a", "PS5 del living", "ps5", "192.168.0.21", { group: "Consolas", favorite: true, last_used: now - 4000, folders: ["/data/pkg", "/mnt/usb0"] }), s("b", "PS4 vieja", "ps4", "192.168.0.22", { group: "Consolas" }), s("c", "Switch", "switch", "192.168.0.23", { group: "Consolas", last_used: now - 90000 }),
  s("d", "Xbox 360", "xbox360", "192.168.0.24", { group: "Consolas" }), s("e", "Steam Deck", "deck", "192.168.0.25", { group: "Consolas" }), s("f", "PC del escritorio", "pc", "192.168.0.30", { group: "Casa", user: "ana" }),
  s("g", "Raspberry", "raspberry", "192.168.0.31", { group: "Casa", favorite: true }), s("h", "NAS", "nas", "192.168.0.32", { group: "Casa", user: "ana", hostname: "nas.local", folders: ["/volumen1/Fotos", "/volumen1/Juegos"] }), s("i", "Celular", "phone", "192.168.0.40", { group: "Casa" }),
  s("j", "Mi sitio web", "web", "ftp.ejemplo.com", { group: "Internet", user: "web", last_used: now - 86400 * 12 }),
];
const f = (name: string, size: number, days = 1): Entry => ({ name, dir: false, link: false, size, mtime: now - days * 86400, perm: "644" });
const d = (name: string, days = 1): Entry => ({ name, dir: true, link: false, size: 0, mtime: now - days * 86400, perm: "755" });
const REMOTE = [d("data"), d("mnt", 30), d("system", 200), d("user", 9), f("config.ini", 2400, 3), f("juego-demo.pkg", 8.4e9, 6), f("captura 01.png", 3.1e6, 2), f("notas.txt", 830, 1), f("respaldo.zip", 412e6, 20)];
const NAS = [d("Copias de seguridad", 3), d("Juegos", 5), d("Películas", 60), d("PS5", 1), f("inventario.csv", 48200, 9), f("leeme.txt", 1400, 90)];
const LOCAL = [d("Capturas", 2), d("Juegos", 5), d("Música", 40), f("notas.txt", 1200, 0), f("juego-demo.pkg", 8.4e9, 6), f("tema.mp3", 7.8e6, 11), f("video.mp4", 1.3e9, 4), f("foto.jpg", 2.2e6, 8), f("script.py", 5400, 3)];
const settings = { theme: "dark", max_transfers: 4, limit_down: 0, limit_up: 0, conflict: "ask", show_hidden: true, editor: "", edit_auto_upload: true, check_online: true, local_dir: "", folder_sizes: true, folders: ["C:\\Users\\ana\\Downloads", "D:\\Juegos"] };
const emit = (n: string, v: unknown) => window.__lapiEvent?.(n, v);
const job = (id: number, name: string, up: boolean, size: number, done: number, state: string, over = {}) => ({ id, site: "a", up, dir: false, name, to: null, target: "", local: "C:\\x\\" + name, remote: "/" + name, size, done, state, error: null, speed: state === "running" ? 41e6 : 0, tries: 0, existing: null, ...over });
const snapshot = (ask = false) => ({ jobs: [ask && job(9, "notas.txt", true, 1200, 0, "ask", { existing: { size: 830, mtime: now - 86400, new_size: 1200, new_mtime: now } }), job(1, "juego-demo.pkg", true, 8.4e9, 3.3e9, "running"), job(2, "video.mp4", true, 1.3e9, 9e8, "running"), job(3, "respaldo.zip", false, 4e8, 1e8, "error", { error: "Se cortó la conexión." }), job(4, "foto.jpg", true, 2.2e6, 0, "waiting"), job(5, "tema.mp3", true, 7.8e6, 7.8e6, "done")].filter(Boolean), paused: false, speed: 82e6, left: 5.5e9, waiting: 1, running: 2, ask: ask ? 1 : 0, done: 1, errors: 1 });

function answer(cmd: string, a: Record<string, never>): unknown {
  switch (cmd) {
    case "boot": return { sites, settings, home: "C:\\Users\\ana\\Downloads", old_home: null, drives: ["C:\\", "D:\\"], connected: [], filezilla: true, pending: location.hash === "#cola" ? { a: 12, h: 3 } : {} };
    case "update_check": return { available: location.hash === "#nueva", version: "0.4.0", notes: "## Novedades\n\n- **Algo nuevo.**" };
    case "probe": return { a: true, b: false, c: true, d: false, e: false, f: true, g: true, h: true, i: false };
    case "connect":
      if (a.id === "f" && !a.password) throw { kind: "login", message: "Usuario o contraseña incorrectos." };
      if (a.id === "g") throw { kind: "trust", message: "", trust: { host: "192.168.0.31:22", kind: "ssh", fingerprint: "SHA256:u9Zx1mVbQ0r7mTfNq2yKJc4s8E6dLwHpA3gRkXoYtBc", previous: null, reason: "Es la primera vez que te conectás a este equipo." } };
      ["Conectado a 192.168.0.21:2121", "Sesión abierta"].forEach(text => emit("log", { site: a.id, kind: "i", text }));
      emit("log", { site: a.id, kind: ">", text: "MLSD" }); emit("log", { site: a.id, kind: "<", text: "226 Transfer complete." });
      return { path: "/", home: "/", entries: REMOTE, host: sites.find(x => x.id === a.id)?.host ?? (a.quick as Site | null)?.host };
    case "remote": return (a.op as { op: string }).op === "list" ? ((a.op as { path: string }).path === "/data" ? Array.from({ length: 5000 }, (_, i) => f(`archivo ${i}.bin`, i * 1000)) : (a.op as { path: string }).path.startsWith("/volumen1/Juegos") ? NAS : REMOTE) : [];
    case "ls": return { entries: LOCAL, hidden: [], parent: "C:\\Users\\ana" };
    case "space": return (a.local as boolean) ? { free: 212e9, total: 1e12 } : sites.find(x => x.id === a.id)?.protocol === "sftp" ? { free: 1.9e12, total: 7.9e12 } : null;
    case "sizes": {
      const names = a.names as string[];
      names.forEach((n, i) => { const size = 2.1e8 * (n.length + 1) ** 2.4; [0.4, 1].forEach((k, j) => setTimeout(() => emit("sizes", { site: a.id, local: a.local, scan: a.scan, sizes: { [n]: { size: size * k, done: k === 1, partial: n === "system" } } }), 60 + i * 120 + j * 80)); });
      return null;
    }
    case "enqueue": case "relay": emit("queue", snapshot(true)); return 1;
    case "queue": emit("queue", snapshot(false)); return null;
    case "queue_now": return snapshot();
    case "name_of": return (a.host as string) === "192.168.0.50" ? "raspberrypi.local" : null;
    case "settings_save": return null;
    case "site_save": { const x = a.site as Site; const id = x.id || String(Date.now()); sites = [...sites.filter(y => y.id !== id), { ...x, id }]; return { id, sites }; }
    case "site_delete": sites = sites.filter(x => x.id !== a.id); return { sites };
    case "import_scan": return [{ ...s("x", "Servidor de juegos", "server", "juegos.ejemplo.com", { user: "ana" }), has_password: true, locked: false, already: false }, { ...s("y", "PS4 vieja", "ps4", "192.168.0.22"), has_password: false, locked: false, already: true }];
    default: return null;
  }
}
window.ipc = {
  postMessage(raw) {
    if (raw.startsWith("win:")) return;
    const { id, cmd, args } = JSON.parse(raw);
    if (cmd === "erase") {
      const e = { id: args.task, site: args.id, paths: args.paths.map((p: { path: string }) => p.path), found: 5000 };
      for (let i = 1; i <= 30; i++) setTimeout(() => emit("erase", { ...e, counted: i > 4, gone: i > 4 ? (i - 4) * 190 : 0, over: i === 30 }), i * 300);
      return void setTimeout(() => window.__lapiReply?.({ id, ok: true, data: { found: 5000, gone: 5000, failed: 0, cancelled: false, error: null } }), 9100);
    }
    if (cmd === "sizes") return void (answer(cmd, args), setTimeout(() => window.__lapiReply?.({ id, ok: true }), 1500));
    setTimeout(() => { try { window.__lapiReply?.({ id, ok: true, data: answer(cmd, args) }); } catch (e) { window.__lapiReply?.({ id, ok: false, error: e as never }); } }, cmd === "connect" ? 400 : 30);
  },
};
