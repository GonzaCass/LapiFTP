//! Conexión TCP, TLS con aceptación de huella y límite de velocidad.
use crate::model::{Fail, Res, Trust};
use sha2::{Digest, Sha256};
use std::{
    io,
    pin::Pin,
    sync::{atomic::{AtomicU64, Ordering::Relaxed}, Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{io::{AsyncRead, AsyncWrite, ReadBuf}, net::TcpStream, time::{timeout, Instant}};
use tokio_rustls::{
    client::TlsStream,
    rustls::{
        self,
        client::{danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}, WebPkiServerVerifier},
        pki_types::{CertificateDer, ServerName, UnixTime},
        ClientConfig, DigitallySignedStruct, SignatureScheme,
    },
    TlsConnector,
};

pub const WAIT: Duration = Duration::from_secs(20);

pub fn lost(e: io::Error) -> Fail { Fail::Lost(crate::model::io_text(&e)) }

pub async fn tcp(host: &str, port: u16) -> Res<TcpStream> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let s = timeout(WAIT, TcpStream::connect((host, port))).await
        .map_err(|_| Fail::Lost("El equipo no respondió. Revisá que esté encendido y en la misma red.".into()))?
        .map_err(lost)?;
    let _ = s.set_nodelay(true);
    Ok(s)
}

pub enum Io { None, Plain(TcpStream), Tls(Box<TlsStream<TcpStream>>) }

macro_rules! each {
    ($me:expr, $s:ident => $e:expr) => {
        match $me.get_mut() {
            Io::Plain($s) => $e,
            Io::Tls($s) => $e,
            Io::None => Poll::Ready(Err(io::ErrorKind::NotConnected.into())),
        }
    };
}
impl AsyncRead for Io {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, b: &mut ReadBuf<'_>) -> Poll<io::Result<()>> { each!(self, s => Pin::new(s).poll_read(cx, b)) }
}
impl AsyncWrite for Io {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<io::Result<usize>> { each!(self, s => Pin::new(s).poll_write(cx, b)) }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> { each!(self, s => Pin::new(s).poll_flush(cx)) }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> { each!(self, s => Pin::new(s).poll_shutdown(cx)) }
}

#[derive(Debug)]
struct Verifier {
    web: Arc<WebPkiServerVerifier>,
    trusted: Option<String>,
    seen: Arc<Mutex<Option<(String, String)>>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, chain: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        self.web.verify_server_cert(cert, chain, name, ocsp, now).or_else(|e| {
            let print = Sha256::digest(cert.as_ref()).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
            if self.trusted.as_deref() == Some(print.as_str()) { return Ok(ServerCertVerified::assertion()); }
            let why = match &e {
                rustls::Error::InvalidCertificate(c) => match c {
                    rustls::CertificateError::Expired | rustls::CertificateError::ExpiredContext { .. } => "El certificado está vencido.",
                    rustls::CertificateError::NotValidForName | rustls::CertificateError::NotValidForNameContext { .. } => "El certificado es de otra dirección.",
                    rustls::CertificateError::UnknownIssuer => "El certificado no lo emitió una entidad conocida. Es normal en equipos propios.",
                    _ => "No se pudo validar el certificado.",
                },
                _ => "No se pudo validar el certificado.",
            };
            *self.seen.lock().unwrap() = Some((print, why.into()));
            Err(e)
        })
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> { self.web.verify_tls12_signature(m, c, d) }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> { self.web.verify_tls13_signature(m, c, d) }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.web.supported_verify_schemes() }
}

/// Una configuración TLS por conexión de control: los canales de datos retoman la misma sesión, como exigen muchos servidores.
pub struct Tls { config: Arc<ClientConfig>, name: ServerName<'static>, host: String, trusted: Option<String>, seen: Arc<Mutex<Option<(String, String)>>> }

impl Tls {
    pub fn new(host: &str, endpoint: &str, trusted: Option<String>) -> Res<Self> {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = Arc::new(rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() });
        let web = WebPkiServerVerifier::builder_with_provider(roots, provider.clone()).build().map_err(|e| e.to_string())?;
        let seen = Arc::new(Mutex::new(None));
        let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
            .dangerous().with_custom_certificate_verifier(Arc::new(Verifier { web, trusted: trusted.clone(), seen: seen.clone() }))
            .with_no_client_auth();
        let name = ServerName::try_from(host.trim_matches(['[', ']']).to_string()).map_err(|_| "La dirección del servidor no es válida.")?;
        Ok(Self { config: Arc::new(config), name, host: endpoint.into(), trusted, seen })
    }

    pub async fn wrap(&self, tcp: TcpStream) -> Res<Io> {
        match timeout(WAIT, TlsConnector::from(self.config.clone()).connect(self.name.clone(), tcp)).await {
            Ok(Ok(s)) => Ok(Io::Tls(Box::new(s))),
            Ok(Err(e)) => match self.seen.lock().unwrap().take() {
                Some((fingerprint, reason)) => Err(Fail::Trust(Trust { host: self.host.clone(), kind: "tls".into(), fingerprint, reason, previous: self.trusted.clone() })),
                None => Err(Fail::Lost(format!("No se pudo cifrar la conexión: {e}"))),
            },
            Err(_) => Err(Fail::Lost("El servidor no terminó de cifrar la conexión.".into())),
        }
    }
}

/// Reparte un máximo de bytes por segundo entre todas las transferencias.
#[derive(Default)]
pub struct Limiter { rate: AtomicU64, next: tokio::sync::Mutex<Option<Instant>> }
impl Limiter {
    pub fn set(&self, kbps: u64) { self.rate.store(kbps * 1024, Relaxed); }
    pub async fn take(&self, bytes: usize) {
        let rate = self.rate.load(Relaxed);
        if rate == 0 { return; }
        let until = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            let from = next.filter(|n| *n > now).unwrap_or(now);
            let to = from + Duration::from_secs_f64(bytes as f64 / rate as f64);
            *next = Some(to);
            from
        };
        tokio::time::sleep_until(until).await;
    }
}

/// Avance y límite de una transferencia.
pub struct Meter { pub done: Arc<AtomicU64>, pub limit: Arc<Limiter> }
impl Meter {
    pub async fn add(&self, n: usize) {
        self.limit.take(n).await;
        self.done.fetch_add(n as u64, Relaxed);
    }
}
