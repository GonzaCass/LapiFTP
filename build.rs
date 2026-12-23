#[path = "assets/icon.rs"]
mod icon;

/// Arma el .ico con varios tamaños a partir del dibujo de 16x16.
fn ico() -> Vec<u8> {
    let images: Vec<(usize, Vec<u8>)> = [1, 2, 3, 4, 8].iter().map(|&scale| {
        let (rgba, w, _) = icon::rgba(scale);
        let w = w as usize;
        let mut d = vec![];
        for v in [40u32, w as u32, w as u32 * 2] { d.extend(v.to_le_bytes()); }
        d.extend([1, 0, 32, 0]);
        d.extend([0; 24]);
        for row in rgba.chunks(w * 4).rev() { for p in row.chunks(4) { d.extend([p[2], p[1], p[0], p[3]]); } }
        d.extend(vec![0; w.div_ceil(32) * 4 * w]);
        (w, d)
    }).collect();
    let mut out = vec![0, 0, 1, 0, images.len() as u8, 0];
    let mut at = 6 + 16 * images.len();
    for (w, d) in &images {
        out.extend([*w as u8, *w as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((d.len() as u32).to_le_bytes());
        out.extend((at as u32).to_le_bytes());
        at += d.len();
    }
    for (_, d) in images { out.extend(d); }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.rs");
    let data = ico();
    if std::fs::read("assets/icon.ico").ok().as_deref() != Some(&data) { std::fs::write("assets/icon.ico", data).unwrap(); }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico").set("ProductName", "LapiFTP").set("FileDescription", "LapiFTP");
    res.compile().unwrap();
}
