//! Importa los servidores guardados en FileZilla.
use crate::model::{Protocol, Site};
use base64::{engine::general_purpose::STANDARD, Engine};
use quick_xml::{events::Event, Reader};
use std::path::PathBuf;

pub struct Found { pub site: Site, pub password: Option<String>, pub locked: bool }

pub fn files() -> Vec<PathBuf> {
    let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) else { return vec![] };
    ["sitemanager.xml", "recentservers.xml"].iter().map(|f| base.join("FileZilla").join(f)).filter(|p| p.is_file()).collect()
}

pub fn parse(xml: &str, group: &str) -> Vec<Found> {
    let mut r = Reader::from_str(xml);
    let mut out: Vec<Found> = vec![];
    let mut folders: Vec<String> = vec![];
    let mut tags: Vec<(String, String, String)> = vec![]; // etiqueta, texto, codificación
    let mut cur: Option<(Found, String)> = None;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let enc = e.try_get_attribute("encoding").ok().flatten().map(|a| String::from_utf8_lossy(&a.value).into_owned()).unwrap_or_default();
                match tag.as_str() {
                    "Server" => cur = Some((Found { site: Site { encoding: "auto".into(), auth: "password".into(), max_transfers: 2, ..Default::default() }, password: None, locked: false }, String::new())),
                    "Folder" => folders.push(String::new()),
                    _ => {}
                }
                tags.push((tag, String::new(), enc));
            }
            Ok(Event::Text(t)) => {
                let Ok(text) = t.unescape() else { continue };
                if let Some(top) = tags.last_mut() {
                    top.1.push_str(&text);
                    // El nombre de la carpeta es texto suelto, antes de sus servidores.
                    if top.0 == "Folder" && !text.trim().is_empty() { if let Some(f) = folders.last_mut() { if f.is_empty() { *f = text.trim().into(); } } }
                    if top.0 == "Server" { if let Some((_, loose)) = &mut cur { loose.push_str(text.trim()); } }
                }
            }
            Ok(Event::End(_)) => {
                let Some((tag, text, enc)) = tags.pop() else { break };
                let text = text.trim().to_string();
                match tag.as_str() {
                    "Folder" => { folders.pop(); }
                    "Server" => if let Some((mut f, loose)) = cur.take() {
                        let s = &mut f.site;
                        if s.host.is_empty() { continue; }
                        if s.name.is_empty() { s.name = if loose.is_empty() { s.host.clone() } else { loose }; }
                        if s.port == 0 { s.port = match s.protocol { Protocol::Sftp => 22, Protocol::Ftps => 990, _ => 21 }; }
                        s.group = folders.last().filter(|g| !g.is_empty()).cloned().unwrap_or_else(|| group.into());
                        s.kind = guess(&s.name, &s.host, s.port).into();
                        if s.auth == "anonymous" || s.auth == "ask" { f.password = None; }
                        out.push(f);
                    },
                    _ => if let Some((f, _)) = &mut cur {
                        let s = &mut f.site;
                        match tag.as_str() {
                            "Host" => s.host = text,
                            "Port" => s.port = text.parse().unwrap_or(0),
                            "User" => s.user = text,
                            "Name" => s.name = text,
                            "Comments" => s.notes = text,
                            "LocalDir" => s.local_dir = text,
                            "RemoteDir" => s.remote_dir = remote_dir(&text).unwrap_or_default(),
                            "Keyfile" => s.key_path = text,
                            "PasvMode" => s.active_mode = text == "MODE_ACTIVE",
                            "EncodingType" => s.encoding = if text == "UTF-8" { "utf8" } else { "auto" }.into(),
                            "Protocol" => s.protocol = match text.as_str() { "1" => Protocol::Sftp, "3" => Protocol::Ftps, "4" => Protocol::Ftpes, "6" => Protocol::Ftp, _ => Protocol::Auto },
                            "Logontype" => s.auth = match text.as_str() { "0" => "anonymous", "2" | "3" => "ask", "5" => "key", _ => "password" }.into(),
                            "Pass" => match enc.as_str() {
                                "base64" => f.password = STANDARD.decode(&text).ok().and_then(|b| String::from_utf8(b).ok()).filter(|p| !p.is_empty()),
                                "crypt" => f.locked = true,
                                _ => f.password = (!text.is_empty()).then_some(text),
                            },
                            _ => {}
                        }
                    },
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// `1 0 4 home 7 usuario` → `/home/usuario`
fn remote_dir(s: &str) -> Option<String> {
    let rest = s.strip_prefix("1 ")?;
    let (prefix, mut rest) = rest.split_once(' ')?;
    if prefix != "0" { return None; }
    let mut out = String::new();
    while !rest.is_empty() {
        let (n, tail) = rest.split_once(' ')?;
        let n: usize = n.parse().ok()?;
        let end = tail.char_indices().nth(n).map(|(i, _)| i).unwrap_or(tail.len());
        out.push('/');
        out.push_str(&tail[..end]);
        rest = tail[end..].trim_start_matches(' ');
    }
    (!out.is_empty()).then_some(out)
}

/// Adivina el dibujo por el nombre y el puerto.
pub fn guess(name: &str, host: &str, port: u16) -> &'static str {
    let t = format!("{name} {host}").to_lowercase();
    const WORDS: [(&str, &str); 45] = [
        ("ps5", "ps5"), ("playstation 5", "ps5"), ("ps4", "ps4"), ("ps3", "ps3"), ("ps2", "ps2"), ("vita", "vita"), ("psp", "psp"),
        ("xbox 360", "xbox360"), ("x360", "xbox360"), ("xbox", "xbox"), ("wii u", "wiiu"), ("wiiu", "wiiu"), ("wii", "wii"), ("switch", "switch"), ("3ds", "3ds"),
        ("steamdeck", "deck"), ("steam deck", "deck"), ("steamos", "deck"), ("deck", "deck"), ("playstation5", "ps5"), ("playstation 4", "ps4"), ("playstation4", "ps4"), ("playstation 3", "ps3"), ("raspberry", "raspberry"), ("raspi", "raspberry"), ("rpi", "raspberry"), ("pihole", "raspberry"),
        ("nas", "nas"), ("synology", "nas"), ("qnap", "nas"), ("truenas", "nas"), ("router", "router"), ("openwrt", "router"), ("mikrotik", "router"),
        ("android", "phone"), ("celular", "phone"), ("telefono", "phone"), ("tablet", "tablet"), ("tv", "tv"), ("laptop", "laptop"), ("notebook", "laptop"),
        ("impresora", "printer3d"), ("octoprint", "printer3d"), ("server", "server"), ("vps", "cloud"),
    ];
    if let Some((_, k)) = WORDS.iter().find(|(w, _)| t.split(|c: char| !c.is_alphanumeric() && c != ' ').any(|p| p.split(' ').any(|x| x.starts_with(w)) || (w.contains(' ') && p.contains(w)))) { return k; }
    match port {
        1337 => "ps5",
        5000 | 5001 => "switch",
        _ if host.parse::<std::net::IpAddr>().is_ok() => "server",
        _ => "web",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn site_manager() {
        let v = parse(r#"<?xml version="1.0"?><FileZilla3 version="3.72.1" platform="windows"><Servers>
<Folder expanded="1">Consolas&#xA;<Server><Host>192.168.0.9</Host><Port>2121</Port><Protocol>6</Protocol><Type>0</Type><Logontype>0</Logontype><Name>Mi PS4</Name><RemoteDir>1 0 4 data 6 mis co</RemoteDir></Server></Folder>
<Server><Host>x.com</Host><Port>22</Port><Protocol>1</Protocol><User>ana</User><Pass encoding="base64">w7FhbmTDug==</Pass><Logontype>1</Logontype><Name>A &amp; B</Name></Server>
<Server><Host>y.com</Host><Protocol>4</Protocol><Pass encoding="crypt" pubkey="z">AAAA</Pass><Logontype>1</Logontype>Viejo</Server>
</Servers></FileZilla3>"#, "FileZilla");
        assert_eq!(v.len(), 3);
        let s = &v[0].site;
        assert_eq!((s.name.as_str(), s.group.as_str(), s.kind.as_str(), s.auth.as_str(), s.remote_dir.as_str(), s.protocol), ("Mi PS4", "Consolas", "ps4", "anonymous", "/data/mis co", Protocol::Ftp));
        assert_eq!((v[1].site.name.as_str(), v[1].password.as_deref(), v[1].site.group.as_str()), ("A & B", Some("ñandú"), "FileZilla"));
        assert!(v[2].locked && v[2].password.is_none() && v[2].site.name == "Viejo" && v[2].site.port == 21);
    }
    #[test]
    fn guesses() {
        assert_eq!(guess("Xbox 360 living", "10.0.0.2", 21), "xbox360");
        assert_eq!(guess("consola", "10.0.0.2", 5000), "switch");
        for n in ["steamdeck", "Steam Deck", "steam-deck", "SteamDeck de Lapi"] { assert_eq!(guess(n, "10.0.0.2", 22), "deck", "{n}"); }
        assert_eq!(guess("casa", "10.0.0.2", 21), "server");
        assert_eq!(guess("canasta", "ejemplo.com", 21), "web");
        assert_eq!(guess("nas", "10.0.0.2", 21), "nas");
    }
}
