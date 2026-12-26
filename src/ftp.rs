//! Cliente FTP/FTPS propio: tolera las rarezas de consolas, cámaras y equipos viejos.
use crate::{
    listing,
    model::{split, Entry, Fail, Protocol, Res, Site, Space},
    net::{lost, tcp, Io, Meter, Tls, WAIT},
};
use std::{net::{IpAddr, SocketAddr}, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

pub type Log = Arc<dyn Fn(char, &str) + Send + Sync>;
const STALL: Duration = Duration::from_secs(45);
const BLOCK: usize = 128 * 1024;

pub struct Ftp {
    io: Io,
    buf: Vec<u8>,
    tls: Option<Arc<Tls>>,
    protect: bool,
    peer: SocketAddr,
    local: IpAddr,
    active: bool,
    epsv_broken: bool,
    mlsd: bool,
    latin: bool,
    auto_encoding: bool,
    log: Log,
    /// El servidor tiene el comando AVBL (espacio libre).
    avbl: bool,
    /// Los comandos SIZE y MDTM no son obligatorios: muchas consolas no los tienen.
    size: bool,
    mdtm: bool,
    /// Pregunta opcional en curso: si el servidor dice que no, se anota esto en vez de un error.
    soft: Option<&'static str>,
    /// Lo libre que dijo el último listado, como «[ 120.5 GB free]» en las PS3 con webMAN.
    told: Option<u64>,
    pub quiet: bool,
    /// Una operación quedó a medias: la conexión ya no sirve.
    pub dirty: bool,
}

enum Data { Ready(TcpStream), Listen(TcpListener) }

impl Ftp {
    pub async fn connect(site: &Site, password: &str, trusted: Option<String>, log: Log) -> Res<(Self, String)> {
        let sock = tcp(&site.host, site.port).await?;
        let peer = sock.peer_addr().map_err(lost)?;
        let local = sock.local_addr().map_err(lost)?.ip();
        let tls = if site.protocol == Protocol::Ftp { None } else { Some(Arc::new(Tls::new(&site.host, &site.endpoint(), trusted)?)) };
        log('i', &format!("Conectado a {peer}"));
        let io = match (&tls, site.protocol) { (Some(t), Protocol::Ftps) => t.wrap(sock).await?, _ => Io::Plain(sock) };
        let mut c = Self {
            io, buf: vec![], tls: None, protect: false, peer, local, active: site.active_mode, epsv_broken: false, mlsd: false,
            latin: site.encoding == "latin1", auto_encoding: site.encoding == "auto", log, avbl: false, size: true, mdtm: true, soft: None, told: None, quiet: false, dirty: false,
        };
        let (code, text) = c.reply().await?;
        if code != 220 { return Err(Fail::Msg(format!("El servidor no aceptó la conexión: {}", last(&text)))); }
        match site.protocol {
            Protocol::Ftps => c.tls = tls,
            Protocol::Auto | Protocol::Ftpes => {
                let (code, text) = if site.protocol == Protocol::Auto { c.ask("AUTH TLS", "").await? } else { c.cmd("AUTH TLS").await? };
                if code == 234 {
                    if !c.buf.is_empty() { return Err("El servidor mandó datos antes de cifrar la conexión. Se cortó por seguridad.".into()); }
                    let t = tls.unwrap();
                    if let Io::Plain(s) = std::mem::replace(&mut c.io, Io::None) { c.io = t.wrap(s).await?; }
                    c.tls = Some(t);
                    (c.log)('i', "Conexión cifrada con TLS");
                } else if site.protocol == Protocol::Ftpes {
                    return Err(Fail::Msg(format!("El servidor no ofrece cifrado ({}). Si es un equipo de tu red, elegí FTP.", last(&text))));
                } else {
                    (c.log)('i', "El servidor no ofrece cifrado: la conexión va sin cifrar");
                }
            }
            _ => {}
        }
        let (user, password) = if site.auth == "anonymous" || site.user.is_empty() { ("anonymous", if password.is_empty() { "lapiftp@" } else { password }) } else { (site.user.as_str(), password) };
        let (mut code, mut text) = c.cmd(&format!("USER {user}")).await?;
        if code == 331 { (code, text) = c.cmd(&format!("PASS {password}")).await?; }
        match code {
            200 | 202 | 230 | 232 => {}
            421 => return Err(Fail::Msg(format!("El servidor no acepta más conexiones: {}", last(&text)))),
            _ => return Err(Fail::Login(format!("Usuario o contraseña incorrectos ({}).", last(&text)))),
        }
        if c.tls.is_some() {
            c.cmd("PBSZ 0").await?;
            c.protect = c.cmd("PROT P").await?.0 == 200;
            if !c.protect { (c.log)('i', "El servidor no cifra los archivos, solo los comandos"); }
        }
        let (code, feat) = c.ask("FEAT", "El servidor no informa sus funciones: se usan las básicas").await?;
        if code == 211 {
            let feat = feat.to_ascii_uppercase();
            c.mlsd = feat.lines().any(|l| l.trim().starts_with("MLST") || l.trim() == "MLSD");
            c.avbl = feat.lines().any(|l| l.trim() == "AVBL" || l.trim().starts_with("AVBL "));
            if feat.contains("UTF8") && site.encoding != "latin1" { c.ask("OPTS UTF8 ON", "").await?; c.auto_encoding &= false; }
        }
        c.cmd("TYPE I").await?;
        let home = c.pwd().await.unwrap_or_else(|_| "/".into());
        Ok((c, home))
    }

    fn decode(&self, b: &[u8]) -> String {
        if self.latin { return b.iter().map(|&c| c as char).collect(); }
        match std::str::from_utf8(b) { Ok(s) => s.into(), Err(_) => b.iter().map(|&c| c as char).collect() }
    }

    async fn line(&mut self) -> Res<String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = self.buf.drain(..=i).collect();
                return Ok(self.decode(&raw).trim_end_matches(['\r', '\n']).to_string());
            }
            if self.buf.len() > 256 * 1024 { return Err(Fail::Lost("La respuesta del servidor no parece FTP.".into())); }
            let mut chunk = [0u8; 4096];
            let n = timeout(STALL, self.io.read(&mut chunk)).await.map_err(|_| Fail::Lost("El servidor dejó de responder.".into()))?.map_err(lost)?;
            if n == 0 { return Err(Fail::Lost("El servidor cerró la conexión.".into())); }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    async fn reply(&mut self) -> Res<(u16, String)> {
        let first = self.line().await?;
        let code: u16 = first.get(..3).and_then(|c| c.parse().ok()).filter(|c| (100..600).contains(c))
            .ok_or_else(|| Fail::Lost("La respuesta del servidor no parece FTP. Revisá el protocolo y el puerto.".into()))?;
        let soft = self.soft.filter(|_| code >= 500);
        match soft {
            _ if self.quiet => {}
            Some("") => {}
            Some(note) => (self.log)('i', note),
            None => (self.log)('<', &first),
        }
        let mut text = first.clone();
        if first.as_bytes().get(3) == Some(&b'-') {
            let end = format!("{code} ");
            loop {
                let l = self.line().await?;
                if !self.quiet && soft.is_none() { (self.log)('<', &l); }
                text.push('\n');
                text.push_str(&l);
                if l.starts_with(&end) || text.len() > 256 * 1024 { break; }
            }
        }
        if code == 421 { self.dirty = true; }
        Ok((code, text))
    }

    async fn send(&mut self, cmd: &str) -> Res<()> {
        if cmd.contains(['\r', '\n', '\0']) { return Err("El nombre tiene caracteres que FTP no permite.".into()); }
        if !self.quiet { (self.log)('>', if cmd.starts_with("PASS ") { "PASS ••••••" } else { cmd }); }
        let mut bytes: Vec<u8> = if self.latin && cmd.chars().all(|c| (c as u32) < 256) { cmd.chars().map(|c| c as u8).collect() } else { cmd.into() };
        bytes.extend_from_slice(b"\r\n");
        timeout(WAIT, async { self.io.write_all(&bytes).await?; self.io.flush().await }).await.map_err(|_| Fail::Lost("El servidor dejó de responder.".into()))?.map_err(lost)
    }

    async fn cmd(&mut self, cmd: &str) -> Res<(u16, String)> {
        let was = std::mem::replace(&mut self.dirty, true);
        self.send(cmd).await?;
        // Si se cancela mientras espera la respuesta, la conexión queda marcada como inservible.
        let mut r = self.reply().await?;
        // Algunos servidores repiten el saludo: no es la respuesta al comando.
        if r.0 == 220 { r = self.reply().await?; }
        self.dirty = was || r.0 == 421;
        Ok(r)
    }
    /// Pregunta algo que el servidor puede no saber: un «no» es normal y no se muestra como error.
    async fn ask(&mut self, cmd: &str, note: &'static str) -> Res<(u16, String)> {
        self.soft = Some(note);
        let r = self.cmd(cmd).await;
        self.soft = None;
        r
    }
    async fn ok(&mut self, cmd: &str) -> Res<String> {
        let (code, text) = self.cmd(cmd).await?;
        if (200..400).contains(&code) { Ok(text) } else { Err(refused(code, &text)) }
    }

    pub async fn pwd(&mut self) -> Res<String> {
        let t = self.ok("PWD").await?;
        let path = quoted(&t).unwrap_or_else(|| "/".into()).replace('\\', "/");
        Ok(if path.starts_with('/') { path } else { format!("/{path}") })
    }
    pub async fn noop(&mut self) -> Res<()> { self.ask("NOOP", "").await.map(|_| ()) }

    async fn data(&mut self, cmd: &str, offset: u64) -> Res<Io> {
        let pending = if self.active { self.listen().await? } else { Data::Ready(self.passive().await?) };
        if offset > 0 {
            let (code, _) = self.cmd(&format!("REST {offset}")).await?;
            if code != 350 { return Err("El servidor no permite continuar una transferencia cortada.".into()); }
        }
        let (code, text) = self.cmd(cmd).await?;
        if !(100..200).contains(&code) { return Err(refused(code, &text)); }
        // Desde acá, si algo se interrumpe la conexión queda inutilizable.
        self.dirty = true;
        let sock = match pending {
            Data::Ready(s) => s,
            Data::Listen(l) => loop {
                let (s, from) = timeout(WAIT, l.accept()).await.map_err(|_| Fail::Lost("El servidor no pudo conectarse a tu PC. Desactivá el modo activo.".into()))?.map_err(lost)?;
                if from.ip().to_canonical() == self.peer.ip().to_canonical() { break s; }
            },
        };
        match (&self.tls, self.protect) { (Some(t), true) => t.clone().wrap(sock).await, _ => Ok(Io::Plain(sock)) }
    }

    async fn passive(&mut self) -> Res<TcpStream> {
        if self.peer.is_ipv6() && !self.epsv_broken || self.peer.is_ipv6() && self.peer.ip().to_canonical().is_ipv6() {
            return self.epsv().await;
        }
        let (code, text) = self.cmd("PASV").await?;
        if code != 227 { return self.epsv().await; }
        let port = pasv_port(&text).ok_or("El servidor respondió mal al pedido de datos.")?;
        // Se usa siempre la IP de la conexión: la que anuncia el servidor suele estar mal detrás de un router y podría apuntar a otro equipo.
        tcp(&self.peer.ip().to_string(), port).await
    }
    async fn epsv(&mut self) -> Res<TcpStream> {
        let (code, text) = self.cmd("EPSV").await?;
        let port = (code == 229).then(|| text.rsplit_once('(').and_then(|(_, t)| t.trim_start_matches('|').split('|').next()?.parse().ok())).flatten();
        match port {
            Some(p) => tcp(&self.peer.ip().to_string(), p).await,
            None => { self.epsv_broken = true; Err("El servidor no aceptó el modo pasivo. Probá activar el modo activo.".into()) }
        }
    }
    async fn listen(&mut self) -> Res<Data> {
        let l = TcpListener::bind((self.local, 0)).await.map_err(lost)?;
        let port = l.local_addr().map_err(lost)?.port();
        match self.local.to_canonical() {
            IpAddr::V4(ip) => { let o = ip.octets(); self.ok(&format!("PORT {},{},{},{},{},{}", o[0], o[1], o[2], o[3], port >> 8, port & 255)).await? }
            IpAddr::V6(ip) => self.ok(&format!("EPRT |2|{ip}|{port}|")).await?,
        };
        Ok(Data::Listen(l))
    }

    async fn finish(&mut self) -> Res<()> {
        let (code, text) = self.reply().await?;
        if let Some(n) = told_free(&text) { self.told = Some(n); }
        self.dirty = code == 421;
        if (200..300).contains(&code) { Ok(()) } else { Err(refused(code, &text)) }
    }

    pub async fn list(&mut self, path: &str) -> Res<Vec<Entry>> {
        self.ok(&format!("CWD {path}")).await?;
        let mut raw = vec![];
        let mut mlsd = self.mlsd;
        let got = match self.data(if mlsd { "MLSD" } else { "LIST" }, 0).await {
            Err(Fail::Msg(_)) if mlsd => { self.mlsd = false; mlsd = false; self.data("LIST", 0).await }
            other => other,
        };
        let mut io = match got {
            Ok(io) => io,
            // Algunos servidores contestan un error cuando la carpeta está vacía.
            Err(Fail::Msg(m)) if m.to_ascii_lowercase().contains("no files") => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut chunk = vec![0; 32 * 1024];
        loop {
            let n = match timeout(STALL, io.read(&mut chunk)).await.map_err(|_| Fail::Lost("El listado se cortó.".into()))? {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => 0,
                Err(e) => return Err(lost(e)),
            };
            if n == 0 { break; }
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() > 64 << 20 { return Err(Fail::Lost("La carpeta tiene demasiados archivos para mostrarla.".into())); }
        }
        drop(io);
        self.finish().await?;
        if self.auto_encoding && std::str::from_utf8(&raw).is_err() { self.latin = true; }
        Ok(listing::parse(&self.decode(&raw), mlsd))
    }

    pub async fn space(&mut self, path: &str) -> Res<Option<Space>> {
        let only = |free| Space { free, total: None };
        if self.avbl {
            let (code, text) = self.ask(&format!("AVBL {path}"), "").await?;
            if code == 213 { return Ok(last(&text).parse().ok().map(only)); }
            self.avbl = code != 500 && code != 502;
        }
        // Lo que se dijo puede ser de otro disco: se vuelve a preguntar por esta carpeta.
        if self.told.take().is_none() { return Ok(None); }
        self.list(path).await?;
        Ok(self.told.map(only))
    }

    /// Tamaño y fecha de un archivo, o `None` si no existe.
    pub async fn stat(&mut self, path: &str) -> Res<Option<Entry>> {
        let (dir, name) = split(path);
        if self.size {
            let (code, text) = self.ask(&format!("SIZE {path}"), "Sin respuesta directa sobre ese archivo: se busca en la carpeta").await?;
            if code == 213 {
                let size = text.get(4..).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                let mut mtime = None;
                if self.mdtm {
                    let (code, text) = self.ask(&format!("MDTM {path}"), "El servidor no informa la fecha del archivo: se sigue sin ese dato").await?;
                    if code == 213 { mtime = text.get(4..).and_then(|t| listing::stamp(t.trim())); }
                    self.mdtm = code != 500 && code != 502;
                }
                return Ok(Some(Entry { name: name.into(), size, mtime, ..Default::default() }));
            }
            self.size = code != 500 && code != 502;
        }
        Ok(self.list(if dir.is_empty() { "/" } else { dir }).await?.into_iter().find(|e| e.name == name))
    }

    pub async fn mkdir(&mut self, p: &str) -> Res<()> { self.ok(&format!("MKD {p}")).await.map(|_| ()) }
    pub async fn rmdir(&mut self, p: &str) -> Res<()> { self.ok(&format!("RMD {p}")).await.map(|_| ()) }
    pub async fn leave(&mut self, to: &str) -> Res<()> { self.cmd(&format!("CWD {to}")).await.map(|_| ()) }
    pub async fn delete(&mut self, p: &str) -> Res<()> { self.ok(&format!("DELE {p}")).await.map(|_| ()) }
    pub async fn chmod(&mut self, p: &str, mode: u32) -> Res<()> { self.ok(&format!("SITE CHMOD {mode:03o} {p}")).await.map(|_| ()) }
    pub async fn rename(&mut self, from: &str, to: &str) -> Res<()> {
        self.ok(&format!("RNFR {from}")).await?;
        self.ok(&format!("RNTO {to}")).await.map(|_| ())
    }

    pub async fn download<W: AsyncWrite + Unpin>(&mut self, path: &str, offset: u64, file: &mut W, meter: &Meter) -> Res<()> {
        let mut io = self.data(&format!("RETR {path}"), offset).await?;
        let mut chunk = vec![0; BLOCK];
        loop {
            let n = timeout(STALL, io.read(&mut chunk)).await.map_err(|_| Fail::Lost("La descarga dejó de avanzar.".into()))?;
            let n = match n { Ok(n) => n, Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => 0, Err(e) => return Err(lost(e)) };
            if n == 0 { break; }
            file.write_all(&chunk[..n]).await?;
            meter.add(n).await;
        }
        file.flush().await?;
        drop(io);
        self.finish().await
    }

    pub async fn upload<R: AsyncRead + Unpin>(&mut self, path: &str, offset: u64, file: &mut R, meter: &Meter) -> Res<()> {
        let mut io = self.data(&if offset > 0 { format!("APPE {path}") } else { format!("STOR {path}") }, 0).await?;
        let mut chunk = vec![0; BLOCK];
        loop {
            let n = file.read(&mut chunk).await?;
            if n == 0 { break; }
            if let Err(e) = timeout(STALL, io.write_all(&chunk[..n])).await.map_err(|_| Fail::Lost("La subida dejó de avanzar.".into()))? {
                // Si el servidor cortó (disco lleno, sin permiso), su respuesta explica el motivo.
                drop(io);
                return match timeout(Duration::from_secs(5), self.finish()).await { Ok(Err(f)) => Err(f), _ => Err(lost(e)) };
            }
            meter.add(n).await;
        }
        let _ = timeout(STALL, io.shutdown()).await;
        // Leer hasta que el servidor cierre: si queda algo sin leer (TLS manda datos propios), Windows corta de golpe y se pierde el final.
        let _ = timeout(Duration::from_secs(10), async { while matches!(io.read(&mut chunk).await, Ok(n) if n > 0) {} }).await;
        drop(io);
        self.finish().await
    }

    pub async fn quit(mut self) { if !self.dirty { let _ = timeout(Duration::from_secs(2), self.cmd("QUIT")).await; } }
}

fn last(text: &str) -> &str { text.lines().last().and_then(|l| l.get(4..)).unwrap_or(text).trim() }

fn refused(code: u16, text: &str) -> Fail {
    let said = last(text);
    match code {
        421 => Fail::Lost(format!("El servidor cerró la conexión: {said}")),
        425 | 426 => Fail::Lost(format!("Falló la conexión de datos: {said}")),
        452 | 552 => Fail::Msg(format!("No queda espacio en el servidor: {said}")),
        530 | 532 => Fail::Login(format!("El servidor pide iniciar sesión: {said}")),
        _ => Fail::Msg(format!("El servidor respondió: {said}")),
    }
}

/// «226 [/dev_hdd0] [ 120.5 GB free …]» → bytes.
fn told_free(text: &str) -> Option<u64> {
    let words: Vec<String> = last(text).split(|c: char| c.is_whitespace() || "[]():;".contains(c)).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect();
    words.windows(3).find(|w| w[2].trim_end_matches([',', '.']) == "free").and_then(|w| {
        let unit = match w[1].as_str() { "bytes" => 0, "kb" => 10, "mb" => 20, "gb" => 30, "tb" => 40, _ => return None };
        let n: f64 = w[0].parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)?;
        Some((n * (1u64 << unit) as f64) as u64)
    })
}

fn quoted(t: &str) -> Option<String> {
    let rest = &t[t.find('"')? + 1..];
    let mut out = String::new();
    let mut it = rest.chars().peekable();
    while let Some(c) = it.next() {
        if c == '"' { if it.peek() == Some(&'"') { it.next(); } else { return Some(out); } }
        out.push(c);
    }
    None
}

fn pasv_port(text: &str) -> Option<u16> {
    let nums: Vec<u16> = text.get(3..)?.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    let six = nums.windows(6).find(|w| w.iter().all(|n| *n < 256))?;
    Some(six[4] << 8 | six[5]).filter(|p| *p > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies() {
        assert_eq!(pasv_port("227 Entering Passive Mode (192,168,0,5,200,10)."), Some(51210));
        assert_eq!(pasv_port("227 =10,0,0,1,4,1"), Some(1025));
        assert_eq!(pasv_port("227 nada"), None);
        assert_eq!(quoted("257 \"/a \"\"b\"\" c\" is cwd").as_deref(), Some("/a \"b\" c"));
        assert_eq!(quoted("257 sin comillas"), None);
        assert_eq!(last("550 No hay"), "No hay");
        assert_eq!(told_free("226 [/dev_hdd0] [ 120.5 GB free CPU: 60C]"), Some(129_385_889_792));
        assert_eq!(told_free("226 [/dev_usb000] [ 512.0 MB free]"), Some(512 << 20));
        assert_eq!(told_free("226 Transfer complete"), None);
        assert_eq!(told_free("226 feel free"), None);
    }
}
