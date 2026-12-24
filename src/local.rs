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
pub fn trash(paths: &[String]) -> Res<()> { trash::delete_all(paths).map_err(|_| "No se pudo mandar a la papelera. ¿Hay algún archivo abierto?".into()) }

pub fn reveal(path: &str) -> Res<()> {
    let p = Path::new(path);
    if !p.exists() { return Err("Ya no existe.".into()); }
    let mut c = Command::new("explorer.exe");
    if p.is_dir() { c.arg(p); } else { c.raw_arg(format!("/select,\"{}\"", p.display())); }
    c.spawn()?;
    Ok(())
}

/// Abre para editar siempre con un editor de texto: nunca ejecuta lo que vino del servidor.
pub fn edit(path: &Path, editor: &str) -> Res<()> {
    let editor = if editor.trim().is_empty() { "notepad.exe" } else { editor };
    Command::new(editor).arg(path).spawn().map_err(|_| "No se pudo abrir el editor. Revisalo en Ajustes.")?;
    Ok(())
}
