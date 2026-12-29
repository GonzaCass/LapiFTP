import { useEffect, useState, type ReactNode } from "react";
import { cn } from "./kit/lib";

export type MenuItem = { label: string; icon: ReactNode; run: () => void; danger?: boolean; key?: string } | "-";

/** Menú de clic derecho: `show` lo abre donde está el mouse y `view` lo dibuja. */
export function useMenu() {
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    addEventListener("pointerdown", close); addEventListener("blur", close); addEventListener("resize", close); addEventListener("keydown", esc);
    return () => { removeEventListener("pointerdown", close); removeEventListener("blur", close); removeEventListener("resize", close); removeEventListener("keydown", esc); };
  }, [menu]);
  const show = (ev: { clientX: number; clientY: number; preventDefault?: () => void }, items: MenuItem[]) => {
    ev.preventDefault?.();
    const height = items.reduce((h, i) => h + (i === "-" ? 9 : 32), 10);
    setMenu({ x: Math.max(8, Math.min(ev.clientX, innerWidth - 268)), y: Math.max(8, Math.min(ev.clientY, innerHeight - height - 8)), items });
  };
  const view = menu && (
    <div role="menu" style={{ left: menu.x, top: menu.y }} onPointerDown={e => e.stopPropagation()} className="fixed z-50 max-h-[calc(100vh-16px)] w-65 overflow-y-auto origin-top-left animate-pop rounded-xl border border-line-strong bg-raised p-1 shadow-2xl">
      {menu.items.map((m, i) => (m === "-" ? <hr key={i} className="my-1" /> : (
        <button key={m.label} type="button" role="menuitem" onClick={() => { setMenu(null); m.run(); }} className={cn("flex h-8 w-full items-center gap-2.5 rounded-lg px-2.5 text-left text-[13px] hover:bg-hover [&>svg]:size-4 [&>svg]:shrink-0 [&>svg]:text-muted", m.danger && "text-bad [&>svg]:text-bad")}>{m.icon}<span className="min-w-0 flex-1 truncate" title={m.label.length > 28 ? m.label : undefined}>{m.label}</span>{m.key && <kbd className="font-sans text-[11.5px] text-subtle">{m.key}</kbd>}</button>
      )))}
    </div>
  );
  return { show, view };
}
