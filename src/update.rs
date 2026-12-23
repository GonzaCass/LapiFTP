//! Actualización desde GitHub Releases.
use crate::model::{Fail, Res};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};

const REPO: &str = "GonzaCass/LapiFTP";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
pub struct Info { pub available: bool, pub version: String, pub notes: String }

struct Asset { url: String, size: u64, sha256: String }

fn number(v: &str) -> Option<(u32, u32, u32)> {
    let mut p = v.trim().trim_start_matches(['v', 'V']).split('.').map(|n| n.parse().ok());
    Some((p.next()??, p.next()??, p.next()??))
}

fn curl(args: &[&str]) -> Res<Vec<u8>> {
    let out = Command::new("curl.exe").args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "-A", concat!("LapiFTP/", env!("CARGO_PKG_VERSION"))]).args(args)
        .creation_flags(NO_WINDOW).output().map_err(|_| Fail::from("No se pudo consultar GitHub."))?;
    if out.status.success() { Ok(out.stdout) } else { Err("No se pudo consultar GitHub. Revisá tu conexión.".into()) }
}

fn latest() -> Res<Value> {
    let raw = curl(&["--max-time", "15", "-H", "Accept: application/vnd.github+json", &format!("https://api.github.com/repos/{REPO}/releases/latest")])?;
    serde_json::from_slice(&raw).map_err(|_| "GitHub respondió algo inesperado.".into())
}

/// El archivo que corresponde: instalador si la app está instalada, o el portable.
fn asset(release: &Value, installed: bool) -> Option<Asset> {
    let base = format!("https://github.com/{REPO}/releases/download/");
    release["assets"].as_array()?.iter().find_map(|a| {
        let name = a["name"].as_str()?.to_lowercase();
        let url = a["browser_download_url"].as_str()?;
        if !name.ends_with(".exe") || name.contains("setup") != installed || !url.starts_with(&base) { return None; }
        let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        Some(Asset { url: url.into(), size: a["size"].as_u64()?, sha256 })
    })
}

fn newer(release: &Value) -> bool { matches!((number(release["tag_name"].as_str().unwrap_or("")), number(VERSION)), (Some(a), Some(b)) if a > b) }

fn me() -> Res<PathBuf> { std::env::current_exe().map_err(|_| "No se pudo ubicar el programa.".into()) }
fn is_installed(exe: &Path) -> bool { exe.with_file_name("unins000.exe").exists() }

pub fn check() -> Res<Info> {
    let r = latest()?;
    let available = newer(&r) && asset(&r, is_installed(&me()?)).is_some();
    Ok(Info { available, version: r["tag_name"].as_str().unwrap_or("").trim_start_matches('v').into(), notes: r["body"].as_str().unwrap_or("").into() })
}

fn verify(data: &[u8], a: &Asset) -> Res<()> {
    let sum: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    if data.len() as u64 != a.size || sum != a.sha256 || !data.starts_with(b"MZ") { return Err("La descarga llegó dañada y no se instaló. Probá de nuevo.".into()); }
    Ok(())
}

/// Un programa en uso no se puede pisar, pero sí renombrar.
fn swap(exe: &Path, data: &[u8]) -> Res<()> {
    let (new, old) = (exe.with_extension("nuevo.exe"), exe.with_extension("anterior.exe"));
    let denied = |_| Fail::from("No se pudo escribir en la carpeta del programa. Bajá la versión nueva desde GitHub.");
    let _ = std::fs::remove_file(&old);
    std::fs::write(&new, data).map_err(denied)?;
    std::fs::rename(exe, &old).map_err(denied)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(denied(e));
    }
    Ok(())
}

/// Baja, comprueba e instala. Después hay que cerrar esta ventana: la versión nueva se abre sola.
pub fn install() -> Res<()> {
    let r = latest()?;
    if !newer(&r) { return Err("Ya tenés la última versión.".into()); }
    let exe = me()?;
    let installed = is_installed(&exe);
    let a = asset(&r, installed).ok_or("La versión nueva todavía no tiene el archivo para descargar.")?;
    let data = curl(&["--max-time", "300", &a.url])?;
    verify(&data, &a)?;
    if installed {
        let setup = std::env::temp_dir().join(format!("LapiFTP-Setup-{}.exe", std::process::id()));
        std::fs::write(&setup, &data)?;
        Command::new(&setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn().map_err(|_| "No se pudo abrir el instalador.")?;
    } else {
        swap(&exe, &data)?;
        Command::new(&exe).spawn().map_err(|_| "Se actualizó, pero no se pudo abrir. Abrila de nuevo.")?;
    }
    Ok(())
}

pub fn page() -> Res<()> {
    Command::new("explorer.exe").arg(format!("https://github.com/{REPO}/releases/latest")).spawn().map_err(|_| "No se pudo abrir el navegador.")?;
    Ok(())
}

/// Borra la versión anterior que dejó una actualización.
pub fn clean() {
    if let Ok(exe) = me() {
        let old = exe.with_extension("anterior.exe");
        if old.exists() { std::thread::spawn(move || for _ in 0..20 { if std::fs::remove_file(&old).is_ok() { break; } std::thread::sleep(std::time::Duration::from_millis(500)); }); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn picks_the_right_file() {
        let a = |n: &str, u: &str| json!({ "name": n, "size": 3, "digest": "sha256:AB", "browser_download_url": format!("{u}{n}") });
        let ok = "https://github.com/GonzaCass/LapiFTP/releases/download/v9.0.0/";
        let r = json!({ "tag_name": "v9.0.0", "assets": [a("LapiFTP-Setup-9.0.0.exe", ok), a("LapiFTP-9.0.0-portable-windows-x64.exe", ok)] });
        assert!(newer(&r));
        assert!(asset(&r, false).unwrap().url.contains("portable"));
        assert!(asset(&r, true).unwrap().url.contains("Setup"));
        assert!(asset(&json!({ "assets": [a("LapiFTP.exe", "https://otro.com/")] }), false).is_none());
        assert!(!newer(&json!({ "tag_name": concat!("v", env!("CARGO_PKG_VERSION")) })));
        assert!(!newer(&json!({ "tag_name": "rara" })));
    }
    #[test]
    fn verifies_and_swaps() {
        let sum: String = Sha256::digest(b"MZnuevo").iter().map(|b| format!("{b:02x}")).collect();
        let a = Asset { url: String::new(), size: 7, sha256: sum };
        assert!(verify(b"MZnuevo", &a).is_ok());
        assert!(verify(b"MZnuevx", &a).is_err());
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("LapiFTP.exe");
        std::fs::write(&exe, "viejo").unwrap();
        swap(&exe, b"MZnuevo").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZnuevo");
        assert_eq!(std::fs::read(d.path().join("LapiFTP.anterior.exe")).unwrap(), b"viejo");
    }
}
