//! Lectura de listados FTP: MLSD, estilo Unix y estilo Windows/IIS.
use crate::model::Entry;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Utc};

pub fn parse(text: &str, mlsd: bool) -> Vec<Entry> {
    let now = Utc::now().naive_utc();
    text.lines()
        .map(|l| l.trim_end_matches(['\r', '\0']))
        .filter_map(|l| if mlsd { mlsd_line(l) } else { unix_line(l, now).or_else(|| dos_line(l)) })
        .filter(|e| !e.name.is_empty() && e.name != "." && e.name != ".." && !e.name.contains('/'))
        .collect()
}

/// `20240131235959` (con decimales opcionales), en UTC.
pub fn stamp(s: &str) -> Option<i64> {
    NaiveDateTime::parse_from_str(s.get(..14)?, "%Y%m%d%H%M%S").ok().map(|d| d.and_utc().timestamp())
}

fn mlsd_line(line: &str) -> Option<Entry> {
    let (facts, name) = line.trim_start().split_once(' ')?;
    let mut e = Entry { name: name.into(), ..Default::default() };
    for fact in facts.split(';') {
        let Some((k, v)) = fact.split_once('=') else { continue };
        match k.to_ascii_lowercase().as_str() {
            "type" => match v.to_ascii_lowercase().as_str() {
                "dir" => e.dir = true,
                "cdir" | "pdir" => return None,
                "file" => {}
                other => e.link = other.contains("link"),
            },
            "size" | "sizd" => e.size = v.parse().unwrap_or(0),
            "modify" => e.mtime = stamp(v),
            "unix.mode" => e.perm = u32::from_str_radix(v, 8).ok().map(|m| format!("{:03o}", m & 0o7777)),
            _ => {}
        }
    }
    if e.dir { e.size = 0; }
    Some(e)
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Palabras con la posición donde terminan.
fn words(line: &str) -> Vec<(&str, usize)> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => { out.push((&line[s..i], i)); start = None; }
            _ => {}
        }
    }
    out
}

fn unix_line(line: &str, now: NaiveDateTime) -> Option<Entry> {
    let kind = line.chars().next()?;
    if !"-dlbcps".contains(kind) || line.len() < 10 || !line.get(1..10)?.chars().all(|c| "rwxsStTlL-".contains(c)) { return None; }
    let w = words(line);
    // El ancla es la fecha: antes va el tamaño y después el nombre. Así no importa si falta el dueño o el grupo.
    let (size, date, end) = (2..w.len().min(9)).find_map(|i| {
        let size: u64 = w[i - 1].0.parse().ok()?;
        if let Ok(day) = NaiveDate::parse_from_str(w[i].0, "%Y-%m-%d") {
            let (h, m) = clock(w.get(i + 1)?.0)?;
            return Some((size, day.and_hms_opt(h, m, 0)?, w[i + 1].1));
        }
        let month_of = |s: &str| MONTHS.iter().position(|m| s.to_ascii_lowercase().starts_with(m)).map(|m| m as u32 + 1);
        let (a, b) = (w[i].0, w.get(i + 1)?.0);
        let (month, day) = match month_of(a) {
            Some(m) => (m, b.parse().ok()?),
            None => (month_of(b)?, a.parse().ok()?),
        };
        let (last, end) = *w.get(i + 2)?;
        let date = match clock(last) {
            Some((h, m)) => {
                let d = NaiveDate::from_ymd_opt(now.year(), month, day).and_then(|d| d.and_hms_opt(h, m, 0));
                match d {
                    Some(d) if d <= now + Duration::days(1) => d,
                    _ => NaiveDate::from_ymd_opt(now.year() - 1, month, day)?.and_hms_opt(h, m, 0)?,
                }
            }
            None => NaiveDate::from_ymd_opt(last.parse().ok()?, month, day)?.and_hms_opt(0, 0, 0)?,
        };
        Some((size, date, end))
    })?;
    let mut name = line.get(end..)?.strip_prefix(' ')?;
    if kind == 'l' { name = name.split(" -> ").next()?; }
    let bits = line[1..10].bytes().enumerate().fold(0u32, |acc, (i, c)| {
        let on = match i % 3 { 0 => c == b'r', 1 => c == b'w', _ => c == b'x' || c == b's' || c == b't' };
        acc | ((on as u32) << (8 - i))
    });
    Some(Entry {
        name: name.into(), dir: kind == 'd', link: kind == 'l', size: if kind == 'd' { 0 } else { size },
        mtime: Some(date.and_utc().timestamp()), perm: Some(format!("{bits:03o}")),
    })
}

fn clock(s: &str) -> Option<(u32, u32)> {
    let mut p = s.split(':');
    let h: u32 = p.next()?.parse().ok()?;
    let m: u32 = p.next()?.parse().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

/// `01-31-24  11:59PM       <DIR>          carpeta`
fn dos_line(line: &str) -> Option<Entry> {
    let w = words(line);
    let day = ["%m-%d-%Y", "%m-%d-%y", "%Y-%m-%d", "%m/%d/%Y"].iter()
        .filter(|f| f.contains("%Y") == w.first().is_some_and(|d| d.0.len() == 10))
        .find_map(|f| NaiveDate::parse_from_str(w.first()?.0, f).ok())?;
    let t = w.get(1)?.0.to_ascii_uppercase();
    let (mut h, m) = clock(t.trim_end_matches(['A', 'P', 'M']))?;
    if t.ends_with("PM") && h < 12 { h += 12; }
    if t.ends_with("AM") && h == 12 { h = 0; }
    let what = w.get(2)?;
    let dir = what.0.eq_ignore_ascii_case("<DIR>");
    let size = if dir { 0 } else { what.0.replace(',', "").parse().ok()? };
    Some(Entry { name: line.get(what.1..)?.trim_start().into(), dir, size, mtime: Some(day.and_hms_opt(h, m, 0)?.and_utc().timestamp()), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(s: &str) -> Entry { let v = parse(s, false); assert_eq!(v.len(), 1, "{s}"); v[0].clone() }

    #[test]
    fn unix() {
        let e = one("-rw-r--r--   1 root     wheel    1234 Jan 31  2020  dos espacios.txt\r");
        assert_eq!((e.name.as_str(), e.size, e.perm.as_deref()), (" dos espacios.txt", 1234, Some("644")));
        let e = one("drwxr-xr-x 2 0 0 4096 Mar 3 12:00 carpeta 2024 Jan 1");
        assert!(e.dir && e.name == "carpeta 2024 Jan 1");
        let e = one("lrwxrwxrwx 1 a b 7 Feb 29 2020 enlace -> /destino");
        assert!(e.link && e.name == "enlace");
        // sin grupo, como algunas consolas
        assert_eq!(one("-rwxrwxrwx 1 ps3 5000000000 Dec 24 2023 juego.pkg").size, 5_000_000_000);
        assert_eq!(one("-rw-r--r-- 1 u g 10 2024-05-06 07:08 iso.txt").name, "iso.txt");
        assert_eq!(one("-rw-r--r-- 1 u g 10 6 May 2024 invertida.txt").name, "invertida.txt");
    }
    #[test]
    fn a_date_without_year_is_never_in_the_future() {
        let now = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let e = unix_line("-rw-r--r-- 1 u g 1 Dec 30 10:00 a", now).unwrap();
        assert_eq!(chrono::DateTime::from_timestamp(e.mtime.unwrap(), 0).unwrap().year(), 2025);
    }
    #[test]
    fn windows() {
        let e = one("01-31-24  11:59PM       <DIR>          Mis cosas");
        assert!(e.dir && e.name == "Mis cosas");
        let e = one("01-31-2024  12:01AM            1,234 a b.txt");
        assert_eq!((e.size, e.name.as_str()), (1234, "a b.txt"));
    }
    #[test]
    fn mlsd() {
        let v = parse("type=cdir;modify=20240101000000; .\r\nType=file;Size=99;Modify=20240131120000.123;UNIX.mode=0640; año nuevo.txt\r\ntype=dir;sizd=4096; d\r\ntype=file; ../malo\r\n", true);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].name.as_str(), v[0].size, v[0].perm.as_deref(), v[0].mtime), ("año nuevo.txt", 99, Some("640"), Some(1706702400)));
        assert!(v[1].dir);
    }
    #[test]
    fn garbage_is_ignored() {
        assert!(parse("total 12\nñandú ñandú ñandú\n\n-rw-r--r--\nd\nlñññññññññññññ x", false).is_empty());
    }
}
