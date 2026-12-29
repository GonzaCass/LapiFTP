//! Archivos de esta PC.
use crate::{app::modified, model::{safe_name, Entry, Res, Space}};
use std::{os::windows::{fs::MetadataExt, process::CommandExt}, path::{Path, PathBuf}, process::Command};

const HIDDEN: u32 = 0x2 | 0x4;

pub fn list(path: &str) -> Res<(Vec<Entry>, Vec<String>)> {
    let mut out = vec![];
    let mut hidden = vec![];
    for e in std::fs::read_dir(path)?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if m.file_attributes() & HIDDEN != 0 { hidden.push(name.clone()); }
        let link = m.file_type().is_symlink();
        let dir = if link { std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()) } else { m.is_dir() };
        out.push(Entry { name, dir, link, size: if dir { 0 } else { m.len() }, mtime: modified(&m), perm: None });
    }
    Ok((out, hidden))
}

pub fn drives() -> Vec<String> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8).filter(|i| mask >> i & 1 == 1).map(|i| format!("{}:\\", (b'A' + i) as char)).collect()
}

pub fn space(path: &str) -> Option<Space> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = Path::new(path).as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } != 0;
    (ok && total > 0).then_some(Space { free, total: Some(total) })
}

fn user() -> PathBuf { PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_else(|| "C:\\".into())) }

/// La carpeta Descargas que usa Windows, aunque se la haya movido a otro disco.
fn downloads() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath}};
    let mut text = std::ptr::null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut text) == 0;
        let path = ok.then(|| {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, len)))
        });
        CoTaskMemFree(text as _);
        path.filter(|p| p.is_dir())
    }
}

pub fn home() -> PathBuf {
    downloads().unwrap_or_else(|| { let down = user().join("Downloads"); if down.is_dir() { down } else { user() } })
}
/// La carpeta en la que abrían las versiones anteriores, si no era la que usa Windows.
pub fn old_home() -> Option<PathBuf> {
    let old = user().join("Downloads");
    (old.to_string_lossy().to_lowercase() != home().to_string_lossy().to_lowercase()).then_some(old)
}

pub fn parent(path: &str) -> Option<String> { Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()) }

fn check_name(name: &str) -> Res<()> {
    if name.is_empty() || safe_name(name) != name { return Err("Ese nombre no se puede usar en Windows.".into()); }
    Ok(())
}
pub fn mkdir(dir: &str, name: &str) -> Res<()> { check_name(name)?; Ok(std::fs::create_dir(Path::new(dir).join(name))?) }
pub fn rename(path: &str, name: &str) -> Res<()> {
    check_name(name)?;
    let from = Path::new(path);
    let to = from.with_file_name(name);
    let same = from.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name.to_lowercase());
    if !same && to.exists() { return Err("Ya existe algo con ese nombre.".into()); }
    Ok(std::fs::rename(from, to)?)
}
/// Lleva archivos o carpetas a otra carpeta. Entre discos distintos los copia Windows, con su ventana de avance.
pub fn relocate(paths: &[String], dir: &str) -> Res<()> {
    let to = Path::new(dir);
    if !to.is_dir() { return Err("Esa carpeta ya no existe.".into()); }
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let mut list = vec![];
    for p in paths {
        let from = Path::new(p);
        let Some(name) = from.file_name() else { return Err("No se puede mover un disco entero.".into()) };
        if lower(to).starts_with(lower(from)) { return Err("No se puede mover una carpeta adentro de sí misma.".into()); }
        if to.join(name).symlink_metadata().is_ok() { return Err(format!("En esa carpeta ya hay algo que se llama «{}».", name.to_string_lossy()).into()); }
        list.push((from, to.join(name)));
    }
    let disk = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
    for (from, target) in list {
        if disk(from) == disk(to) { std::fs::rename(from, target)?; } else { shell_move(from, to)?; }
    }
    Ok(())
}
fn shell_move(from: &Path, dir: &Path) -> Res<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED}, UI::Shell::{SHFileOperationW, FO_MOVE, SHFILEOPSTRUCTW}};
    // Las listas de esta función terminan con dos ceros.
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0, 0]).collect::<Vec<u16>>();
    let (a, b) = (wide(from), wide(dir));
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_MOVE;
    op.pFrom = a.as_ptr();
    op.pTo = b.as_ptr();
    let code = unsafe {
        let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let code = SHFileOperationW(&mut op);
        if com { CoUninitialize(); }
        code
    };
    let stopped = op.fAnyOperationsAborted != 0;
    if stopped { return Err("Se canceló. Puede haber quedado una parte en cada carpeta.".into()); }
    if code != 0 { return Err("Windows no pudo moverlo. ¿Hay algún archivo abierto?".into()); }
    Ok(())
}
pub fn trash(paths: &[String]) -> Res<()> { trash::delete_all(paths).map_err(|_| "No se pudo mandar a la papelera. ¿Hay algún archivo abierto?".into()) }

pub fn reveal(path: &str) -> Res<()> {
    let mut p = Path::new(path);
    // Si todavía se está copiando o ya se borró, se abre su carpeta.
    if !p.exists() { p = p.parent().filter(|d| d.is_dir()).ok_or("Esa carpeta ya no existe.")?; }
    let mut c = Command::new("explorer.exe");
    if p.is_dir() { c.arg(p); } else { c.raw_arg(format!("/select,\"{}\"", p.display())); }
    c.spawn()?;
    Ok(())
}

/// Programas y accesos que Windows ejecuta al abrirlos.
const RUNS: [&str; 24] = ["exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "reg", "lnk", "url", "jar", "cpl", "msc", "chm"];
fn runs(path: &Path) -> bool { path.extension().is_some_and(|e| RUNS.contains(&e.to_string_lossy().trim().to_lowercase().as_str())) }
/// Abre un archivo con su programa de siempre. Lo que se ejecuta se muestra en su carpeta: puede venir de otro equipo.
pub fn open(path: &str) -> Res<()> {
    let p = Path::new(path);
    if !p.is_file() { return Err("Ese archivo ya no está.".into()); }
    if runs(p) { return reveal(path); }
    Command::new("explorer.exe").arg(p).spawn()?;
    Ok(())
}

/// Abre para editar siempre con un editor de texto: nunca ejecuta lo que vino del servidor.
pub fn edit(path: &Path, editor: &str) -> Res<()> {
    let editor = if editor.trim().is_empty() { "notepad.exe" } else { editor };
    Command::new(editor).arg(path).spawn().map_err(|_| "No se pudo abrir el editor. Revisalo en Ajustes.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_are_not_run() {
        for f in ["a.exe", "B.BAT", "c.tar.ps1", "d.lnk"] { assert!(runs(Path::new(f)), "{f}"); }
        for f in ["a.txt", "exe", "foto.jpg", "eboot.bin"] { assert!(!runs(Path::new(f)), "{f}"); }
    }
    #[test]
    fn relocate_checks_first() {
        let t = tempfile::tempdir().unwrap();
        let p = |s: &str| t.path().join(s).to_string_lossy().into_owned();
        for d in ["a/dentro", "b"] { std::fs::create_dir_all(p(d)).unwrap(); }
        for f in ["uno.txt", "dos.txt", "b/DOS.txt"] { std::fs::write(p(f), f).unwrap(); }
        assert!(relocate(&[p("a")], &p("a/dentro")).is_err());
        assert!(relocate(&[p("uno.txt"), p("dos.txt")], &p("b")).is_err());
        assert!(Path::new(&p("uno.txt")).exists(), "si uno choca no se mueve ninguno");
        relocate(&[p("uno.txt"), p("a")], &p("b")).unwrap();
        assert_eq!(std::fs::read_to_string(p("b/uno.txt")).unwrap(), "uno.txt");
        assert!(Path::new(&p("b/a/dentro")).is_dir() && !Path::new(&p("a")).exists());
        shell_move(Path::new(&p("b/a")), t.path()).unwrap();
        assert!(Path::new(&p("a/dentro")).is_dir() && !Path::new(&p("b/a")).exists());
    }
}
