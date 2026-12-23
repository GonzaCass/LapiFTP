//! Nombre de los equipos de la red local, para encontrarlos aunque cambien de IP.
use crate::model::Site;
use std::{net::{IpAddr, Ipv4Addr, SocketAddr}, time::Duration};
use tokio::{net::{lookup_host, TcpStream, UdpSocket}, time::timeout};

/// Direcciones IPv4 de un nombre. Vacío si nadie lo conoce.
async fn resolve(name: &str) -> Vec<Ipv4Addr> {
    match timeout(Duration::from_secs(4), lookup_host((name, 0))).await {
        Ok(Ok(all)) => all.filter_map(|a| match a.ip() { IpAddr::V4(ip) => Some(ip), _ => None }).collect(),
        _ => vec![],
    }
}

/// El nombre de un equipo de la red local. Solo se devuelve si al buscarlo se llega a la misma IP: uno que no resuelve no serviría para conectarse.
pub async fn of(ip: Ipv4Addr) -> Option<String> {
    if !ip.is_private() && !ip.is_link_local() { return None; }
    let (dns, mdns, netbios) = tokio::join!(from_windows(ip), from_mdns(ip), from_netbios(ip));
    let mut names: Vec<String> = vec![];
    for n in [dns, mdns, netbios].into_iter().flatten() {
        let n = n.trim_end_matches('.').to_string();
        if valid(&n) && !names.iter().any(|o| o.eq_ignore_ascii_case(&n)) { names.push(n); }
    }
    // Un nombre corto a veces solo se encuentra con la terminación de la red local.
    for n in names.clone() { if !n.contains('.') { names.push(format!("{n}.local")); } }
    for n in names {
        if resolve(&n).await.contains(&ip) { return Some(n); }
    }
    None
}

fn valid(n: &str) -> bool {
    !n.is_empty() && n.len() <= 253 && n.parse::<IpAddr>().is_err() && !n.eq_ignore_ascii_case("localhost")
        && n.chars().all(|c| c.is_alphanumeric() || "-._".contains(c)) && !n.ends_with(".in-addr.arpa")
}

/// Dónde está hoy un dispositivo guardado por nombre. Si el nombre no responde, vale la última IP conocida.
pub async fn locate(site: &Site) -> String {
    if site.hostname.is_empty() { return site.host.clone(); }
    let found = resolve(&site.hostname).await;
    let Some(new) = found.first().map(|ip| ip.to_string()) else { return site.host.clone() };
    if found.iter().any(|ip| ip.to_string() == site.host) { return site.host.clone(); }
    // El nombre puede haber quedado apuntando a una IP vieja: se cambia solo si en la nueva hay alguien atendiendo.
    match timeout(Duration::from_secs(4), TcpStream::connect((new.as_str(), site.port))).await {
        Ok(Ok(_)) => new,
        _ => site.host.clone(),
    }
}

/// Lo que ya sabe Windows: DNS del router, archivo hosts o nombres de la red local.
async fn from_windows(ip: Ipv4Addr) -> Option<String> {
    let ask = tokio::task::spawn_blocking(move || {
        use windows_sys::Win32::Networking::WinSock::{GetNameInfoW, AF_INET, IN_ADDR, IN_ADDR_0, NI_NAMEREQD, SOCKADDR, SOCKADDR_IN};
        let _winsock = std::net::UdpSocket::bind("127.0.0.1:0"); // La biblioteca estándar lo inicia al abrir el primero.
        let addr = SOCKADDR_IN { sin_family: AF_INET, sin_port: 0, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip.octets()) } }, sin_zero: [0; 8] };
        let mut out = [0u16; 1025];
        // SAFETY: los punteros y los tamaños corresponden a variables locales.
        let r = unsafe { GetNameInfoW(&addr as *const SOCKADDR_IN as *const SOCKADDR, std::mem::size_of::<SOCKADDR_IN>() as i32, out.as_mut_ptr(), out.len() as u32, std::ptr::null_mut(), 0, NI_NAMEREQD as i32) };
        if r != 0 { return None; }
        let end = out.iter().position(|c| *c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&out[..end]))
    });
    timeout(Duration::from_millis(3500), ask).await.ok()?.ok()?
}

/// mDNS (Bonjour): lo usan Raspberry, Linux, Mac y muchos NAS.
async fn from_mdns(ip: Ipv4Addr) -> Option<String> {
    let [a, b, c, d] = ip.octets();
    let name = format!("{d}.{c}.{b}.{a}.in-addr.arpa");
    let mut q = vec![0, 7, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in name.split('.') { q.push(part.len() as u8); q.extend(part.bytes()); }
    q.extend([0, 0, 12, 0x80, 1]);
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let _ = sock.send_to(&q, "224.0.0.251:5353").await;
    let _ = sock.send_to(&q, SocketAddr::from((ip, 5353))).await;
    reply(&sock, ip, read_ptr).await
}

/// NetBIOS: PCs con Windows, Samba y varios NAS.
async fn from_netbios(ip: Ipv4Addr) -> Option<String> {
    let mut q = vec![0, 7, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 32];
    q.extend(b"CK"); q.extend([b'A'; 30]); q.extend([0, 0, 0x21, 0, 1]);
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.send_to(&q, SocketAddr::from((ip, 137))).await.ok()?;
    reply(&sock, ip, read_netbios).await
}

/// Espera la respuesta de ese equipo y descarta las de otros.
async fn reply(sock: &UdpSocket, ip: Ipv4Addr, read: fn(&[u8]) -> Option<String>) -> Option<String> {
    timeout(Duration::from_millis(1500), async {
        let mut buf = [0u8; 2048];
        loop {
            // Windows informa acá si el equipo rechazó un pedido anterior: no es el final.
            let Ok((n, from)) = sock.recv_from(&mut buf).await else { tokio::time::sleep(Duration::from_millis(20)).await; continue };
            if from.ip() == IpAddr::V4(ip) { if let Some(name) = read(&buf[..n]) { return name; } }
        }
    }).await.ok()
}

/// Lee un nombre DNS, que puede apuntar a otra parte del mensaje. Devuelve también dónde sigue.
fn read_name(m: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut out, mut end, mut jumps) = (vec![], None, 0);
    loop {
        let n = *m.get(at)? as usize;
        if n & 0xC0 == 0xC0 {
            end.get_or_insert(at + 2);
            at = (n & 0x3F) << 8 | *m.get(at + 1)? as usize;
            jumps += 1;
            if jumps > 10 { return None; }
        } else if n == 0 { return Some((out.join("."), end.unwrap_or(at + 1))); }
        else { out.push(String::from_utf8_lossy(m.get(at + 1..at + 1 + n)?).into_owned()); at += n + 1; }
    }
}
fn word(m: &[u8], at: usize) -> Option<usize> { Some((*m.get(at)? as usize) << 8 | *m.get(at + 1)? as usize) }

fn read_ptr(m: &[u8]) -> Option<String> {
    if m.get(2)? & 0x80 == 0 { return None; }
    let mut at = 12;
    for _ in 0..word(m, 4)? { at = read_name(m, at)?.1 + 4; }
    for _ in 0..word(m, 6)? {
        at = read_name(m, at)?.1;
        let (kind, len) = (word(m, at)?, word(m, at + 8)?);
        if kind == 12 { return Some(read_name(m, at + 10)?.0); }
        at += 10 + len;
    }
    None
}

fn read_netbios(m: &[u8]) -> Option<String> {
    if m.get(2)? & 0x80 == 0 { return None; }
    let at = read_name(m, 12)?.1 + 10;
    let count = *m.get(at)? as usize;
    (0..count).find_map(|i| {
        let e = m.get(at + 1 + i * 18..at + 19 + i * 18)?;
        // Tipo 0 y sin la marca de grupo: es el nombre del equipo.
        (e[15] == 0 && e[16] & 0x80 == 0).then(|| String::from_utf8_lossy(&e[..15]).trim().to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_a_bonjour_answer() {
        let mut m = vec![0, 7, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        for p in ["5", "0", "168", "192", "in-addr", "arpa"] { m.push(p.len() as u8); m.extend(p.bytes()); }
        m.extend([0, 0, 12, 0x80, 1, 0, 0, 0, 10, 0, 19]);
        m.push(11); m.extend(b"raspberrypi"); m.push(5); m.extend(b"local"); m.push(0);
        assert_eq!(read_ptr(&m).as_deref(), Some("raspberrypi.local"));
        for cut in 0..m.len() { assert_eq!(read_ptr(&m[..cut]), None); }
    }
    #[test]
    fn a_looping_name_ends() { assert!(read_name(&[0xC0, 0], 0).is_none()); }
    #[test]
    fn reads_a_netbios_answer() {
        let mut m = vec![0, 7, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 32];
        m.extend(b"CK"); m.extend([b'A'; 30]); m.extend([0, 0, 0x21, 0, 1, 0, 0, 0, 0, 0, 65, 2]);
        m.extend(b"CASA           "); m.extend([0, 0x84, 0]);
        m.extend(b"PC-SALA        "); m.extend([0, 0x04, 0]);
        assert_eq!(read_netbios(&m).as_deref(), Some("PC-SALA"));
        for cut in 0..m.len() { assert_eq!(read_netbios(&m[..cut]), None); }
    }
    /// Contra equipos reales: IPS="192.168.0.4 192.168.0.5" cargo test names::tests::real -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn real() {
        for ip in std::env::var("IPS").unwrap().split_whitespace() {
            let ip: Ipv4Addr = ip.parse().unwrap();
            let t = std::time::Instant::now();
            let (w, m, n) = (from_windows(ip).await, from_mdns(ip).await, from_netbios(ip).await);
            let one = t.elapsed();
            let t = std::time::Instant::now();
            println!("{ip}: windows {w:?}, mdns {m:?}, netbios {n:?} ({one:.1?}) -> {:?} ({:.1?})", of(ip).await, t.elapsed());
        }
    }
    #[test]
    fn names_are_checked() {
        for n in ["nas", "PC-SALA", "raspberrypi.local"] { assert!(valid(n), "{n}"); }
        for n in ["", "192.168.0.4", "localhost", "a b", "x/../y", "4.0.168.192.in-addr.arpa"] { assert!(!valid(n), "{n}"); }
    }
    #[tokio::test]
    async fn uses_the_last_ip_when_the_name_is_gone() {
        let s = Site { host: "192.168.77.9".into(), hostname: "no-existe-xyz.invalid".into(), port: 21, ..Default::default() };
        assert_eq!(locate(&s).await, "192.168.77.9");
    }
    #[tokio::test]
    async fn follows_the_name_to_a_new_ip() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut s = Site { host: "192.168.77.9".into(), hostname: "localhost".into(), port: l.local_addr().unwrap().port(), ..Default::default() };
        assert_eq!(locate(&s).await, "127.0.0.1");
        // Si en la IP nueva no atiende nadie, se queda con la conocida.
        drop(l);
        assert_eq!(locate(&s).await, "192.168.77.9");
        s.hostname.clear();
        assert_eq!(locate(&s).await, "192.168.77.9");
    }
}
