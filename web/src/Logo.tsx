// El mismo dibujo que assets/icon.rs.
const GRID = [
  "..bbbbbbbbbbbb..", ".b............b.", "b....g....p....b", "b...gGg...P....b", "b..gGGGg..P..s.b", "b....G....P....b", "b....G..pPPPp..b", "b....G...pPp...b",
  "b....g....p....b", "b..yyyy........b", "b..yYYYyyyyyy..b", "b..yYYYYYYYYy..b", "b..yYYYYYYYYy..b", "b..yyyyyyyyyy..b", ".b............b.", "..bbbbbbbbbbbb..",
];
const COLORS: Record<string, string> = { b: "#8b5cf6", g: "#10b981", G: "#6ee7b7", p: "#db2777", P: "#f472b6", y: "#d97706", Y: "#fde047", s: "#fff" };
export const Logo = ({ className }: { className?: string }) => (
  <svg viewBox="0 0 16 16" shapeRendering="crispEdges" className={className} aria-hidden>
    <path d="M2 0h12v1h1v1h1v12h-1v1h-1v1H2v-1H1v-1H0V2h1V1h1z" fill="#0c0b16" />
    {GRID.flatMap((row, y) => [...row].map((c, x) => COLORS[c] && <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" fill={COLORS[c]} />))}
  </svg>
);
