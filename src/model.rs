//! Tipos que comparten el motor y la interfaz.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub enum Fail {
    Msg(String),
    /// Se cortó la conexión: conviene reconectar y reintentar.
    Lost(String),
    /// El servidor se identificó con una clave o certificado que el usuario todavía no aceptó.
    Trust(Trust),
    /// Falta la contraseña o el servidor la rechazó.
    Login(String),
}
pub type Res<T> = Result<T, Fail>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Trust {
    pub host: String,
    pub kind: String,
    pub fingerprint: String,
    /// Huella aceptada antes, si cambió.
    pub previous: Option<String>,
    pub reason: String,
}

impl Fail {
    pub fn text(&self) -> String {
        match self {
            Fail::Msg(m) | Fail::Lost(m) | Fail::Login(m) => m.clone(),
            Fail::Trust(t) => format!("Falta confirmar la identidad de {}", t.host),
        }
    }
    pub fn json(&self) -> Value {
        match self {
            Fail::Trust(t) => json!({ "message": self.text(), "kind": "trust", "trust": t }),
            Fail::Login(_) => json!({ "message": self.text(), "kind": "login" }),
            Fail::Lost(_) => json!({ "message": self.text(), "kind": "lost" }),
            Fail::Msg(_) => json!({ "message": self.text(), "kind": "error" }),
        }
    }
}
impl From<String> for Fail {
    fn from(m: String) -> Self { Fail::Msg(m) }
}
impl From<&str> for Fail {
    fn from(m: &str) -> Self { Fail::Msg(m.into()) }
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self { Fail::Msg(io_text(&e)) }
}

pub fn io_text(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => "No existe.".into(),
        PermissionDenied => "Windows no dio permiso para acceder.".into(),
        AlreadyExists => "Ya existe algo con ese nombre.".into(),
        ConnectionRefused => "El equipo rechazó la conexión: revisá el puerto y que el servidor esté encendido.".into(),
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => "Se cortó la conexión.".into(),
        TimedOut => "El equipo no respondió a tiempo.".into(),
        _ => match e.raw_os_error() {
            Some(11001 | 11004) => "No se encontró ese equipo: revisá la dirección.".into(),
            Some(10051 | 10065) => "No se puede llegar a ese equipo desde tu red.".into(),
            Some(112) => "No queda espacio en el disco.".into(),
            _ => e.to_string(),
        },
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// FTP con cifrado si el servidor lo ofrece.
    #[default]
    Auto,
    /// FTP sin cifrar.
    Ftp,
    /// FTP con TLS explícito obligatorio.
    Ftpes,
    /// FTP con TLS implícito.
    Ftps,
    Sftp,
}

fn two() -> usize { 2 }
fn auto() -> String { "auto".into() }
fn password() -> String { "password".into() }
fn pc() -> String { "pc".into() }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Site {
    pub id: String,
    pub name: String,
    /// Dibujo del dispositivo (ps5, switch, nas…).
    #[serde(default = "pc")]
    pub kind: String,
    /// Imagen propia como data URL; reemplaza al dibujo.
    pub image: Option<String>,
    pub color: String,
    pub group: String,
    pub protocol: Protocol,
    /// Dirección que escribiste, o la última IP conocida si se guardó por nombre.
    pub host: String,
    /// Nombre del equipo en la red. Si está, se usa para encontrar su IP actual.
    pub hostname: String,
    /// Elegiste guardarlo por IP aunque tenga nombre.
    pub keep_ip: bool,
    pub port: u16,
    pub user: String,
    /// password | ask | key | anonymous
    #[serde(default = "password")]
    pub auth: String,
    /// Cifrada con la cuenta de Windows (DPAPI). Nunca viaja a la interfaz.
    pub secret: Option<String>,
    pub key_path: String,
    pub local_dir: String,
    pub remote_dir: String,
    #[serde(default = "two")]
    pub max_transfers: usize,
    pub single_connection: bool,
    pub active_mode: bool,
    /// auto | utf8 | latin1
    #[serde(default = "auto")]
    pub encoding: String,
    pub legacy: bool,
    pub notes: String,
    pub favorite: bool,
    /// Carpetas favoritas del dispositivo.
    pub folders: Vec<String>,
    pub last_used: i64,
    #[serde(skip)]
    pub temporary: bool,
}

impl Site {
    pub fn view(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.remove("secret");
            o.insert("has_password".into(), json!(self.secret.is_some()));
            o.insert("temporary".into(), json!(self.temporary));
        }
        v
    }
    /// Con qué se recuerda su identidad: el nombre no cambia aunque cambie la IP.
    pub fn endpoint(&self) -> String { format!("{}:{}", if self.hostname.is_empty() { &self.host } else { &self.hostname }, self.port) }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub max_transfers: usize,
    /// KB/s, 0 = sin límite
    pub limit_down: u64,
    pub limit_up: u64,
    /// ask | overwrite | newer | resume | skip | rename
    pub conflict: String,
    pub show_hidden: bool,
    pub editor: String,
    pub edit_auto_upload: bool,
    pub check_online: bool,
    pub local_dir: String,
    /// Calcular solo cuánto ocupa cada carpeta a la vista.
    pub folder_sizes: bool,
    /// Carpetas favoritas de esta PC.
    pub folders: Vec<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "auto".into(), max_transfers: 4, limit_down: 0, limit_up: 0, conflict: "ask".into(), show_hidden: true,
            editor: String::new(), edit_auto_upload: true, check_online: true, local_dir: String::new(), folder_sizes: true, folders: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    #[serde(default)]
    pub link: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: Option<i64>,
    #[serde(default)]
    pub perm: Option<String>,
}

/// Espacio de un disco. Hay equipos que solo dicen cuánto queda libre.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Space { pub free: u64, pub total: Option<u64> }

/// Une una carpeta remota y un nombre.
pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "/" { format!("/{name}") } else { format!("{}/{name}", dir.trim_end_matches('/')) }
}
pub fn split(path: &str) -> (&str, &str) {
    let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
    match path.rfind('/') {
        Some(0) => ("/", &path[1..]),
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    }
}

/// Nombre seguro para guardar en Windows: el servidor no puede elegir otra carpeta ni un dispositivo reservado.
pub fn safe_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    while out.ends_with(['.', ' ']) { out.pop(); }
    if out.is_empty() { return "_".into(); }
    let stem = out.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n != "0" && n.chars().all(|c| c.is_ascii_digit()));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") { out.insert(0, '_'); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_from_the_server_cannot_escape() {
        assert_eq!(safe_name(".."), "_");
        assert_eq!(safe_name("..\\..\\x.exe"), ".._.._x.exe");
        assert_eq!(safe_name("C:\\a"), "C__a");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("COM1"), "_COM1");
        assert_eq!(safe_name("comida.txt"), "comida.txt");
        assert_eq!(safe_name("fin. "), "fin");
    }
    #[test]
    fn paths() {
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/a/", "b"), "/a/b");
        assert_eq!(split("/a/b"), ("/a", "b"));
        assert_eq!(split("/a"), ("/", "a"));
    }
}
