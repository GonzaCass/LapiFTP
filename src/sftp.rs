//! Cliente SFTP sobre SSH.
use crate::{
    ftp::Log,
    model::{split, Entry, Fail, Res, Site, Space, Trust},
    net::{lost, tcp, Meter},
};
use russh::{
    cipher, client::{self, AuthResult, KeyboardInteractiveAuthResponse as Kbd},
    keys::{load_secret_key, Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
    kex, mac, Disconnect, Preferred,
};
use russh_sftp::{client::{error::Error as SftpError, SftpSession}, protocol::{FileAttributes, OpenFlags, StatusCode}};
use std::{sync::{Arc, Mutex}, time::Duration};
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncSeekExt, AsyncWriteExt}, time::timeout};

pub struct Sftp {
    ssh: client::Handle<Keys>,
    fs: SftpSession,
}

struct Keys { trusted: Option<String>, seen: Arc<Mutex<Option<String>>> }

impl client::Handler for Keys {
    type Error = russh::Error;
    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else { return Ok(false) };
        let print = key.fingerprint(HashAlg::Sha256).to_string();
        let ok = self.trusted.as_deref() == Some(print.as_str());
        *self.seen.lock().unwrap() = Some(print);
        Ok(ok)
    }
}

fn ssh(e: russh::Error) -> Fail {
    match e {
        russh::Error::NoCommonAlgo { .. } => Fail::Msg("El equipo usa un cifrado viejo. Editá la conexión y activá «Compatibilidad con equipos viejos».".into()),
        russh::Error::IO(e) => lost(e),
        russh::Error::Disconnect | russh::Error::HUP | russh::Error::SendError | russh::Error::RecvError => Fail::Lost("Se cortó la conexión.".into()),
        russh::Error::ConnectionTimeout | russh::Error::KeepaliveTimeout | russh::Error::InactivityTimeout => Fail::Lost("El equipo dejó de responder.".into()),
        e => Fail::Msg(format!("Error de SSH: {e}")),
    }
}

fn sftp(e: SftpError) -> Fail {
    match e {
        SftpError::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => "No existe en el servidor.".into(),
            StatusCode::PermissionDenied => "El servidor no dio permiso.".into(),
            StatusCode::NoConnection | StatusCode::ConnectionLost => Fail::Lost("Se cortó la conexión.".into()),
            StatusCode::OpUnsupported => "El servidor no permite esa operación.".into(),
            _ => Fail::Msg(format!("El servidor respondió: {}", if s.error_message.is_empty() { "error sin detalle" } else { &s.error_message })),
        },
        SftpError::Timeout => Fail::Lost("El servidor dejó de responder.".into()),
        SftpError::IO(_) | SftpError::UnexpectedBehavior(_) => Fail::Lost("Se cortó la conexión.".into()),
        e => Fail::Msg(e.to_string()),
    }
}

fn entry(name: String, a: &FileAttributes) -> Entry {
    Entry {
        name, dir: a.is_dir(), link: a.is_symlink(), size: if a.is_dir() { 0 } else { a.size.unwrap_or(0) },
        mtime: a.mtime.map(|m| m as i64), perm: a.permissions.map(|p| format!("{:03o}", p & 0o7777)),
    }
}

impl Sftp {
    pub async fn connect(site: &Site, password: &str, trusted: Option<String>, log: Log) -> Res<(Self, String)> {
        let mut preferred = Preferred::default();
        if site.legacy {
            preferred.kex.to_mut().extend([kex::DH_G14_SHA1, kex::DH_G1_SHA1]);
            preferred.cipher.to_mut().extend([cipher::AES_256_CBC, cipher::AES_128_CBC]);
            preferred.mac.to_mut().extend([mac::HMAC_SHA1_ETM, mac::HMAC_SHA1]);
            if !preferred.key.contains(&Algorithm::Rsa { hash: None }) { preferred.key.to_mut().push(Algorithm::Rsa { hash: None }); }
        }
        let mut config = client::Config::default();
        config.preferred = preferred;
        config.nodelay = true;
        config.keepalive_interval = Some(Duration::from_secs(20));
        config.window_size = 8 << 20;
        let seen = Arc::new(Mutex::new(None));
        let sock = tcp(&site.host, site.port).await?;
        log('i', &format!("Conectado a {}", site.endpoint()));
        let handler = Keys { trusted: trusted.clone(), seen: seen.clone() };
        let conn = timeout(Duration::from_secs(30), client::connect_stream(Arc::new(config), sock, handler)).await
            .map_err(|_| Fail::Lost("El servidor no terminó de abrir la conexión SSH.".into()))?;
        let mut h = match conn {
            Ok(h) => h,
            Err(e) => {
                let print = seen.lock().unwrap().clone();
                return Err(match print {
                    Some(fingerprint) if trusted.as_deref() != Some(fingerprint.as_str()) => Fail::Trust(Trust {
                        host: site.endpoint(), kind: "ssh".into(), fingerprint, previous: trusted,
                        reason: "Es la primera vez que te conectás a este equipo.".into(),
                    }),
                    _ => ssh(e),
                });
            }
        };
        let logged = if site.auth == "key" {
            let pass = (!password.is_empty()).then_some(password);
            let locked = std::fs::read_to_string(&site.key_path).is_ok_and(|t| t.contains("ENCRYPTED"));
            let key = load_secret_key(&site.key_path, pass).map_err(|e| match e {
                _ if locked && pass.is_none() => Fail::Login("La clave privada pide su contraseña.".into()),
                russh::keys::Error::UnsupportedKeyType { .. } | russh::keys::Error::CouldNotReadKey => Fail::Msg("Ese formato de clave privada no está soportado. Convertila al formato OpenSSH o PuTTY (.ppk).".into()),
                russh::keys::Error::KeyIsEncrypted => Fail::Login("La clave privada pide su contraseña.".into()),
                russh::keys::Error::IO(e) => Fail::Msg(format!("No se pudo leer la clave privada: {}", crate::model::io_text(&e))),
                e if pass.is_some() => Fail::Login(format!("No se pudo abrir la clave privada: ¿la contraseña es correcta? ({e})")),
                e => Fail::Msg(format!("No se pudo leer la clave privada: {e}")),
            })?;
            let hash = if key.algorithm().is_rsa() { h.best_supported_rsa_hash().await.map_err(ssh)?.unwrap_or(Some(HashAlg::Sha256)) } else { None };
            log('i', "Entrando con clave privada");
            h.authenticate_publickey(&site.user, PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await.map_err(ssh)?.success()
        } else {
            log('i', &format!("Entrando como {}", site.user));
            match h.authenticate_password(&site.user, password).await.map_err(ssh)? {
                AuthResult::Success => true,
                AuthResult::Failure { .. } => keyboard(&mut h, &site.user, password).await.unwrap_or(false),
            }
        };
        if !logged {
            return Err(Fail::Login(if site.auth == "key" { "El servidor no aceptó la clave privada.".into() } else { "Usuario o contraseña incorrectos.".into() }));
        }
        let ch = h.channel_open_session().await.map_err(ssh)?;
        ch.request_subsystem(true, "sftp").await.map_err(ssh)?;
        let cfg = russh_sftp::client::Config { request_timeout_secs: 40, max_concurrent_reads: 32, max_concurrent_writes: 32, ..Default::default() };
        let fs = timeout(Duration::from_secs(20), SftpSession::new_with_config(ch.into_stream(), cfg)).await
            .map_err(|_| Fail::Msg("El equipo aceptó SSH pero no ofrece SFTP.".into()))?
            .map_err(|_| Fail::Msg("El equipo aceptó SSH pero no ofrece SFTP.".into()))?;
        let home = fs.canonicalize(".").await.map(|p| p.to_string()).unwrap_or_else(|_| "/".into());
        log('i', &format!("Sesión SFTP abierta en {home}"));
        Ok((Self { ssh: h, fs }, home))
    }

    pub fn closed(&self) -> bool { self.ssh.is_closed() }

    pub async fn list(&self, path: &str) -> Res<Vec<Entry>> {
        let mut out = vec![];
        for e in self.fs.read_dir(path).await.map_err(sftp)? {
            let name = e.file_name().to_string();
            if name.is_empty() || name == "." || name == ".." || name.contains('/') { continue; }
            let mut item = entry(name, &e.metadata());
            if item.link {
                if let Ok(a) = self.fs.metadata(crate::model::join(path, &item.name)).await { item = Entry { link: true, ..entry(item.name, &a) }; }
            }
            out.push(item);
        }
        Ok(out)
    }

    pub async fn stat(&self, path: &str) -> Res<Option<Entry>> {
        match self.fs.metadata(path).await {
            Ok(a) => Ok(Some(entry(split(path).1.into(), &a))),
            Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(e) => Err(sftp(e)),
        }
    }
    pub async fn space(&self, path: &str) -> Res<Option<Space>> {
        match self.fs.fs_info(path).await {
            Ok(Some(i)) if i.blocks > 0 => {
                let unit = if i.fragment_size > 0 { i.fragment_size } else { i.block_size };
                Ok(Some(Space { free: i.blocks_avail.saturating_mul(unit), total: Some(i.blocks.saturating_mul(unit)) }))
            }
            Ok(_) | Err(SftpError::Status(_)) => Ok(None),
            Err(e) => Err(sftp(e)),
        }
    }
    pub async fn mkdir(&self, p: &str) -> Res<()> { self.fs.create_dir(p).await.map_err(sftp) }
    pub async fn rmdir(&self, p: &str) -> Res<()> { self.fs.remove_dir(p).await.map_err(sftp) }
    pub async fn delete(&self, p: &str) -> Res<()> { self.fs.remove_file(p).await.map_err(sftp) }
    pub async fn rename(&self, a: &str, b: &str) -> Res<()> { self.fs.rename(a, b).await.map_err(sftp) }
    pub async fn chmod(&self, p: &str, mode: u32) -> Res<()> {
        let mut a = FileAttributes::empty();
        a.permissions = Some(mode);
        self.fs.set_metadata(p, a).await.map_err(sftp)
    }
    pub async fn set_mtime(&self, p: &str, t: i64) {
        let mut a = FileAttributes::empty();
        a.mtime = Some(t as u32);
        a.atime = Some(t as u32);
        let _ = self.fs.set_metadata(p, a).await;
    }

    pub async fn download<W: AsyncWrite + Unpin>(&self, path: &str, offset: u64, file: &mut W, meter: &Meter) -> Res<()> {
        let mut r = self.fs.open(path).await.map_err(sftp)?;
        if offset > 0 { r.seek(std::io::SeekFrom::Start(offset)).await.map_err(lost)?; }
        let mut chunk = vec![0; 256 * 1024];
        loop {
            let n = r.read(&mut chunk).await.map_err(lost)?;
            if n == 0 { break; }
            file.write_all(&chunk[..n]).await?;
            meter.add(n).await;
        }
        file.flush().await?;
        let _ = r.close().await;
        Ok(())
    }

    pub async fn upload<R: AsyncRead + Unpin>(&self, path: &str, offset: u64, file: &mut R, meter: &Meter) -> Res<()> {
        let flags = if offset > 0 { OpenFlags::WRITE } else { OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE };
        let mut w = self.fs.open_with_flags(path, flags).await.map_err(sftp)?;
        if offset > 0 { w.seek(std::io::SeekFrom::Start(offset)).await.map_err(lost)?; }
        let mut chunk = vec![0; 256 * 1024];
        loop {
            let n = file.read(&mut chunk).await?;
            if n == 0 { break; }
            w.write_all(&chunk[..n]).await.map_err(written)?;
            meter.add(n).await;
        }
        w.flush().await.map_err(written)?;
        w.close().await.map_err(written)
    }

    pub async fn quit(self) {
        let _ = timeout(Duration::from_secs(2), async {
            let _ = self.fs.close().await;
            let _ = self.ssh.disconnect(Disconnect::ByApplication, "", "es").await;
        }).await;
    }
}

fn written(e: std::io::Error) -> Fail {
    let t = e.to_string();
    if t.to_ascii_lowercase().contains("no space") || t.to_ascii_lowercase().contains("quota") { "No queda espacio en el servidor.".into() }
    else if t.starts_with("Failure") { Fail::Msg("El servidor no pudo guardar el archivo. ¿Le queda espacio?".into()) }
    else { lost(e) }
}

/// Muchos equipos piden la contraseña como «teclado interactivo».
async fn keyboard(h: &mut client::Handle<Keys>, user: &str, password: &str) -> Result<bool, russh::Error> {
    let mut r = h.authenticate_keyboard_interactive_start(user, None).await?;
    let mut used = false;
    for _ in 0..5 {
        match r {
            Kbd::Success => return Ok(true),
            Kbd::Failure { .. } => return Ok(false),
            Kbd::InfoRequest { prompts, .. } => {
                // Solo se contesta un pedido oculto, y una única vez.
                if prompts.len() > 1 || (!prompts.is_empty() && (used || prompts[0].echo)) { return Ok(false); }
                used |= !prompts.is_empty();
                r = h.authenticate_keyboard_interactive_respond(prompts.iter().map(|_| password.to_string()).collect()).await?;
            }
        }
    }
    Ok(false)
}
