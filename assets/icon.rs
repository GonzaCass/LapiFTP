/// Icono 16x16 estilo retrobit: una carpeta con flechas de subida y bajada.
pub const GRID: [&str; 16] = [
    "..bbbbbbbbbbbb..",
    ".b............b.",
    "b....g....p....b",
    "b...gGg...P....b",
    "b..gGGGg..P..s.b",
    "b....G....P....b",
    "b....G..pPPPp..b",
    "b....G...pPp...b",
    "b....g....p....b",
    "b..yyyy........b",
    "b..yYYYyyyyyy..b",
    "b..yYYYYYYYYy..b",
    "b..yYYYYYYYYy..b",
    "b..yyyyyyyyyy..b",
    ".b............b.",
    "..bbbbbbbbbbbb..",
];

fn color(c: u8) -> [u8; 4] {
    match c {
        b'b' => [139, 92, 246, 255],
        b'g' => [16, 185, 129, 255],
        b'G' => [110, 231, 183, 255],
        b'p' => [219, 39, 119, 255],
        b'P' => [244, 114, 182, 255],
        b'y' => [217, 119, 6, 255],
        b'Y' => [253, 224, 71, 255],
        b's' => [255, 255, 255, 255],
        _ => [12, 11, 22, 255],
    }
}

pub fn rgba(scale: usize) -> (Vec<u8>, u32, u32) {
    let size = 16 * scale;
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (gx, gy) = (x / scale, y / scale);
            let (dx, dy) = (gx.min(15 - gx), gy.min(15 - gy));
            out.extend(if dx + dy < 2 { [0; 4] } else { color(GRID[gy].as_bytes()[gx]) });
        }
    }
    (out, size as u32, size as u32)
}
