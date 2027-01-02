//! Pedidos de la interfaz.
use crate::{app::{App, Item}, filezilla, local, model::*, names, remote::Op, secret, update};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc, time::Duration};

fn arg<T: serde::de::DeserializeOwned>(v: &Value, k: &str) -> Res<T> {
    serde_json::from_value(v.get(k).cloned().unwrap_or(Value::Null)).map_err(|e| Fail::Msg(format!("Pedido inválido ({k}): {e}")))
}
fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{:x}{:x}", chrono::Utc::now().timestamp_micros(), N.fetch_add(1, Ordering::Relaxed))
}
async fn block<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(|_| Fail::Msg("Falló la operación.".into()))?
}

#[derive(Deserialize)]
struct SaveSite { #[serde(flatten)] site: Site, #[serde(default)] password: Option<String> }

fn sites(app: &App) -> Value { app.store.lock().unwrap().sites().iter().map(Site::view).collect::<Vec<_>>().into() }

/// Equipos de la red local: solo a esos se les pregunta si están encendidos.
fn is_lan(host: &str) -> bool {
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => !host.contains('.') || host.ends_with(".local") || host.ends_with(".lan"),
    }
}

pub async fn handle(app: Arc<App>, cmd: &str, a: Value) -> Res<Value> {
    Ok(match cmd {
        "boot" => json!({
            "sites": sites(&app), "settings": app.store.lock().unwrap().settings(), "home": local::home(), "old_home": local::old_home(), "drives": local::drives(),
            "connected": app.connected(), "pending": app.pending(), "filezilla": !filezilla::files().is_empty(),
        }),

        "site_save" => {
            let SaveSite { mut site, password } = arg(&a, "site")?;
            site.host = site.host.trim().to_string();
            site.name = site.name.trim().to_string();
            if site.host.is_empty() { return Err("Falta la dirección del equipo.".into()); }
            if site.port == 0 { return Err("El puerto no es válido.".into()); }
            if site.name.is_empty() { site.name = site.host.clone(); }
            if site.image.as_ref().is_some_and(|i| i.len() > 400_000 || !i.starts_with("data:image/png;base64,")) { return Err("La imagen no es válida.".into()); }
            let mut st = app.store.lock().unwrap();
            let old = st.site(&site.id);
            if site.id.is_empty() { site.id = new_id(); }
            site.secret = match password {
                _ if matches!(site.auth.as_str(), "ask" | "anonymous") => None,
                Some(p) if p.is_empty() => None,
                Some(p) => Some(secret::seal(&p).ok_or("Windows no pudo cifrar la contraseña.")?),
                None => old.as_ref().and_then(|o| o.secret.clone()),
            };
            if let Some(o) = &old { site.last_used = o.last_used; }
            site.hostname = site.hostname.trim().to_string();
            // Al pasar de IP a nombre (o al revés) es el mismo equipo: su identidad ya está aceptada.
            if st.trusted(&site.endpoint()).is_none() {
                let same = old.as_ref().filter(|o| o.host == site.host && o.port == site.port).map(Site::endpoint);
                let known = [Some(format!("{}:{}", site.host, site.port)), same].into_iter().flatten().find_map(|e| st.trusted(&e));
                if let Some(print) = known { st.trust(&site.endpoint(), &print)?; }
            }
            let id = site.id.clone();
            st.put_site(site)?;
            drop(st);
            json!({ "id": id, "sites": sites(&app) })
        }
        "name_of" => match arg::<String>(&a, "host")?.trim().parse() {
            Ok(ip) => json!(names::of(ip).await),
            Err(_) => Value::Null,
        },
        "site_delete" => {
            let id: String = arg(&a, "id")?;
            app.disconnect(&id).await;
            app.store.lock().unwrap().remove_site(&id)?;
            json!({ "sites": sites(&app) })
        }
        "settings_save" => {
            let s: Settings = arg(&a, "settings")?;
            app.store.lock().unwrap().set_settings(s)?;
            app.apply_limits();
            Value::Null
        }
        "probe" => {
            let on = app.connected();
            let list: Vec<Site> = app.store.lock().unwrap().sites().iter().filter(|s| is_lan(&s.host)).cloned().collect();
            let checks: Vec<_> = list.into_iter().map(|s| {
                let open = on.contains(&s.id);
                tokio::spawn(async move {
                    let ok = open || tokio::time::timeout(Duration::from_millis(1500), tokio::net::TcpStream::connect((s.host.as_str(), s.port))).await.is_ok_and(|r| r.is_ok())
                        || names::locate(&s).await != s.host;
                    (s.id, ok)
                })
            }).collect();
            let mut out = serde_json::Map::new();
            for c in checks { if let Ok((id, ok)) = c.await { out.insert(id, ok.into()); } }
            out.into()
        }

        "connect" => {
            let site = match a.get("quick") {
                Some(q) if q.is_object() => {
                    let mut s: Site = arg(&a, "quick")?;
                    s.temporary = true;
                    s.secret = None;
                    s
                }
                _ => { let id: String = arg(&a, "id")?; app.store.lock().unwrap().site(&id).ok_or("Ese dispositivo ya no está guardado.")? }
            };
            app.connect(site, arg(&a, "password")?).await?
        }
        "trust" => {
            let t: Trust = arg(&a, "trust")?;
            app.store.lock().unwrap().trust(&t.host, &t.fingerprint)?;
            Value::Null
        }
        "disconnect" => { app.disconnect(&arg::<String>(&a, "id")?).await; Value::Null }
        "remote" => { let op: Op = arg(&a, "op")?; json!(app.op(&arg::<String>(&a, "id")?, op).await?) }
        "erase" => app.erase(&arg::<String>(&a, "id")?, &arg::<String>(&a, "task")?, arg(&a, "paths")?).await?,
        "erase_cancel" => { if let Some(e) = app.erasing.lock().unwrap().get(&arg::<String>(&a, "task")?) { e.cancel(); } Value::Null }
        "home" => json!(app.session(&arg::<String>(&a, "id")?)?.home),

        "ls" => {
            let path: String = arg(&a, "path")?;
            block(move || { let (entries, hidden) = local::list(&path)?; Ok(json!({ "entries": entries, "hidden": hidden, "parent": local::parent(&path) })) }).await?
        }
        "drives" => json!(local::drives()),
        "space" => {
            let path: String = arg(&a, "path")?;
            if arg(&a, "local")? { block(move || Ok(json!(local::space(&path)))).await? } else { json!(app.space(&arg::<String>(&a, "id")?, &path).await?) }
        }
        "sizes" => { app.sizes(&arg::<String>(&a, "pane")?, &arg::<String>(&a, "id")?, arg(&a, "local")?, &arg::<String>(&a, "path")?, arg(&a, "names")?, arg(&a, "scan")?).await?; Value::Null }
        "mkdir" => { local::mkdir(&arg::<String>(&a, "dir")?, &arg::<String>(&a, "name")?)?; Value::Null }
        "rename" => { local::rename(&arg::<String>(&a, "path")?, &arg::<String>(&a, "name")?)?; Value::Null }
        "move" => { let p: Vec<String> = arg(&a, "paths")?; let dir: String = arg(&a, "dir")?; app.free(None, &p)?; block(move || local::relocate(&p, &dir)).await?; Value::Null }
        "trash" => { let p: Vec<String> = arg(&a, "paths")?; block(move || local::trash(&p)).await?; Value::Null }
        "reveal" => { local::reveal(&arg::<String>(&a, "path")?)?; Value::Null }

        "open" => { local::open(&arg::<String>(&a, "path")?)?; Value::Null }

        "enqueue" => json!(app.enqueue(&arg::<String>(&a, "id")?, arg(&a, "up")?, arg::<Vec<Item>>(&a, "items")?, &arg::<String>(&a, "dest")?, arg(&a, "policy")?)?),
        "relay" => json!(app.enqueue_relay(&arg::<String>(&a, "id")?, &arg::<String>(&a, "to")?, arg::<Vec<Item>>(&a, "items")?, &arg::<String>(&a, "dest")?, arg(&a, "policy")?)?),
        "queue" => { app.queue_action(&arg::<String>(&a, "action")?, &arg::<Option<Vec<u64>>>(&a, "ids")?.unwrap_or_default(), arg::<Option<String>>(&a, "policy")?.as_deref()); Value::Null }
        "update_check" => serde_json::to_value(block(update::check).await?).unwrap_or(Value::Null),
        "update_install" => { block(update::install).await?; Value::Null }
        "update_page" => { update::page()?; Value::Null }
        "queue_now" => app.snapshot(1.0),

        "edit" => { edit(app, arg(&a, "id")?, arg(&a, "path")?).await?; Value::Null }

        "import_scan" => {
            let (all, _) = scan(&app, arg(&a, "file")?).await?;
            all.into()
        }
        "import_apply" => {
            let pick: Vec<usize> = arg(&a, "pick")?;
            let (_, found) = scan(&app, arg(&a, "file")?).await?;
            let mut n = 0;
            for (i, f) in found.into_iter().enumerate().filter(|(i, _)| pick.contains(i)) {
                let _ = i;
                let mut site = f.site;
                site.id = new_id();
                site.secret = f.password.as_deref().and_then(secret::seal);
                app.store.lock().unwrap().put_site(site)?;
                n += 1;
            }
            json!({ "count": n, "sites": sites(&app) })
        }

        "pick_folder" => block(|| Ok(json!(rfd::FileDialog::new().pick_folder()))).await?,
        "pick_files" => block(|| Ok(json!(rfd::FileDialog::new().pick_files()))).await?,
        "pick_key" => block(|| Ok(json!(rfd::FileDialog::new().set_title("Elegí la clave privada").pick_file()))).await?,
        "pick_exe" => block(|| Ok(json!(rfd::FileDialog::new().add_filter("Programa", &["exe"]).pick_file()))).await?,
        "pick_xml" => block(|| Ok(json!(rfd::FileDialog::new().add_filter("FileZilla", &["xml"]).pick_file()))).await?,
        "pick_image" => block(|| {
            let Some(p) = rfd::FileDialog::new().add_filter("Imagen", &["png", "jpg", "jpeg", "webp", "ico", "gif", "bmp"]).pick_file() else { return Ok(Value::Null) };
            if std::fs::metadata(&p)?.len() > 12 << 20 { return Err("La imagen es demasiado grande (máximo 12 MB).".into()); }
            use base64::Engine;
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let mime = match ext.as_str() { "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "ico" => "image/x-icon", "gif" => "image/gif", "bmp" => "image/bmp", _ => "image/png" };
            Ok(json!(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(std::fs::read(p)?))))
        }).await?,
        _ => return Err("Pedido desconocido.".into()),
    })
}

/// Lee los servidores de FileZilla. A la interfaz no viaja ninguna contraseña.
async fn scan(app: &Arc<App>, file: Option<String>) -> Res<(Vec<Value>, Vec<filezilla::Found>)> {
    let mut found: Vec<filezilla::Found> = vec![];
    let paths = file.map(|f| vec![PathBuf::from(f)]).unwrap_or_else(filezilla::files);
    for p in paths {
        let text = std::fs::read_to_string(&p)?;
        let recent = p.file_name().is_some_and(|n| n == "recentservers.xml");
        for f in filezilla::parse(&text, if recent { "Recientes de FileZilla" } else { "" }) {
            if !found.iter().any(|o| same(&o.site, &f.site)) { found.push(f); }
        }
    }
    let have = app.store.lock().unwrap().sites().to_vec();
    let view = found.iter().map(|f| {
        let mut v = f.site.view();
        v["has_password"] = json!(f.password.is_some());
        v["locked"] = json!(f.locked);
        v["already"] = json!(have.iter().any(|s| same(s, &f.site)));
        v
    }).collect();
    Ok((view, found))
}
fn same(a: &Site, b: &Site) -> bool { a.host.eq_ignore_ascii_case(&b.host) && a.port == b.port && a.user == b.user }

/// Baja una copia, la abre en el editor y avisa (o sube) cada vez que se guarda.
async fn edit(app: Arc<App>, id: String, path: String) -> Res<()> {
    let dir = std::env::temp_dir().join("LapiFTP").join(new_id());
    tokio::fs::create_dir_all(&dir).await?;
    let name = split(&path).1.to_string();
    let file = dir.join(safe_name(&name));
    app.fetch(&id, &path, &file).await?;
    let settings = app.store.lock().unwrap().settings().clone();
    local::edit(&file, &settings.editor)?;
    tokio::spawn(async move {
        let stamp = |f: &PathBuf| std::fs::metadata(f).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        let mut last = stamp(&file);
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if app.session(&id).is_err() { break; }
            let now = stamp(&file);
            if now.is_none() || now == last { continue; }
            // Esperar a que el editor termine de escribir.
            tokio::time::sleep(Duration::from_millis(500)).await;
            if stamp(&file) != now { continue; }
            last = now;
            if !app.store.lock().unwrap().settings().edit_auto_upload { app.emit("edited", json!({ "name": name, "state": "kept", "local": file })); continue; }
            match app.send_back(&id, &file, &path).await {
                Ok(()) => app.emit("edited", json!({ "name": name, "state": "ok" })),
                Err(e) => { last = None; app.emit("edited", json!({ "name": name, "state": "error", "error": e.text(), "local": file })); tokio::time::sleep(Duration::from_secs(8)).await; }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_local_network_is_checked() {
        for h in ["192.168.0.4", "10.1.1.1", "consola", "nas.local", "127.0.0.1"] { assert!(super::is_lan(h), "{h}"); }
        for h in ["8.8.8.8", "ejemplo.com"] { assert!(!super::is_lan(h), "{h}"); }
    }
}
