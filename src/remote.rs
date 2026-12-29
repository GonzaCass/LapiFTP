//! Un servidor remoto, sin importar el protocolo.
use crate::{ftp::{Ftp, Log}, model::*, net::Meter, sftp::Sftp};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite};

pub enum Client { Ftp(Box<Ftp>), Sftp(Box<Sftp>) }

macro_rules! on {
    ($me:expr, $c:ident => $e:expr) => { match $me { Client::Ftp($c) => $e, Client::Sftp($c) => $e } };
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    List { path: String },
    Mkdir { path: String },
    Rename { from: String, to: String },
    /// Lleva archivos o carpetas a otra carpeta del mismo equipo, sin volver a transferirlos.
    Move { paths: Vec<String>, dir: String },
    Remove { paths: Vec<Target> },
    Chmod { paths: Vec<String>, mode: u32 },
}
#[derive(Debug, Clone, Deserialize)]
pub struct Target { pub path: String, pub dir: bool }

impl Client {
    pub async fn connect(site: &Site, password: &str, trusted: Option<String>, log: Log) -> Res<(Self, String)> {
        if site.protocol == Protocol::Sftp {
            Sftp::connect(site, password, trusted, log).await.map(|(c, h)| (Client::Sftp(Box::new(c)), h))
        } else {
            Ftp::connect(site, password, trusted, log).await.map(|(c, h)| (Client::Ftp(Box::new(c)), h))
        }
    }
    pub fn usable(&self) -> bool { match self { Client::Ftp(c) => !c.dirty, Client::Sftp(c) => !c.closed() } }
    pub async fn ping(&mut self) -> Res<()> { match self { Client::Ftp(c) => c.noop().await, Client::Sftp(c) => if c.closed() { Err(Fail::Lost("Se cortó la conexión.".into())) } else { Ok(()) } } }
    pub async fn list(&mut self, p: &str) -> Res<Vec<Entry>> { on!(self, c => c.list(p).await) }
    pub async fn stat(&mut self, p: &str) -> Res<Option<Entry>> { on!(self, c => c.stat(p).await) }
    /// Como `stat`, con el tamaño real de lo que quedó guardado aunque el equipo muestre otro.
    pub async fn stored(&mut self, p: &str) -> Res<Option<Entry>> { match self { Client::Ftp(c) => c.stored(p).await, Client::Sftp(c) => c.stat(p).await } }
    pub async fn mkdir(&mut self, p: &str) -> Res<()> { on!(self, c => c.mkdir(p).await) }
    pub async fn rename(&mut self, a: &str, b: &str) -> Res<()> { on!(self, c => c.rename(a, b).await) }
    pub async fn delete(&mut self, p: &str) -> Res<()> { on!(self, c => c.delete(p).await) }
    pub async fn chmod(&mut self, p: &str, m: u32) -> Res<()> { on!(self, c => c.chmod(p, m).await) }
    pub async fn download<W: AsyncWrite + Unpin>(&mut self, p: &str, at: u64, f: &mut W, m: &Meter) -> Res<()> { on!(self, c => c.download(p, at, f, m).await) }
    pub async fn upload<R: AsyncRead + Unpin>(&mut self, p: &str, at: u64, f: &mut R, m: &Meter) -> Res<()> { on!(self, c => c.upload(p, at, f, m).await) }
    pub async fn set_mtime(&mut self, p: &str, t: i64) { if let Client::Sftp(c) = self { c.set_mtime(p, t).await } }
    /// Espacio del disco donde está la carpeta, si el equipo lo informa.
    pub async fn space(&mut self, p: &str) -> Res<Option<Space>> { on!(self, c => c.space(p).await) }
    /// Lista sin anotar los comandos en el registro: medir una carpeta son miles.
    pub async fn peek(&mut self, p: &str) -> Res<Vec<Entry>> {
        if let Client::Ftp(c) = self { c.quiet = true; }
        let r = self.list(p).await;
        if let Client::Ftp(c) = self { c.quiet = false; }
        r
    }
    pub async fn quit(self) { on!(self, c => c.quit().await) }

    /// Crea la carpeta si falta. Un error se ignora solo si la carpeta ya está.
    pub async fn ensure_dir(&mut self, p: &str) -> Res<()> {
        match self.mkdir(p).await {
            Err(Fail::Msg(m)) => if self.list(p).await.is_ok() { Ok(()) } else { Err(Fail::Msg(m)) },
            other => other,
        }
    }

    /// Borra una carpeta con todo lo que tiene. Los enlaces se borran, no se siguen.
    async fn remove_tree(&mut self, root: &str) -> Res<()> {
        let mut dirs = vec![root.to_string()];
        let mut i = 0;
        while i < dirs.len() {
            let dir = dirs[i].clone();
            for e in self.list(&dir).await? {
                let p = join(&dir, &e.name);
                if e.dir && !e.link { dirs.push(p) } else { self.delete(&p).await? }
            }
            i += 1;
        }
        // Varios servidores no borran la carpeta en la que están parados.
        if let Client::Ftp(c) = self { c.leave(split(root).0).await?; }
        for d in dirs.iter().rev() {
            on!(self, c => c.rmdir(d).await)?;
        }
        Ok(())
    }

    pub async fn run(&mut self, op: &Op) -> Res<Vec<Entry>> {
        match op {
            Op::List { path } => return self.list(path).await,
            Op::Mkdir { path } => self.mkdir(path).await?,
            Op::Rename { from, to } => {
                // Muchos servidores FTP pisan el destino sin avisar.
                let (dir, name) = split(to);
                if !from.eq_ignore_ascii_case(to) && self.list(dir).await?.iter().any(|e| e.name == name) { return Err("Ya existe algo con ese nombre.".into()); }
                self.rename(from, to).await?
            }
            Op::Move { paths, dir } => {
                // Se revisa todo antes de tocar nada. Muchas consolas usan discos que no distinguen mayúsculas.
                let there: Vec<String> = self.list(dir).await?.into_iter().map(|e| e.name.to_lowercase()).collect();
                for p in paths {
                    let name = split(p).1;
                    if name.is_empty() { return Err("No se puede mover la carpeta raíz.".into()); }
                    if format!("{}/", dir.trim_end_matches('/')).starts_with(&format!("{p}/")) { return Err("No se puede mover una carpeta adentro de sí misma.".into()); }
                    if there.contains(&name.to_lowercase()) { return Err(format!("En esa carpeta ya hay algo que se llama «{name}».").into()); }
                }
                for p in paths {
                    let name = split(p).1;
                    self.rename(p, &join(dir, name)).await.map_err(|e| match e {
                        Fail::Msg(m) => Fail::Msg(format!("El dispositivo no pudo mover «{name}». Si la otra carpeta está en otro disco (por ejemplo, un USB), copialo: tocá «···» arriba del panel, elegí «Abrir otra carpeta al lado» y arrastralo de una a la otra. {m}")),
                        e => e,
                    })?;
                }
            }
            Op::Remove { paths } => for t in paths {
                if t.path.trim_matches('/').is_empty() { return Err("No se puede borrar la carpeta raíz.".into()); }
                if t.dir { self.remove_tree(&t.path).await? } else { self.delete(&t.path).await? }
            },
            Op::Chmod { paths, mode } => for p in paths { self.chmod(p, *mode).await? },
        }
        Ok(vec![])
    }
}
