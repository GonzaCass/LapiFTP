//! Sesiones abiertas y cola de transferencias.
use crate::{
    ftp::Log,
    model::*,
    net::{Limiter, Meter},
    remote::{Client, Op},
    secret,
    store::Store,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}, Arc, Mutex},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tokio::{fs, sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard}};

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

pub struct Session {
    pub site: Site,
    password: String,
    client: Arc<AsyncMutex<Option<Client>>>,
    pub home: String,
}

pub struct App {
    pub store: Mutex<Store>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// Conexiones de transferencia libres, para no reconectar por cada archivo.
    idle: Mutex<HashMap<String, Vec<(Client, Instant)>>>,
    /// Turno por equipo para conectarse: varios servidores chicos se confunden con dos conexiones a la vez.
    turns: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    pub queue: Mutex<Queue>,
    changed: Notify,
    dirty: AtomicBool,
    /// Archivo de la cola y su candado: con dos ventanas abiertas, solo la primera la guarda.
    saved: Option<(PathBuf, std::fs::File)>,
    writing: Mutex<()>,
    down: Arc<Limiter>,
    up: Arc<Limiter>,
    pub(crate) emit: Emit,
    /// Borrados en marcha.
    pub(crate) erasing: crate::erase::Erasing,
    /// Última medición pedida en cada panel: las anteriores se abandonan.
    scans: Mutex<HashMap<String, u64>>,
}

#[derive(Default)]
pub struct Queue { jobs: Vec<Job>, next: u64, paused: bool }

/// Lo que se guarda de cada transferencia sin terminar, para seguirla otro día.
#[derive(Serialize, Deserialize)]
struct Saved { site: String, up: bool, dir: bool, name: String, local: PathBuf, remote: String, size: u64, mtime: Option<i64>, done: u64, policy: String, partial: bool, #[serde(default)] error: Option<String>, #[serde(default)] to: Option<String>, #[serde(default)] target: String }

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State { Waiting, Running, Ask, Done, Skipped, Error }

struct Job {
    id: u64,
    site: String,
    up: bool,
    dir: bool,
    name: String,
    local: PathBuf,
    remote: String,
    /// De un dispositivo a otro: a cuál va y con qué ruta. `site` y `remote` son el origen, y `local` queda vacío.
    to: Option<String>,
    target: String,
    size: u64,
    mtime: Option<i64>,
    done: Arc<AtomicU64>,
    state: State,
    error: Option<String>,
    policy: String,
    /// Quedó un pedazo de este mismo trabajo: se puede continuar.
    partial: bool,
    tries: u8,
    after: Option<Instant>,
    cancel: Arc<Notify>,
    seen: (u64, f64),
    existing: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Item { pub path: String, #[serde(default)] pub dir: bool, #[serde(default)] pub size: u64, #[serde(default)] pub mtime: Option<i64> }

impl Job {
    fn uses(&self, site: &str) -> bool { self.site == site || self.to.as_deref() == Some(site) }
}

/// Una conexión prestada para transferir: propia, o la misma con la que se navega.
pub(crate) enum Lease { Own(Box<Client>), Shared(OwnedMutexGuard<Option<Client>>) }
impl Lease {
    pub(crate) fn shared(&self) -> bool { matches!(self, Lease::Shared(_)) }
    /// Cuántos archivos conviene borrar por pedido.
    pub(crate) fn batch(&self) -> usize { match self { Lease::Own(c) if matches!(**c, Client::Sftp(_)) => 16, _ => 1 } }
    /// La conexión se cortó: no se vuelve a usar.
    pub(crate) fn discard(self) { if let Lease::Shared(mut g) = self { *g = None; } }
    pub(crate) fn client(&mut self) -> &mut Client { match self { Lease::Own(c) => c, Lease::Shared(g) => g.as_mut().expect("conexión abierta") } }
}

enum Outcome { Done, Skipped, Ask(Value), Folder(Vec<Job>) }

impl App {
    pub fn new(store: Store, emit: Emit) -> Arc<Self> {
        let saved = lock_queue(store.folder());
        let queue = saved.as_ref().map(|(p, _)| load_queue(p, &store)).unwrap_or_default();
        let app = Arc::new(Self {
            store: Mutex::new(store), sessions: Default::default(), idle: Default::default(), turns: Default::default(), queue: Mutex::new(queue), saved, writing: Default::default(),
            changed: Notify::new(), dirty: AtomicBool::new(true), down: Default::default(), up: Default::default(), emit, erasing: Default::default(), scans: Default::default(),
        });
        app.apply_limits();
        app
    }

    pub fn apply_limits(&self) {
        let s = self.store.lock().unwrap().settings().clone();
        self.down.set(s.limit_down);
        self.up.set(s.limit_up);
        self.changed.notify_one();
    }

    /// Tareas de fondo: despachar la cola, avisar el avance y mantener vivas las conexiones.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                me.pump();
                tokio::select! { _ = me.changed.notified() => {}, _ = tokio::time::sleep(Duration::from_secs(1)) => {} }
            }
        });
        let me = self.clone();
        tokio::spawn(async move {
            let mut last = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let busy = me.queue.lock().unwrap().jobs.iter().any(|j| j.state == State::Running);
                if busy || me.dirty.swap(false, Relaxed) {
                    let v = me.snapshot(last.elapsed().as_secs_f64());
                    (me.emit)("queue", v);
                }
                last = Instant::now();
            }
        });
        // Guardado periódico, por si se corta la luz o Windows cierra el programa.
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let many = me.queue.lock().unwrap().jobs.len() > 5000;
                tokio::time::sleep(Duration::from_secs(if many { 30 } else { 4 })).await;
                let app = me.clone();
                let _ = tokio::task::spawn_blocking(move || app.save_queue()).await;
            }
        });
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let old: Vec<Client> = me.idle.lock().unwrap().values_mut().flat_map(|v| {
                    let (keep, drop): (Vec<_>, Vec<_>) = v.drain(..).partition(|(_, t)| t.elapsed() < Duration::from_secs(40));
                    *v = keep;
                    drop.into_iter().map(|(c, _)| c)
                }).collect();
                for c in old { c.quit().await; }
                let all: Vec<_> = me.sessions.lock().unwrap().values().cloned().collect();
                for s in all {
                    if let Ok(mut g) = s.client.try_lock() {
                        if let Some(c) = g.as_mut() {
                            if c.ping().await.is_err() { *g = None; me.log(&s.site.id, 'i', "La conexión se cortó por inactividad; se retoma cuando la uses"); }
                        }
                    };
                }
            }
        });
    }

    pub(crate) fn log(&self, site: &str, kind: char, text: &str) { (self.emit)("log", json!({ "site": site, "kind": kind.to_string(), "text": text })); }
    fn logger(self: &Arc<Self>, site: &str) -> Log {
        let (emit, site) = (self.emit.clone(), site.to_string());
        Arc::new(move |kind, text| emit("log", json!({ "site": site, "kind": kind.to_string(), "text": text })))
    }

    async fn dial(self: &Arc<Self>, site: &Site, password: &str) -> Res<(Client, String)> {
        let turn = self.turns.lock().unwrap().entry(site.endpoint()).or_default().clone();
        let _turn = turn.lock().await;
        let trusted = self.store.lock().unwrap().trusted(&site.endpoint());
        let r = tokio::time::timeout(Duration::from_secs(75), Client::connect(site, password, trusted, self.logger(&site.id))).await
            .unwrap_or_else(|_| Err(Fail::Lost("El servidor tardó demasiado en aceptar la conexión.".into())));
        if let Err(e) = &r { self.log(&site.id, '!', &e.text()); }
        r
    }

    pub async fn connect(self: &Arc<Self>, mut site: Site, password: Option<String>) -> Res<Value> {
        if site.host.trim().is_empty() { return Err("Falta la dirección del equipo.".into()); }
        let password = match password {
            Some(p) => p,
            None => match &site.secret {
                Some(s) => secret::open(s).ok_or_else(|| Fail::Login("No se pudo leer la contraseña guardada. Escribila de nuevo.".into()))?,
                None if site.auth == "ask" => return Err(Fail::Login("Escribí la contraseña para conectarte.".into())),
                None => String::new(),
            },
        };
        let host = crate::names::locate(&site).await;
        let moved = host != site.host;
        if moved {
            self.log(&site.id, 'i', &format!("{} cambió de dirección: ahora es {host}", site.hostname));
            site.host = host.clone();
        }
        let (mut client, home) = self.dial(&site, &password).await?;
        if moved && !site.temporary { self.store.lock().unwrap().moved(&site.id, &host); }
        let mut path = if site.remote_dir.trim().is_empty() { home.clone() } else { site.remote_dir.clone() };
        let entries = match client.list(&path).await {
            Ok(e) => e,
            Err(e) if path != home => { self.log(&site.id, '!', &format!("No se pudo abrir {path}: {}", e.text())); path = home.clone(); client.list(&path).await? }
            Err(e) => return Err(e),
        };
        let id = site.id.clone();
        if !site.temporary { self.store.lock().unwrap().touch(&id, chrono::Utc::now().timestamp()); }
        let old = self.sessions.lock().unwrap().insert(id.clone(), Arc::new(Session { site, password, client: Arc::new(AsyncMutex::new(Some(client))), home: home.clone() }));
        self.drop_idle(&id);
        drop(old);
        self.changed.notify_one();
        Ok(json!({ "path": path, "home": home, "entries": entries, "host": host }))
    }

    fn drop_idle(&self, id: &str) {
        let list = self.idle.lock().unwrap().remove(id).unwrap_or_default();
        tokio::spawn(async move { for (c, _) in list { c.quit().await; } });
    }

    pub async fn disconnect(&self, id: &str) {
        let s = self.sessions.lock().unwrap().remove(id);
        for e in self.erasing.lock().unwrap().values().filter(|e| e.site() == id) { e.cancel(); }
        {
            let mut q = self.queue.lock().unwrap();
            for j in q.jobs.iter().filter(|j| j.uses(id) && j.state == State::Running) { j.cancel.notify_one(); }
            q.jobs.retain(|j| !j.uses(id) || !matches!(j.state, State::Waiting | State::Ask));
        }
        self.dirty.store(true, Relaxed);
        self.drop_idle(id);
        if let Some(s) = s {
            if let Ok(mut g) = tokio::time::timeout(Duration::from_secs(3), s.client.lock()).await {
                if let Some(c) = g.take() { c.quit().await; }
            };
        }
    }

    pub fn session(&self, id: &str) -> Res<Arc<Session>> {
        self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| Fail::Lost("Este dispositivo no está conectado.".into()))
    }
    pub fn connected(&self) -> Vec<String> { self.sessions.lock().unwrap().keys().cloned().collect() }

    /// Falla si algo de `paths` (del dispositivo `site`, o de esta PC) todavía se está transfiriendo.
    pub fn free(&self, site: Option<&str>, paths: &[String]) -> Res<()> {
        let busy = self.queue.lock().unwrap().jobs.iter().filter(|j| matches!(j.state, State::Waiting | State::Running | State::Ask)).any(|j| {
            let under = |at: &str, p: &str| at == p || at.starts_with(&format!("{p}/"));
            paths.iter().any(|p| match site {
                Some(s) => (j.site == s && under(&j.remote, p)) || (j.to.as_deref() == Some(s) && under(&j.target, p)),
                None => j.to.is_none() && j.local.starts_with(p),
            })
        });
        if busy { return Err("Todavía se está transfiriendo. Esperá a que termine o cancelalo, y después probá de nuevo.".into()); }
        Ok(())
    }

    pub async fn op(self: &Arc<Self>, id: &str, op: Op) -> Res<Vec<Entry>> {
        if let Op::Move { paths, .. } = &op { self.free(Some(id), paths)?; }
        let s = self.session(id)?;
        let mut g = s.client.clone().lock_owned().await;
        let fresh = self.reopen(&s, &mut g).await?;
        let r = g.as_mut().unwrap().run(&op).await;
        if let Err(Fail::Lost(_)) = r {
            *g = None;
            // Solo se repite sola una lectura: repetir un borrado o un cambio de nombre a ciegas podría confundir.
            if matches!(op, Op::List { .. }) && !fresh {
                self.reopen(&s, &mut g).await?;
                return g.as_mut().unwrap().run(&op).await;
            }
        }
        if let Err(e) = &r { self.log(id, '!', &e.text()); }
        r
    }

    /// Reconecta si hace falta. Devuelve si la conexión es nueva.
    async fn reopen(self: &Arc<Self>, s: &Session, g: &mut Option<Client>) -> Res<bool> {
        if g.as_ref().is_some_and(|c| c.usable()) { return Ok(false); }
        *g = None;
        self.log(&s.site.id, 'i', "Reconectando…");
        *g = Some(self.dial(&s.site, &s.password).await?.0);
        Ok(true)
    }

    pub(crate) async fn lease(self: &Arc<Self>, id: &str) -> Res<Lease> {
        let s = self.session(id)?;
        if s.site.single_connection {
            let mut g = s.client.clone().lock_owned().await;
            self.reopen(&s, &mut g).await?;
            return Ok(Lease::Shared(g));
        }
        let free = self.idle.lock().unwrap().get_mut(id).and_then(|v| v.pop());
        if let Some((mut c, t)) = free {
            if c.usable() && (t.elapsed() < Duration::from_secs(5) || c.ping().await.is_ok()) { return Ok(Lease::Own(Box::new(c))); }
        }
        Ok(Lease::Own(Box::new(self.dial(&s.site, &s.password).await?.0)))
    }

    pub(crate) fn give_back(&self, id: &str, lease: Lease) {
        match lease {
            Lease::Own(c) if c.usable() && self.sessions.lock().unwrap().contains_key(id) => self.idle.lock().unwrap().entry(id.into()).or_default().push((*c, Instant::now())),
            Lease::Own(_) => {}
            Lease::Shared(mut g) => if !g.as_ref().is_some_and(|c| c.usable()) { *g = None },
        }
    }

    /// Saca de una carpeta a la conexión de navegación y cierra las que quedaron libres: hay servidores que no borran donde haya alguien parado.
    pub(crate) async fn step_out(&self, id: &str, to: &str) {
        self.drop_idle(id);
        let Ok(s) = self.session(id) else { return };
        let mut g = s.client.lock().await;
        if let Some(c) = g.as_mut().filter(|c| c.usable()) { c.hush(true); let r = c.leave(to).await; c.hush(false); if r.is_err() { *g = None; } }
    }

    // ---- Espacio y tamaños ----

    pub async fn space(self: &Arc<Self>, id: &str, path: &str) -> Res<Option<Space>> {
        let s = self.session(id)?;
        let mut g = s.client.clone().lock_owned().await;
        self.reopen(&s, &mut g).await?;
        let r = g.as_mut().unwrap().space(path).await;
        if let Err(Fail::Lost(_)) = r { *g = None; }
        r
    }

    /// Una carpeta por vez y soltando la conexión entre una y otra: navegar siempre pasa primero.
    async fn peek(self: &Arc<Self>, id: &str, path: &str) -> Res<Vec<Entry>> {
        let mut again = true;
        loop {
            let s = self.session(id)?;
            let mut g = s.client.clone().lock_owned().await;
            self.reopen(&s, &mut g).await?;
            let r = g.as_mut().unwrap().peek(path).await;
            if let Err(Fail::Lost(_)) = r {
                *g = None;
                if std::mem::take(&mut again) { continue; }
            }
            return r;
        }
    }

    /// Mide lo que ocupa cada carpeta de `path` y lo va avisando. Un pedido nuevo en el mismo panel abandona el anterior.
    pub async fn sizes(self: &Arc<Self>, pane: &str, id: &str, local: bool, path: &str, names: Vec<String>, scan: u64) -> Res<()> {
        let key = pane.to_string();
        self.scans.lock().unwrap().insert(key.clone(), scan);
        if names.is_empty() { return Ok(()); }
        let mut out = Report { app: self.clone(), key, id: id.into(), local, scan, sizes: Default::default(), at: Instant::now() };
        if local {
            let path = PathBuf::from(path);
            return tokio::task::spawn_blocking(move || {
                for name in names {
                    let (mut size, mut partial, mut dirs) = (0, false, vec![path.join(&name)]);
                    while let Some(dir) = dirs.pop() {
                        if !out.wanted() { return Ok(()); }
                        let Ok(list) = std::fs::read_dir(dir) else { partial = true; continue };
                        for e in list {
                            let Ok((e, m)) = e.and_then(|e| { let m = e.metadata()?; Ok((e, m)) }) else { partial = true; continue };
                            // Los enlaces no se siguen: lo que hay detrás está en otro lado.
                            if m.file_type().is_symlink() { continue; }
                            if m.is_dir() { dirs.push(e.path()) } else { size += m.len() }
                        }
                        out.put(&name, size, false, partial);
                    }
                    out.put(&name, size, true, partial);
                }
                out.send();
                Ok(())
            }).await.map_err(|_| Fail::Msg("Falló la operación.".into()))?;
        }
        for name in names {
            let (mut size, mut partial, mut seen, mut dirs) = (0u64, false, 0, vec![(join(path, &name), 0)]);
            while let Some((dir, depth)) = dirs.pop() {
                if !out.wanted() { return Ok(()); }
                match self.peek(id, &dir).await {
                    Ok(list) => for e in list {
                        if e.link { continue; }
                        if !e.dir { size = size.saturating_add(e.size); }
                        // Hay servidores que muestran un enlace como carpeta común y podría dar vueltas para siempre.
                        else if depth < 40 && seen < 200_000 { seen += 1; dirs.push((join(&dir, &e.name), depth + 1)); }
                        else { partial = true; }
                    },
                    Err(Fail::Msg(_)) => partial = true,
                    Err(e) => return Err(e),
                }
                out.put(&name, size, false, partial);
            }
            out.put(&name, size, true, partial);
        }
        out.send();
        Ok(())
    }

    // ---- Cola ----

    /// Escribe en el disco lo que falta. Las conexiones rápidas no se guardan: no hay a qué volver a conectarse.
    pub fn save_queue(&self) {
        let Some((path, _)) = &self.saved else { return };
        let _one = self.writing.lock().unwrap();
        let sites: std::collections::HashSet<String> = self.store.lock().unwrap().sites().iter().map(|s| s.id.clone()).collect();
        let list: Vec<Saved> = self.queue.lock().unwrap().jobs.iter()
            .filter(|j| sites.contains(&j.site) && j.to.as_ref().is_none_or(|t| sites.contains(t)) && !matches!(j.state, State::Done | State::Skipped) && j.error.as_deref() != Some(CANCELLED))
            .map(|j| Saved { site: j.site.clone(), up: j.up, dir: j.dir, name: j.name.clone(), local: j.local.clone(), remote: j.remote.clone(), size: j.size, mtime: j.mtime,
                done: j.done.load(Relaxed), policy: j.policy.clone(), partial: j.partial, error: if j.state == State::Error { j.error.clone() } else { None }, to: j.to.clone(), target: j.target.clone() }).collect();
        if list.is_empty() { let _ = std::fs::remove_file(path); return; }
        let Ok(raw) = serde_json::to_vec(&list) else { return };
        if std::fs::read(path).is_ok_and(|old| old == raw) { return; }
        let tmp = path.with_extension("nuevo");
        if std::fs::write(&tmp, raw).is_ok() { let _ = std::fs::rename(&tmp, path); }
    }

    /// Dispositivos con transferencias sin terminar, y cuántas tiene cada uno.
    pub fn pending(&self) -> HashMap<String, usize> {
        let mut out = HashMap::new();
        for j in self.queue.lock().unwrap().jobs.iter().filter(|j| j.state == State::Waiting) {
            *out.entry(j.site.clone()).or_default() += 1;
            if let Some(t) = j.to.as_ref().filter(|t| **t != j.site) { *out.entry(t.clone()).or_default() += 1; }
        }
        out
    }

    pub fn enqueue(&self, site: &str, up: bool, items: Vec<Item>, dest: &str, policy: Option<String>) -> Res<usize> {
        self.session(site)?;
        let policy = policy.unwrap_or_else(|| self.store.lock().unwrap().settings().conflict.clone());
        let jobs: Vec<Job> = items.into_iter().filter_map(|i| {
            let (local, remote, name) = if up {
                let name = Path::new(&i.path).file_name()?.to_string_lossy().into_owned();
                (PathBuf::from(&i.path), join(dest, &name), name)
            } else {
                let name = split(&i.path).1.to_string();
                (Path::new(dest).join(safe_name(&name)), i.path.clone(), name)
            };
            let meta = up.then(|| std::fs::metadata(&local).ok()).flatten();
            let (dir, size, mtime) = match &meta { Some(m) => (m.is_dir(), m.len(), modified(m)), None => (i.dir, i.size, i.mtime) };
            Some(new_job(site, up, dir, name, local, remote, if dir { 0 } else { size }, mtime, &policy))
        }).collect();
        let n = jobs.len();
        self.push(jobs);
        Ok(n)
    }

    /// De un dispositivo a otro, pasando por la memoria de esta PC. Sirve también para copiar entre discos del mismo.
    pub fn enqueue_relay(&self, from: &str, to: &str, items: Vec<Item>, dest: &str, policy: Option<String>) -> Res<usize> {
        let (a, b) = (self.session(from)?, self.session(to)?);
        if from == to && a.site.single_connection { return Err("Este dispositivo está configurado para usar una sola conexión, y para copiar adentro del mismo hacen falta dos. Podés cambiarlo editando el dispositivo.".into()); }
        let policy = policy.unwrap_or_else(|| self.store.lock().unwrap().settings().conflict.clone());
        // El mismo equipo puede estar guardado dos veces: escribir sobre el archivo que se está leyendo lo borraría.
        let twin = (&a.site.host, a.site.port) == (&b.site.host, b.site.port);
        let mut jobs = vec![];
        for i in items {
            let name = split(&i.path).1.to_string();
            if name.is_empty() { return Err("No se puede copiar la carpeta raíz entera.".into()); }
            let target = join(dest, &name);
            if twin && target.eq_ignore_ascii_case(&i.path) { return Err("Los dos paneles están en la misma carpeta del mismo dispositivo.".into()); }
            if twin && i.dir && target.to_lowercase().starts_with(&format!("{}/", i.path.to_lowercase())) { return Err("No se puede copiar una carpeta adentro de sí misma.".into()); }
            jobs.push(Job { to: Some(to.into()), target, ..new_job(from, false, i.dir, name, PathBuf::new(), i.path, if i.dir { 0 } else { i.size }, i.mtime, &policy) });
        }
        let n = jobs.len();
        self.push(jobs);
        Ok(n)
    }

    fn push(&self, jobs: Vec<Job>) {
        let mut q = self.queue.lock().unwrap();
        for mut j in jobs {
            // Un mismo destino no puede tener dos transferencias a la vez.
            if q.jobs.iter().any(|o| o.site == j.site && o.up == j.up && o.local == j.local && o.remote == j.remote && o.to == j.to && o.target == j.target && matches!(o.state, State::Waiting | State::Running | State::Ask)) { continue; }
            q.next += 1;
            j.id = q.next;
            q.jobs.push(j);
        }
        drop(q);
        self.dirty.store(true, Relaxed);
        self.changed.notify_one();
    }

    fn pump(self: &Arc<Self>) {
        let max = self.store.lock().unwrap().settings().max_transfers.clamp(1, 16);
        let limits: HashMap<String, usize> = self.sessions.lock().unwrap().iter()
            .map(|(k, s)| (k.clone(), if s.site.single_connection { 1 } else { s.site.max_transfers.clamp(1, 10) })).collect();
        let mut q = self.queue.lock().unwrap();
        if q.paused { return; }
        let mut running: HashMap<String, usize> = HashMap::new();
        for j in q.jobs.iter().filter(|j| j.state == State::Running) {
            *running.entry(j.site.clone()).or_default() += 1;
            if let Some(t) = &j.to { *running.entry(t.clone()).or_default() += 1; }
        }
        let mut total = q.jobs.iter().filter(|j| j.state == State::Running).count();
        let now = Instant::now();
        for j in q.jobs.iter_mut() {
            if total >= max { break; }
            if j.state != State::Waiting || j.after.is_some_and(|t| t > now) { continue; }
            let Some(limit) = limits.get(&j.site) else { continue };
            if running.get(&j.site).is_some_and(|n| n >= limit) { continue; }
            if let Some(t) = &j.to {
                let Some(limit) = limits.get(t) else { continue };
                if running.get(t).is_some_and(|n| n >= limit) { continue; }
                *running.entry(t.clone()).or_default() += 1;
            }
            *running.entry(j.site.clone()).or_default() += 1;
            total += 1;
            j.state = State::Running;
            j.error = None;
            j.cancel = Arc::new(Notify::new());
            tokio::spawn(self.clone().work(j.id));
        }
        self.dirty.store(true, Relaxed);
    }

    async fn work(self: Arc<Self>, id: u64) {
        let Some((site, to, cancel)) = self.queue.lock().unwrap().jobs.iter().find(|j| j.id == id).map(|j| (j.site.clone(), j.to.clone(), j.cancel.clone())) else { return };
        let result = tokio::select! {
            r = async {
                if let Some(to) = &to { return self.between(id, &site, to).await; }
                let mut lease = self.lease(&site).await?;
                let r = self.transfer(id, lease.client()).await;
                self.give_back(&site, lease);
                r
            } => Some(r),
            _ = cancel.notified() => None,
        };
        // Lo de adentro se encola antes de dar por recorrida la carpeta: así nunca se guarda una cola a medias.
        let result = match result {
            Some(Ok(Outcome::Folder(c))) => { self.push(c); Some(Ok(Outcome::Done)) }
            r => r,
        };
        {
            let mut q = self.queue.lock().unwrap();
            let paused = q.paused;
            if let Some(j) = q.jobs.iter_mut().find(|j| j.id == id) {
                match result {
                    // Pausado: sigue después desde donde quedó.
                    None if paused => { j.state = State::Waiting; }
                    None => { j.state = State::Error; j.error = Some(CANCELLED.into()); }
                    Some(Ok(Outcome::Done)) => { j.state = State::Done; j.done.store(j.size, Relaxed); }
                    Some(Ok(Outcome::Skipped)) => j.state = State::Skipped,
                    Some(Ok(Outcome::Ask(v))) => { j.state = State::Ask; j.existing = Some(v); }
                    Some(Ok(Outcome::Folder(_))) => {}
                    Some(Err(Fail::Lost(_))) if j.tries < 3 => { j.tries += 1; j.state = State::Waiting; j.after = Some(Instant::now() + Duration::from_secs(2 << j.tries)); }
                    Some(Err(e)) => { j.state = State::Error; j.error = Some(e.text()); }
                }
                if let (Some(to), State::Done) = (&j.to, j.state) { (self.emit)("transferred", json!({ "site": to, "up": true, "remote": split(&j.target).0 })); }
                else if j.state == State::Done && !j.dir { (self.emit)("transferred", json!({ "site": site, "up": j.up, "local": j.local.parent(), "remote": split(&j.remote).0 })); }
                else if j.dir && j.state == State::Done && j.up { (self.emit)("transferred", json!({ "site": site, "up": true, "remote": split(&j.remote).0 })); }
            }
            // Las carpetas ya recorridas no aportan nada en la lista.
            q.jobs.retain(|j| !(j.dir && j.state == State::Done));
        }
        self.dirty.store(true, Relaxed);
        self.changed.notify_one();
    }

    async fn transfer(&self, id: u64, c: &mut Client) -> Res<Outcome> {
        let (site, up, dir, local, remote, expected, mut mtime, done, policy, partial) = {
            let q = self.queue.lock().unwrap();
            let j = q.jobs.iter().find(|j| j.id == id).ok_or(CANCELLED)?;
            (j.site.clone(), j.up, j.dir, j.local.clone(), j.remote.clone(), j.size, j.mtime, j.done.clone(), j.policy.clone(), j.partial)
        };
        if dir { return self.folder(&site, up, &local, &remote, &policy, c).await; }
        let meter = Meter { done: done.clone(), limit: if up { self.up.clone() } else { self.down.clone() } };
        let mark = |f: &dyn Fn(&mut Job)| if let Some(j) = self.queue.lock().unwrap().jobs.iter_mut().find(|j| j.id == id) { f(j) };

        if up {
            let meta = fs::metadata(&local).await?;
            let size = meta.len();
            // Si el archivo cambió desde que se cortó, continuarlo mezclaría dos versiones: se manda entero.
            let same = size == expected && modified(&meta) == mtime;
            if !same { done.store(0, Relaxed); }
            let sent = done.load(Relaxed);
            mark(&|j| { j.size = size; j.mtime = modified(&meta); });
            let (mut target, mut at) = (remote.clone(), 0);
            let there = c.stored(&remote).await?;
            if let Some(old) = &there {
                if old.dir { return Err("En el destino hay una carpeta con ese nombre.".into()); }
                // Solo se continúa lo que mandó este mismo trabajo: si no llegó a salir nada, lo que hay es una versión anterior.
                if partial && sent > 0 && old.size <= size { at = old.size; }
                else if !partial {
                    match decide(&policy, size, modified(&meta), old.size, old.mtime) {
                        Decision::Write => {}
                        Decision::Resume => at = old.size,
                        Decision::Skip => return Ok(Outcome::Skipped),
                        Decision::Ask => return Ok(Outcome::Ask(json!({ "size": old.size, "mtime": old.mtime, "new_size": size, "new_mtime": modified(&meta) }))),
                        Decision::Rename => {
                            let (d, n) = split(&remote);
                            let names: Vec<String> = c.list(d).await?.into_iter().map(|e| e.name).collect();
                            target = join(d, &free_name(n, |n| names.iter().any(|x| x.eq_ignore_ascii_case(n))));
                        }
                    }
                }
            }
            mark(&|j| { j.partial = true; j.remote = target.clone(); });
            let mut f = fs::File::open(&local).await?;
            done.store(at, Relaxed);
            if at > 0 { use tokio::io::AsyncSeekExt; f.seek(std::io::SeekFrom::Start(at)).await?; }
            if at < size || size == 0 { c.upload(&target, at, &mut f, &meter).await?; }
            // Se comprueba lo que quedó en el servidor: algunos dicen «listo» con el disco lleno.
            if let Some(now) = c.stored(&target).await? { if now.size != size {
                // Una consola que no deja apagar la traducción de ejecutables: el tamaño que dice es el del programa descifrado.
                let path = local.clone();
                let shown = tokio::task::spawn_blocking(move || crate::ftp::unpacked_size(&mut std::fs::File::open(path).ok()?)).await.ok().flatten();
                if shown == Some(now.size) { self.log(&site, 'i', "Es un ejecutable de PlayStation: la consola muestra su tamaño descifrado, por eso no coincide con el de tu PC"); return Ok(Outcome::Done); }
                mark(&|j| j.partial = false); return Err(Fail::Msg(format!("Llegó incompleto: en el servidor hay {} de {} bytes.", now.size, size)));
            } }
            if let Some(t) = modified(&meta) { c.set_mtime(&target, t).await; }
            return Ok(Outcome::Done);
        }

        let mut size = expected;
        let mut target = local.clone();
        let mut at = 0;
        let mut direct = false;
        if !partial {
            if let Ok(old) = fs::metadata(&local).await {
                if old.is_dir() { return Err("En tu PC hay una carpeta con ese nombre.".into()); }
                match decide(&policy, size, mtime, old.len(), modified(&old)) {
                    Decision::Write => {}
                    Decision::Resume => { at = old.len(); direct = true; }
                    Decision::Skip => return Ok(Outcome::Skipped),
                    Decision::Ask => return Ok(Outcome::Ask(json!({ "size": old.len(), "mtime": modified(&old), "new_size": size, "new_mtime": mtime }))),
                    Decision::Rename => target = local.with_file_name(free_name(&local.file_name().unwrap_or_default().to_string_lossy(), |n| local.with_file_name(n).exists())),
                }
            }
        }
        if let Some(d) = target.parent() { fs::create_dir_all(d).await?; }
        // Se baja a un archivo aparte: si algo falla, el que ya tenías queda intacto.
        let part = if direct { target.clone() } else { let mut n = target.clone().into_os_string(); n.push(".lapiftp"); n.into() };
        if partial { at = fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0); }
        if partial && at > 0 {
            // Lo mismo al bajar: solo se continúa si el archivo del dispositivo sigue siendo el que era.
            if let Some(now) = c.stat(&remote).await? {
                if now.size != size || !same_time(now.mtime, mtime) {
                    fs::remove_file(&part).await?;
                    at = 0;
                    size = now.size;
                    mtime = now.mtime.or(mtime);
                    mark(&|j| { j.size = size; j.mtime = mtime; });
                }
            }
            if at > size { at = 0; }
        }
        mark(&|j| { j.partial = !direct; j.local = target.clone(); });
        let mut f = fs::OpenOptions::new().create(true).write(true).truncate(at == 0).open(&part).await?;
        if at > 0 { use tokio::io::AsyncSeekExt; f.seek(std::io::SeekFrom::End(0)).await?; }
        done.store(at, Relaxed);
        if at < size || size == 0 {
            if let Err(e) = c.download(&remote, at, &mut f, &meter).await {
                // Sin REST no se puede continuar: la próxima vez arranca de cero.
                if at > 0 && matches!(e, Fail::Msg(_)) { mark(&|j| j.partial = false); }
                return Err(e);
            }
        }
        f.sync_all().await?;
        let got = f.metadata().await?.len();
        drop(f);
        if got != size {
            let real = c.stat(&remote).await?.map(|e| e.size).unwrap_or(size);
            if got != real { mark(&|j| j.partial = false); return Err(Fail::Msg(format!("La descarga quedó incompleta: {got} de {real} bytes."))); }
            mark(&|j| j.size = got);
        }
        if !direct { fs::rename(&part, &target).await?; }
        if let Some(t) = mtime.filter(|t| *t > 0) {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&target) { let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(t as u64)); }
        }
        Ok(Outcome::Done)
    }

    /// Toma una conexión con cada dispositivo. Siempre en el mismo orden: si no, dos trabajos cruzados podrían esperarse para siempre.
    async fn between(self: &Arc<Self>, id: u64, from: &str, to: &str) -> Res<Outcome> {
        let (one, two) = if from <= to { (from, to) } else { (to, from) };
        let mut a = self.lease(one).await?;
        let mut b = match self.lease(two).await { Ok(b) => b, Err(e) => { self.give_back(one, a); return Err(e); } };
        let r = if from <= to { self.relay(id, a.client(), b.client()).await } else { self.relay(id, b.client(), a.client()).await };
        self.give_back(one, a);
        self.give_back(two, b);
        r
    }

    /// Lee de un dispositivo y escribe en el otro a la vez, sin pasar por el disco.
    async fn relay(&self, id: u64, src: &mut Client, dst: &mut Client) -> Res<Outcome> {
        let (site, to, dir, remote, mut target, mut size, mut mtime, done, policy, mut partial) = {
            let q = self.queue.lock().unwrap();
            let j = q.jobs.iter().find(|j| j.id == id).ok_or(CANCELLED)?;
            (j.site.clone(), j.to.clone(), j.dir, j.remote.clone(), j.target.clone(), j.size, j.mtime, j.done.clone(), j.policy.clone(), j.partial)
        };
        let mark = |f: &dyn Fn(&mut Job)| if let Some(j) = self.queue.lock().unwrap().jobs.iter_mut().find(|j| j.id == id) { f(j) };
        if dir {
            let list = src.list(&remote).await?;
            dst.ensure_dir(&target).await?;
            let mut out = vec![];
            for e in list {
                if e.link && e.dir { self.log(&site, 'i', &format!("Se omitió el enlace {}", join(&remote, &e.name))); continue; }
                out.push(Job { to: to.clone(), target: join(&target, &e.name), ..new_job(&site, false, e.dir, e.name.clone(), PathBuf::new(), join(&remote, &e.name), e.size, e.mtime, &policy) });
            }
            return Ok(Outcome::Folder(out));
        }
        if partial {
            // Si el original cambió desde que se cortó, continuarlo mezclaría dos versiones: se manda entero.
            let now = src.stat(&remote).await?.ok_or("El archivo ya no está en el dispositivo de origen.")?;
            if now.size != size || !same_time(now.mtime, mtime) {
                done.store(0, Relaxed);
                (size, mtime) = (now.size, now.mtime.or(mtime));
                mark(&|j| { j.size = size; j.mtime = mtime; });
            }
        }
        let sent = done.load(Relaxed);
        let mut at = 0;
        if let Some(old) = dst.stored(&target).await? {
            if old.dir { return Err("En el destino hay una carpeta con ese nombre.".into()); }
            if partial { if sent > 0 && old.size <= size { at = old.size; } }
            else {
                match decide(&policy, size, mtime, old.size, old.mtime) {
                    Decision::Write => {}
                    Decision::Resume => at = old.size,
                    Decision::Skip => return Ok(Outcome::Skipped),
                    Decision::Ask => return Ok(Outcome::Ask(json!({ "size": old.size, "mtime": old.mtime, "new_size": size, "new_mtime": mtime }))),
                    Decision::Rename => {
                        let (d, n) = split(&target);
                        let names: Vec<String> = dst.list(d).await?.into_iter().map(|e| e.name).collect();
                        target = join(d, &free_name(n, |n| names.iter().any(|x| x.eq_ignore_ascii_case(n))));
                    }
                }
            }
        } else { partial = false; }
        done.store(at, Relaxed);
        mark(&|j| { j.partial = true; j.target = target.clone(); });
        if at < size || size == 0 {
            let read = Meter { done: Default::default(), limit: self.down.clone() };
            let write = Meter { done: done.clone(), limit: self.up.clone() };
            let (mut tx, mut rx) = tokio::io::duplex(4 << 20);
            let failed = AtomicBool::new(false);
            let (got, put) = tokio::join!(
                async {
                    let r = src.download(&remote, at, &mut tx, &read).await;
                    failed.store(r.is_err(), Relaxed);
                    drop(tx);
                    r
                },
                async {
                    use tokio::io::AsyncReadExt;
                    // El destino se abre recién cuando llega algo: si el origen no se puede leer, lo que había queda como estaba.
                    let mut first = vec![0; 64 * 1024];
                    let n = rx.read(&mut first).await?;
                    if n == 0 && failed.load(Relaxed) { return Ok(()); }
                    let r = dst.upload(&target, at, &mut (&first[..n]).chain(&mut rx), &write).await;
                    drop(rx);
                    r
                }
            );
            // Si falla el destino, la lectura se corta sola: el motivo es el del destino.
            put?;
            if let Err(e) = got {
                // El origen no deja continuar: la próxima vez arranca de cero, pisando lo que este mismo trabajo dejó.
                if at > 0 && read.done.load(Relaxed) == 0 && matches!(e, Fail::Msg(_)) { mark(&|j| { j.partial = false; j.done.store(0, Relaxed); if partial { j.policy = "overwrite".into(); } }); }
                return Err(e);
            }
        }
        let got = done.load(Relaxed);
        if got != size {
            let real = src.stat(&remote).await?.map(|e| e.size).unwrap_or(size);
            if got != real { mark(&|j| j.partial = false); return Err(Fail::Msg(format!("La copia quedó incompleta: {got} de {real} bytes."))); }
            mark(&|j| j.size = got);
        }
        if let Some(now) = dst.stored(&target).await? { if now.size != got { mark(&|j| j.partial = false); return Err(Fail::Msg(format!("Llegó incompleto: en el destino hay {} de {got} bytes.", now.size))); } }
        if let Some(t) = mtime.filter(|t| *t > 0) { dst.set_mtime(&target, t).await; }
        Ok(Outcome::Done)
    }

    /// Recorre un nivel de carpeta: crea el destino y encola lo que hay adentro.
    async fn folder(&self, site: &str, up: bool, local: &Path, remote: &str, policy: &str, c: &mut Client) -> Res<Outcome> {
        let mut out = vec![];
        if up {
            c.ensure_dir(remote).await?;
            let mut rd = fs::read_dir(local).await?;
            while let Some(e) = rd.next_entry().await? {
                if e.file_type().await?.is_symlink() { self.log(site, 'i', &format!("Se omitió el enlace {}", e.path().display())); continue; }
                let m = e.metadata().await?;
                let name = e.file_name().to_string_lossy().into_owned();
                out.push(new_job(site, true, m.is_dir(), name.clone(), e.path(), join(remote, &name), if m.is_dir() { 0 } else { m.len() }, modified(&m), policy));
            }
        } else {
            fs::create_dir_all(local).await?;
            for e in c.list(remote).await? {
                if e.link && e.dir { self.log(site, 'i', &format!("Se omitió el enlace {}", join(remote, &e.name))); continue; }
                out.push(new_job(site, false, e.dir, e.name.clone(), local.join(safe_name(&e.name)), join(remote, &e.name), e.size, e.mtime, policy));
            }
        }
        Ok(Outcome::Folder(out))
    }

    pub fn queue_action(&self, action: &str, ids: &[u64], policy: Option<&str>) {
        let mut parts = vec![];
        {
            let mut q = self.queue.lock().unwrap();
            let hit = |j: &Job| ids.is_empty() || ids.contains(&j.id);
            match action {
                "pause" => { q.paused = true; for j in q.jobs.iter().filter(|j| j.state == State::Running) { j.cancel.notify_one(); } }
                "resume" => q.paused = false,
                "retry" => for j in q.jobs.iter_mut().filter(|j| hit(j) && j.state == State::Error) { j.state = State::Waiting; j.tries = 0; j.after = None; j.error = None; },
                "resolve" => {
                    let p = policy.unwrap_or("skip");
                    for j in q.jobs.iter_mut().filter(|j| hit(j) && j.state == State::Ask) { j.policy = p.into(); j.state = State::Waiting; j.existing = None; }
                    // Sin ids se aplica a todo lo que falta.
                    if ids.is_empty() { for j in q.jobs.iter_mut().filter(|j| matches!(j.state, State::Waiting | State::Running) && j.policy == "ask") { j.policy = p.into(); } }
                }
                "cancel" => {
                    for j in q.jobs.iter().filter(|j| hit(j)) {
                        if j.state == State::Running { j.cancel.notify_one(); }
                        if !j.up && j.to.is_none() && j.partial && matches!(j.state, State::Waiting | State::Error) { parts.push(j.local.clone()); }
                    }
                    // Lo terminado se saca de la lista solo si se pide por su nombre.
                    q.jobs.retain(|j| !(hit(j) && j.state != State::Running && (!ids.is_empty() || !matches!(j.state, State::Done | State::Skipped))));
                }
                "clear" => {
                    for j in q.jobs.iter().filter(|j| j.state == State::Error && !j.up && j.to.is_none() && j.partial) { parts.push(j.local.clone()); }
                    q.jobs.retain(|j| !matches!(j.state, State::Done | State::Skipped | State::Error));
                }
                _ => {}
            }
        }
        // Restos de descargas descartadas: solo archivos con la extensión propia.
        for p in parts { let mut n = p.into_os_string(); n.push(".lapiftp"); let _ = std::fs::remove_file(n); }
        self.dirty.store(true, Relaxed);
        self.changed.notify_one();
    }

    pub fn busy(&self) -> usize { self.queue.lock().unwrap().jobs.iter().filter(|j| matches!(j.state, State::Waiting | State::Running | State::Ask)).count() + self.erasing.lock().unwrap().len() }

    pub fn snapshot(&self, elapsed: f64) -> Value {
        let mut q = self.queue.lock().unwrap();
        let (mut speed, mut left, mut counts) = (0.0, 0u64, [0usize; 6]);
        for j in q.jobs.iter_mut() {
            counts[j.state as usize] += 1;
            let done = j.done.load(Relaxed);
            if j.state == State::Running {
                let now = done.saturating_sub(j.seen.0) as f64 / elapsed.max(0.05);
                j.seen = (done, if j.seen.1 == 0.0 { now } else { j.seen.1 * 0.75 + now * 0.25 });
                speed += j.seen.1;
            } else { j.seen = (done, 0.0); }
            if matches!(j.state, State::Waiting | State::Running | State::Ask) { left += j.size.saturating_sub(done); }
        }
        // Primero lo que está pasando; la lista se recorta para que miles de archivos no frenen la ventana.
        let mut order: Vec<&Job> = q.jobs.iter().collect();
        order.sort_by_key(|j| match j.state { State::Ask => (0, j.id as i64), State::Running => (1, j.id as i64), State::Error => (2, j.id as i64), State::Waiting => (3, j.id as i64), _ => (4, -(j.id as i64)) });
        let jobs: Vec<Value> = order.into_iter().take(300).map(|j| json!({
            "id": j.id, "site": j.site, "up": j.up, "dir": j.dir, "name": j.name, "local": j.local, "remote": j.remote, "to": j.to, "target": j.target, "size": j.size,
            "done": j.done.load(Relaxed), "state": j.state, "error": j.error, "speed": j.seen.1, "existing": j.existing, "tries": j.tries,
        })).collect();
        json!({ "jobs": jobs, "paused": q.paused, "speed": speed, "left": left, "waiting": counts[0], "running": counts[1], "ask": counts[2], "done": counts[3] + counts[4], "errors": counts[5] })
    }

    /// Baja un archivo a una carpeta temporal para editarlo.
    pub async fn fetch(self: &Arc<Self>, id: &str, path: &str, to: &Path) -> Res<()> {
        let mut lease = self.lease(id).await?;
        let meter = Meter { done: Default::default(), limit: Default::default() };
        let r = async { let mut f = fs::File::create(to).await?; lease.client().download(path, 0, &mut f, &meter).await }.await;
        self.give_back(id, lease);
        r
    }
    pub async fn send_back(self: &Arc<Self>, id: &str, from: &Path, path: &str) -> Res<()> {
        let mut lease = self.lease(id).await?;
        let meter = Meter { done: Default::default(), limit: Default::default() };
        let r = async { let mut f = fs::File::open(from).await?; lease.client().upload(path, 0, &mut f, &meter).await }.await;
        self.give_back(id, lease);
        if r.is_ok() { (self.emit)("transferred", json!({ "site": id, "up": true, "remote": split(path).0 })); }
        r
    }
    pub fn emit(&self, name: &str, v: Value) { (self.emit)(name, v) }
}

#[allow(clippy::too_many_arguments)]
const CANCELLED: &str = "Cancelada";

/// Reserva la cola para esta ventana. Al actualizar, la versión anterior puede tardar un momento en soltarla.
fn lock_queue(dir: &Path) -> Option<(PathBuf, std::fs::File)> {
    use std::os::windows::fs::OpenOptionsExt;
    let _ = std::fs::create_dir_all(dir);
    for i in 0..15 {
        if i > 0 { std::thread::sleep(Duration::from_millis(100)); }
        if let Ok(f) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).share_mode(0).open(dir.join("cola.lock")) { return Some((dir.join("cola.json"), f)); }
    }
    None
}

fn load_queue(path: &Path, store: &Store) -> Queue {
    let list: Vec<Saved> = std::fs::read(path).ok().and_then(|r| serde_json::from_slice(&r).ok()).unwrap_or_default();
    let mut q = Queue::default();
    for s in list.into_iter().filter(|s| store.site(&s.site).is_some() && s.to.as_ref().is_none_or(|t| store.site(t).is_some())) {
        q.next += 1;
        let mut j = new_job(&s.site, s.up, s.dir, s.name, s.local, s.remote, s.size, s.mtime, &s.policy);
        (j.id, j.partial, j.done, j.to, j.target) = (q.next, s.partial, Arc::new(AtomicU64::new(s.done)), s.to, s.target);
        if s.error.is_some() { (j.state, j.error) = (State::Error, s.error); }
        q.jobs.push(j);
    }
    q
}

/// La misma fecha, aunque el listado no traiga segundos o use otra zona horaria.
fn same_time(a: Option<i64>, b: Option<i64>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return true };
    if a % 86400 == 0 || b % 86400 == 0 { return true; }
    let d = (a - b).abs();
    d <= 26 * 3600 && (d % 900 <= 60 || d % 900 >= 840)
}

/// Junta los avances de una medición para no mandar miles de avisos.
struct Report { app: Arc<App>, key: String, id: String, local: bool, scan: u64, sizes: serde_json::Map<String, Value>, at: Instant }
impl Report {
    fn wanted(&self) -> bool { self.app.scans.lock().unwrap().get(&self.key) == Some(&self.scan) && self.app.session(&self.id).is_ok() }
    fn put(&mut self, name: &str, size: u64, done: bool, partial: bool) {
        self.sizes.insert(name.into(), json!({ "size": size, "done": done, "partial": partial }));
        if self.at.elapsed() > Duration::from_millis(250) { self.send(); }
    }
    fn send(&mut self) {
        self.at = Instant::now();
        (self.app.emit)("sizes", json!({ "site": self.id, "local": self.local, "scan": self.scan, "sizes": std::mem::take(&mut self.sizes) }));
    }
}

fn new_job(site: &str, up: bool, dir: bool, name: String, local: PathBuf, remote: String, size: u64, mtime: Option<i64>, policy: &str) -> Job {
    Job {
        id: 0, site: site.into(), up, dir, name, local, remote, to: None, target: String::new(), size, mtime, done: Default::default(), state: State::Waiting, error: None,
        policy: policy.into(), partial: false, tries: 0, after: None, cancel: Arc::new(Notify::new()), seen: (0, 0.0), existing: None,
    }
}

pub fn modified(m: &std::fs::Metadata) -> Option<i64> { Some(m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64) }

#[derive(Debug, PartialEq)]
enum Decision { Write, Skip, Resume, Rename, Ask }

/// Qué hacer cuando el destino ya existe.
fn decide(policy: &str, size: u64, mtime: Option<i64>, old_size: u64, old_mtime: Option<i64>) -> Decision {
    match policy {
        "overwrite" => Decision::Write,
        "skip" => Decision::Skip,
        "rename" => Decision::Rename,
        "newer" => match (mtime, old_mtime) {
            (Some(a), Some(b)) if a <= b + 2 && size == old_size => Decision::Skip,
            (Some(a), Some(b)) if a < b => Decision::Skip,
            _ => Decision::Write,
        },
        "resume" if old_size < size => Decision::Resume,
        "resume" if old_size == size => Decision::Skip,
        "resume" => Decision::Write,
        _ => Decision::Ask,
    }
}

fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name, "") };
    (1..).map(|n| format!("{stem} ({n}){ext}")).find(|n| !taken(n)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conflicts() {
        assert_eq!(decide("newer", 5, Some(100), 5, Some(99)), Decision::Skip);
        assert_eq!(decide("newer", 6, Some(100), 5, Some(50)), Decision::Write);
        assert_eq!(decide("newer", 6, Some(10), 5, Some(50)), Decision::Skip);
        assert_eq!(decide("resume", 10, None, 4, None), Decision::Resume);
        assert_eq!(decide("resume", 10, None, 10, None), Decision::Skip);
        assert_eq!(decide("ask", 1, None, 1, None), Decision::Ask);
        assert_eq!(free_name("a.tar.gz", |n| n == "a.tar (1).gz"), "a.tar (2).gz");
        assert_eq!(free_name(".env", |_| false), ".env (1)");
    }
}

/// Pruebas contra servidores reales: `python tests/servers.py CARPETA` y después
/// `LAPIFTP_TEST=CARPETA cargo test -- --ignored`.
#[cfg(test)]
mod live {
    use super::*;

    struct Rig { app: Arc<App>, root: PathBuf, tmp: tempfile::TempDir }
    fn rig() -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let app = App::new(Store::load(tmp.path().join("cfg")), Arc::new(|n, v| if n == "log" { println!("{} {}", v["kind"].as_str().unwrap(), v["text"].as_str().unwrap()) }));
        app.start();
        Rig { app, root: std::env::var_os("LAPIFTP_TEST").expect("LAPIFTP_TEST").into(), tmp }
    }
    fn site(port: u16, protocol: Protocol) -> Site {
        Site { id: format!("s{port}"), name: "p".into(), host: "127.0.0.1".into(), port, protocol, user: "lapi".into(), auth: "password".into(), encoding: "auto".into(), max_transfers: 3, temporary: true, ..Default::default() }
    }
    impl Rig {
        async fn open(&self, s: Site) -> Value {
            match self.app.connect(s.clone(), Some("prueba".into())).await {
                Err(Fail::Trust(t)) => {
                    assert!(t.previous.is_none());
                    self.app.store.lock().unwrap().trust(&t.host, &t.fingerprint).unwrap();
                    self.app.connect(s, Some("prueba".into())).await.unwrap()
                }
                r => { assert!(matches!(s.protocol, Protocol::Ftp | Protocol::Auto), "tenía que pedir confirmar la identidad"); r.unwrap() }
            }
        }
        async fn wait(&self) -> Value {
            for _ in 0..300 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let q = self.app.snapshot(1.0);
                if q["waiting"] == 0 && q["running"] == 0 { return q; }
            }
            panic!("la cola no terminó: {}", self.app.snapshot(1.0));
        }
        async fn ls(&self, id: &str, p: &str) -> Vec<String> {
            let mut v: Vec<String> = self.app.op(id, Op::List { path: p.into() }).await.unwrap().into_iter().map(|e| e.name).collect();
            v.sort();
            v
        }
    }
    fn item(p: &Path) -> Item { Item { path: p.to_string_lossy().into_owned(), dir: false, size: 0, mtime: None } }

    async fn full(s: Site) {
        let r = rig();
        let id = s.id.clone();
        let server = r.root.join(if s.port % 1000 == 124 { s.port + 1 } else { s.port }.to_string());
        let _ = std::fs::remove_dir_all(server.join("prueba"));
        let bad = r.app.connect(s.clone(), Some("mal".into())).await;
        assert!(matches!(bad, Err(Fail::Login(_) | Fail::Trust(_))), "{bad:?}");
        r.open(s.clone()).await;
        let op = |o| r.app.op(&id, o);
        op(Op::Mkdir { path: "/prueba".into() }).await.unwrap();

        // Subir una carpeta con subcarpetas, un archivo vacío, acentos y uno grande.
        let src = r.tmp.path().join("ñandú y más");
        std::fs::create_dir_all(src.join("sub/otra")).unwrap();
        let big: Vec<u8> = (0..5_000_003u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(src.join("grande.bin"), &big).unwrap();
        std::fs::write(src.join("vacio.txt"), "").unwrap();
        for i in 0..12 { std::fs::write(src.join(format!("sub/{i}.txt")), format!("archivo {i}")).unwrap(); }
        std::fs::write(src.join("sub/otra/año #1 'x'.txt"), "hola").unwrap();
        r.app.enqueue(&id, true, vec![item(&src)], "/prueba", None).unwrap();
        let q = r.wait().await;
        assert_eq!((q["errors"].as_u64(), q["ask"].as_u64(), q["done"].as_u64()), (Some(0), Some(0), Some(15)), "{q}");
        assert_eq!(std::fs::read(server.join("prueba/ñandú y más/grande.bin")).unwrap(), big);
        assert_eq!(r.ls(&id, "/prueba/ñandú y más").await, ["grande.bin", "sub", "vacio.txt"]);
        assert_eq!(r.ls(&id, "/prueba/ñandú y más/sub/otra").await, ["año #1 'x'.txt"]);

        // Bajarla y comparar.
        let dst = r.tmp.path().join("baja");
        r.app.enqueue(&id, false, vec![Item { path: "/prueba/ñandú y más".into(), dir: true, size: 0, mtime: None }], &dst.to_string_lossy(), None).unwrap();
        let q = r.wait().await;
        assert_eq!(q["errors"], 0, "{q}");
        assert_eq!(std::fs::read(dst.join("ñandú y más/grande.bin")).unwrap(), big);
        assert_eq!(std::fs::read_to_string(dst.join("ñandú y más/sub/otra/año #1 'x'.txt")).unwrap(), "hola");
        assert!(!dst.join("ñandú y más/grande.bin.lapiftp").exists());

        // Conflictos: preguntar, renombrar y continuar una transferencia cortada.
        let remote = "/prueba/ñandú y más/grande.bin";
        let file = |size| vec![Item { path: remote.into(), dir: false, size, mtime: None }];
        let one = r.tmp.path().join("uno");
        std::fs::create_dir_all(&one).unwrap();
        std::fs::write(one.join("grande.bin"), &big[..1_000_000]).unwrap();
        r.app.enqueue(&id, false, file(big.len() as u64), &one.to_string_lossy(), None).unwrap();
        assert_eq!(r.wait().await["ask"], 1);
        assert_eq!(std::fs::metadata(one.join("grande.bin")).unwrap().len(), 1_000_000, "no se toca sin preguntar");
        r.app.queue_action("resolve", &[], Some("resume"));
        let q = r.wait().await;
        assert_eq!(q["errors"], 0, "{q}");
        assert_eq!(std::fs::read(one.join("grande.bin")).unwrap(), big);
        r.app.enqueue(&id, false, file(big.len() as u64), &one.to_string_lossy(), Some("rename".into())).unwrap();
        r.wait().await;
        assert!(one.join("grande (1).bin").exists());
        std::fs::write(server.join("prueba/ñandú y más/grande.bin"), &big[..2_000_000]).unwrap();
        r.app.enqueue(&id, true, vec![item(&src.join("grande.bin"))], "/prueba/ñandú y más", Some("resume".into())).unwrap();
        let q = r.wait().await;
        assert_eq!(q["errors"], 0, "{q}");
        assert_eq!(std::fs::read(server.join("prueba/ñandú y más/grande.bin")).unwrap(), big);

        // Cambiar nombre sin pisar, errores claros y borrar todo.
        op(Op::Rename { from: "/prueba/ñandú y más/vacio.txt".into(), to: "/prueba/movido.txt".into() }).await.unwrap();
        op(Op::Mkdir { path: "/prueba/x".into() }).await.unwrap();
        assert!(op(Op::Rename { from: "/prueba/x".into(), to: "/prueba/movido.txt".into() }).await.is_err());
        let mv = |paths: &[&str], dir: &str| op(Op::Move { paths: paths.iter().map(|p| p.to_string()).collect(), dir: dir.into() });
        mv(&["/prueba/ñandú y más", "/prueba/movido.txt"], "/prueba/x").await.unwrap();
        assert_eq!(r.ls(&id, "/prueba/x").await, ["movido.txt", "ñandú y más"]);
        assert_eq!(std::fs::read(server.join("prueba/x/ñandú y más/grande.bin")).unwrap(), big);
        assert!(mv(&["/prueba/x"], "/prueba/x/ñandú y más").await.is_err());
        std::fs::write(server.join("prueba/movido.txt"), "otro").unwrap();
        assert!(mv(&["/prueba/x/ñandú y más", "/prueba/x/movido.txt"], "/prueba").await.is_err());
        assert_eq!(r.ls(&id, "/prueba/x").await, ["movido.txt", "ñandú y más"], "si uno choca no se mueve ninguno");
        std::fs::remove_file(server.join("prueba/movido.txt")).unwrap();
        mv(&["/prueba/x/ñandú y más", "/prueba/x/movido.txt"], "/prueba").await.unwrap();
        assert!(op(Op::List { path: "/no-existe".into() }).await.is_err());
        assert!(r.app.erase(&id, "t", vec![crate::remote::Target { path: "/".into(), dir: true }]).await.is_err());
        assert_eq!(r.ls(&id, "/prueba").await, ["movido.txt", "x", "ñandú y más"]);
        let v = r.app.erase(&id, "t", vec![crate::remote::Target { path: "/prueba".into(), dir: true }]).await.unwrap();
        assert_eq!((v["failed"].as_u64(), v["gone"].as_u64()), (Some(0), v["found"].as_u64()), "{v}");
        assert!(!server.join("prueba").exists());
        r.app.disconnect(&id).await;
        assert!(op(Op::List { path: "/".into() }).await.is_err());
    }

    /// Pasar de IP a nombre no vuelve a preguntar la identidad, y si la IP cambia la encuentra y la anota.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn by_name() {
        let r = rig();
        let mut s = site(2222, Protocol::Sftp);
        s.temporary = false;
        let save = |s: &Site| { let mut v = serde_json::to_value(s).unwrap(); v["password"] = "prueba".into(); json!({ "site": v }) };
        crate::ipc::handle(r.app.clone(), "site_save", save(&s)).await.unwrap();
        r.open(s.clone()).await;
        r.app.disconnect(&s.id).await;
        s.hostname = "localhost".into();
        crate::ipc::handle(r.app.clone(), "site_save", save(&s)).await.unwrap();
        crate::ipc::handle(r.app.clone(), "connect", json!({ "id": s.id })).await.unwrap();
        r.app.disconnect(&s.id).await;
        s.host = "127.0.0.9".into();
        crate::ipc::handle(r.app.clone(), "site_save", save(&s)).await.unwrap();
        let v = crate::ipc::handle(r.app.clone(), "connect", json!({ "id": s.id })).await.unwrap();
        assert_eq!(v["host"], "127.0.0.1");
        assert_eq!(r.app.store.lock().unwrap().site(&s.id).unwrap().host, "127.0.0.1");
    }
    /// Borra miles de archivos: avisa el avance, deja navegar mientras tanto, se puede cancelar y lo que falla no frena al resto.
    async fn erases(s: Site) {
        let r = rig();
        let id = s.id.clone();
        let home = r.root.join(s.port.to_string()).join("borrar");
        let _ = std::fs::remove_dir_all(&home);
        let fill = |n: usize| for d in 0..n { let p = home.join(format!("muchos/c{d}/ñ sub")); std::fs::create_dir_all(&p).unwrap(); for f in 0..50 { std::fs::write(p.join(format!("{f} a.bin")), "x").unwrap(); } };
        fill(30);
        std::fs::write(home.join("suelto.txt"), "x").unwrap();
        std::fs::write(home.join("queda.txt"), "x").unwrap();
        r.open(s).await;
        let seen: Arc<Mutex<Vec<Value>>> = Default::default();
        let got = seen.clone();
        let app = App::new(Store::load(r.tmp.path().join("otro")), Arc::new(move |n, v| if n == "erase" { got.lock().unwrap().push(v) }));
        app.sessions.lock().unwrap().extend(r.app.sessions.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())));
        let end = app.session(&id).unwrap().site.endpoint();
        let print = r.app.store.lock().unwrap().trusted(&end);
        if let Some(p) = print { app.store.lock().unwrap().trust(&end, &p).unwrap(); }
        let t = |p: &str, dir| crate::remote::Target { path: p.into(), dir };
        // 30 carpetas con una adentro, 1500 archivos, la de arriba y el suelto.
        let total = 30 * 2 + 1500 + 1 + 1;
        let at = Instant::now();
        let (v, slow) = tokio::join!(app.erase(&id, "1", vec![t("/borrar/muchos", true), t("/borrar/suelto.txt", false)]), async {
            let mut slow = Duration::ZERO;
            for _ in 0..5 { tokio::time::sleep(Duration::from_millis(60)).await; let a = Instant::now(); app.op(&id, Op::List { path: "/borrar".into() }).await.unwrap(); slow = slow.max(a.elapsed()); }
            assert!(app.erase(&id, "2", vec![t("/borrar/muchos/c1", true)]).await.is_err() || !home.join("muchos").exists(), "no se borra dos veces lo mismo");
            slow
        });
        println!("i borró {total} en {:?}; lo que más esperó la navegación: {slow:?}", at.elapsed());
        let v = v.unwrap();
        assert_eq!(v, json!({ "found": total, "gone": total, "cancelled": false, "failed": 0, "error": null }));
        assert!(slow < Duration::from_secs(3), "navegar quedó trabado {slow:?}");
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1, "queda solo lo que no se pidió borrar");
        let list = std::mem::take(&mut *seen.lock().unwrap());
        assert!(list.len() > 1 && list.last().unwrap()["over"] == true && list.windows(2).all(|w| w[0]["gone"].as_u64() <= w[1]["gone"].as_u64()), "{list:?}");

        // Cancelar corta enseguida, no borra lo que no llegó a borrar y la conexión sigue sirviendo.
        fill(30);
        let (v, ()) = tokio::join!(app.erase(&id, "3", vec![t("/borrar/muchos", true)]), async {
            for _ in 0..2000 { tokio::time::sleep(Duration::from_millis(5)).await; let e = app.erasing.lock().unwrap().get("3").cloned(); if let Some(e) = e { if e.progress() > 40 { e.cancel(); break; } } }
        });
        let v = v.unwrap();
        assert_eq!(v["cancelled"], true, "{v}");
        assert!(v["gone"].as_u64().unwrap() < 1500 && home.join("muchos").exists(), "{v}");
        app.op(&id, Op::List { path: "/borrar".into() }).await.unwrap();

        // Un archivo que no se puede borrar: se borra todo lo demás y se dice cuál fue.
        let held = home.join("muchos/c29/ñ sub/trabado.bin");
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        std::fs::write(&held, "x").unwrap();
        let lock = { use std::os::windows::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).share_mode(1).open(&held).unwrap() };
        let v = app.erase(&id, "4", vec![t("/borrar/muchos", true)]).await.unwrap();
        assert_eq!(v["failed"], 1, "{v}");
        assert!(v["error"].as_str().unwrap().contains("trabado.bin"), "{v}");
        assert!(held.exists() && std::fs::read_dir(home.join("muchos")).unwrap().count() == 1, "{v}");
        drop(lock);
        let v = app.erase(&id, "5", vec![t("/borrar/muchos", true)]).await.unwrap();
        assert_eq!((v["failed"].as_u64(), home.join("muchos").exists()), (Some(0), false), "{v}");
        let _ = std::fs::remove_dir_all(&home);
    }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn erase_ftp() { erases(site(2121, Protocol::Ftp)).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn erase_console() { erases(Site { single_connection: true, ..site(2122, Protocol::Ftp) }).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn erase_ps5() { erases(Site { max_transfers: 2, ..site(2127, Protocol::Ftp) }).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn erase_sftp() { erases(site(2222, Protocol::Sftp)).await }
    /// Mide carpetas, abandona lo que ya no hace falta y pregunta el espacio.
    async fn measures(s: Site, free: Option<Space>) {
        let r = rig();
        let id = s.id.clone();
        let home = r.root.join(s.port.to_string()).join("medir");
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("a/b/ñ c")).unwrap();
        std::fs::create_dir_all(home.join("vacía")).unwrap();
        std::fs::write(home.join("a/1"), vec![0; 1000]).unwrap();
        std::fs::write(home.join("a/b/2"), vec![0; 70_000]).unwrap();
        std::fs::write(home.join("a/b/ñ c/3"), vec![0; 5]).unwrap();
        r.open(s).await;
        let seen: Arc<Mutex<Vec<Value>>> = Default::default();
        let got = seen.clone();
        // El motor de la prueba no guarda los avisos: se mira con otro que comparte la sesión.
        let app = App::new(Store::load(r.tmp.path().join("otro")), Arc::new(move |n, v| if n == "sizes" { got.lock().unwrap().push(v) }));
        app.sessions.lock().unwrap().extend(r.app.sessions.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())));
        let names = || vec!["a".to_string(), "vacía".into(), "no está".into()];
        let ends = |seen: &Mutex<Vec<Value>>| { let mut all = serde_json::Map::new(); for v in seen.lock().unwrap().drain(..) { all.extend(v["sizes"].as_object().unwrap().clone()); } Value::Object(all) };
        let want = json!({ "a": { "size": 71_005, "done": true, "partial": false }, "vacía": { "size": 0, "done": true, "partial": false }, "no está": { "size": 0, "done": true, "partial": true } });
        app.sizes("p", &id, false, "/medir", names(), 1).await.unwrap();
        assert_eq!(ends(&seen), want);
        app.sizes("p", &id, true, &home.to_string_lossy(), names(), 1).await.unwrap();
        assert_eq!(ends(&seen), want);
        // Un pedido vacío abandona el que está en marcha.
        let (one, two) = tokio::join!(app.sizes("p", &id, false, "/medir", names(), 2), app.sizes("p", &id, false, "/medir", vec![], 3));
        (one.unwrap(), two.unwrap());
        assert_eq!(ends(&seen), json!({}));
        assert_eq!(app.space(&id, "/medir").await.unwrap(), free);
        assert!(crate::local::space("C:\\").is_some_and(|s| s.free > 0 && s.total.unwrap() > s.free));
        let _ = std::fs::remove_dir_all(&home);
    }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn measure_ftp() { measures(site(2121, Protocol::Ftp), Some(Space { free: 123_456_789, total: None })).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn measure_console() { measures(Site { single_connection: true, ..site(2122, Protocol::Ftp) }, None).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn measure_ps3() { measures(site(2126, Protocol::Ftp), Some(Space { free: 129_385_889_792, total: None })).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn measure_sftp() { measures(site(2222, Protocol::Sftp), Some(Space { free: 4096 * 250, total: Some(4096 * 1000) })).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn ftp() { full(site(2121, Protocol::Auto)).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn console_like() { full(Site { single_connection: true, ..site(2122, Protocol::Ftp) }).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn ftpes() { full(site(2123, Protocol::Ftpes)).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn ftps_implicit() { full(site(std::env::var("LAPIFTP_TLS").ok().and_then(|p| p.parse().ok()).unwrap_or(2124), Protocol::Ftps)).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn sftp() { full(site(2222, Protocol::Sftp)).await }

    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn active_mode_and_key() {
        let r = rig();
        r.open(Site { id: "a".into(), active_mode: true, ..site(2121, Protocol::Ftp) }).await;
        r.ls("a", "/").await;
        let key = r.root.parent().unwrap().join("clave").to_string_lossy().into_owned();
        let s = Site { id: "k".into(), auth: "key".into(), key_path: key, ..site(2222, Protocol::Sftp) };
        if let Err(Fail::Trust(t)) = r.app.connect(s.clone(), Some("frase".into())).await { r.app.store.lock().unwrap().trust(&t.host, &t.fingerprint).unwrap(); }
        assert!(matches!(r.app.connect(s.clone(), None).await, Err(Fail::Login(_))));
        r.app.connect(s, Some("frase".into())).await.unwrap();
        // Si la identidad cambia, se avisa con la anterior.
        r.app.store.lock().unwrap().trust("127.0.0.1:2222", "SHA256:otra").unwrap();
        match r.app.connect(site(2222, Protocol::Sftp), Some("prueba".into())).await { Err(Fail::Trust(t)) => assert_eq!(t.previous.as_deref(), Some("SHA256:otra")), o => panic!("{o:?}") }
    }

    /// Un comando opcional que el servidor no tiene no se muestra como error ni se vuelve a pedir.
    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn no_mdtm() {
        let mut r = rig();
        let said: Arc<Mutex<Vec<String>>> = Default::default();
        let keep = said.clone();
        r.app = App::new(Store::load(r.tmp.path().join("cfg2")), Arc::new(move |n, v| if n == "log" { let l = format!("{} {}", v["kind"].as_str().unwrap(), v["text"].as_str().unwrap()); println!("{l}"); keep.lock().unwrap().push(l); }));
        r.app.start();
        r.open(Site { id: "m".into(), single_connection: true, ..site(2127, Protocol::Auto) }).await;
        let from = r.tmp.path().join("eboot.bin");
        for round in 0..3u8 {
            let data = vec![round; 300_000];
            std::fs::write(&from, &data).unwrap();
            r.app.enqueue("m", true, vec![Item { path: from.to_string_lossy().into_owned(), dir: false, size: 0, mtime: None }], "/", Some("overwrite".into())).unwrap();
            assert_eq!(r.wait().await["errors"], 0);
            assert_eq!(std::fs::read(r.root.join("2127/eboot.bin")).unwrap(), data);
        }
        let said = said.lock().unwrap();
        let bad: Vec<_> = said.iter().filter(|l| l.starts_with("< 5")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(said.iter().filter(|l| l.starts_with("> MDTM")).count(), 1);
    }

    /// Un SELF chico: su programa descifrado mide 300.000 bytes y el archivo, menos.
    fn fake_self(fill: u8) -> Vec<u8> {
        let mut b = vec![fill; 200_000];
        b[..32 + 64 + 56].fill(0);
        b[..4].copy_from_slice(&[0x54, 0x14, 0xF5, 0xEE]);
        b[32..36].copy_from_slice(b"\x7fELF");
        b[32 + 32] = 64;
        b[32 + 56] = 1;
        b[96 + 32..96 + 40].copy_from_slice(&300_000u64.to_le_bytes());
        b
    }

    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn console_self() {
        // 2127 deja apagar la traducción; 2128 no tiene el comando; 2129 la trae apagada.
        for port in [2127, 2128, 2129] { for single in [true, false] {
            let r = rig();
            let id = format!("e{port}");
            r.open(Site { id: id.clone(), single_connection: single, ..site(port, Protocol::Auto) }).await;
            let _ = std::fs::remove_file(r.root.join(format!("{port}/libc.prx")));
            let from = r.tmp.path().join("libc.prx");
            for round in 1..3u8 {
                let data = fake_self(round);
                std::fs::write(&from, &data).unwrap();
                r.app.enqueue(&id, true, vec![item(&from)], "/", Some("overwrite".into())).unwrap();
                let q = r.wait().await;
                assert_eq!(q["errors"], 0, "{port}: {q}");
                assert_eq!(std::fs::read(r.root.join(format!("{port}/libc.prx"))).unwrap(), data);
                // Navegar sigue mostrando lo mismo que antes de subir.
                let shown = r.app.op(&id, Op::List { path: "/".into() }).await.unwrap().into_iter().find(|e| e.name == "libc.prx").unwrap().size;
                assert_eq!(shown, if port == 2129 { shown } else { 300_000 });
            }
        } }
    }

    /// Si la consola guarda de menos, el error tiene que seguir apareciendo.
    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn console_short() {
        let r = rig();
        r.open(Site { id: "c".into(), ..site(2130, Protocol::Auto) }).await;
        let from = r.tmp.path().join("corto.prx");
        std::fs::write(&from, fake_self(9)).unwrap();
        r.app.enqueue("c", true, vec![item(&from)], "/", Some("overwrite".into())).unwrap();
        assert_eq!(r.wait().await["errors"], 1);
    }

    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn pause_and_cancel() {
        let r = rig();
        r.open(Site { id: "p".into(), ..site(2121, Protocol::Ftp) }).await;
        let big: Vec<u8> = (0..6_000_000u32).map(|i| (i % 249) as u8).collect();
        std::fs::write(r.root.join("2121/pausa.bin"), &big).unwrap();
        r.app.down.set(2000);
        let it = || vec![Item { path: "/pausa.bin".into(), dir: false, size: big.len() as u64, mtime: None }];
        r.app.enqueue("p", false, it(), &r.tmp.path().to_string_lossy(), None).unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;
        r.app.queue_action("pause", &[], None);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let part = r.tmp.path().join("pausa.bin.lapiftp");
        let at = std::fs::metadata(&part).unwrap().len();
        assert!(at > 500_000 && at < 5_000_000, "el límite de velocidad no se respetó: {at}");
        r.app.down.set(0);
        r.app.queue_action("resume", &[], None);
        assert_eq!(r.wait().await["errors"], 0);
        assert_eq!(std::fs::read(r.tmp.path().join("pausa.bin")).unwrap(), big);
        r.app.down.set(500);
        r.app.enqueue("p", false, it(), &r.tmp.path().to_string_lossy(), Some("overwrite".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        r.app.queue_action("cancel", &[], None);
        assert_eq!(r.wait().await["errors"], 1);
        assert_eq!(std::fs::read(r.tmp.path().join("pausa.bin")).unwrap().len(), big.len(), "el archivo anterior sigue entero");
        r.app.queue_action("clear", &[], None);
        assert!(!part.exists());
    }

    #[test]
    fn same_time_ignores_zones_and_seconds() {
        assert!(same_time(Some(1_800_000_000 + 10_800), Some(1_800_000_030)));
        assert!(same_time(None, Some(5)));
        assert!(!same_time(Some(1_800_000_000), Some(1_800_000_000 + 400)));
        assert!(!same_time(Some(1_800_000_001), Some(1_800_000_001 + 5 * 86400)));
    }

    /// Cerrar a mitad de camino, volver a abrir y terminar, en los dos sentidos.
    async fn resumes(port: u16, protocol: Protocol) {
        let r = rig();
        let s = Site { id: "g".into(), temporary: false, ..site(port, protocol) };
        r.app.store.lock().unwrap().put_site(s.clone()).unwrap();
        r.open(s.clone()).await;
        let home = r.root.join(port.to_string());
        let mut data: Vec<u8> = (0..6_000_000u32).map(|i| (i % 241) as u8).collect();
        let (down, up) = (format!("cola-baja-{port}.bin"), format!("cola-sube-{port}.bin"));
        std::fs::write(home.join(&down), &data).unwrap();
        let _ = std::fs::remove_file(home.join(&up));
        let mine = r.tmp.path().join(&up);
        std::fs::write(&mine, &data).unwrap();
        r.app.down.set(1500);
        r.app.up.set(1500);
        r.app.enqueue("g", false, vec![Item { path: format!("/{down}"), dir: false, size: data.len() as u64, mtime: None }], &r.tmp.path().to_string_lossy(), Some("overwrite".into())).unwrap();
        r.app.enqueue("g", true, vec![item(&mine)], "/", Some("overwrite".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        r.app.queue_action("pause", &[], None);
        tokio::time::sleep(Duration::from_millis(500)).await;
        r.app.save_queue();
        let part = std::fs::metadata(r.tmp.path().join(format!("{down}.lapiftp"))).unwrap().len();
        assert!(part > 500_000 && part < 5_500_000, "{part}");
        let load = || load_queue(&r.tmp.path().join("cfg/cola.json"), &r.app.store.lock().unwrap());
        assert_eq!(load().jobs.len(), 2);
        assert!(load().jobs.iter().all(|j| j.partial && j.state == State::Waiting && j.done.load(Relaxed) > 100_000));
        // Se retoma desde lo guardado.
        *r.app.queue.lock().unwrap() = load();
        r.app.down.set(0);
        r.app.up.set(0);
        assert_eq!(r.app.pending()["g"], 2);
        let before = std::fs::metadata(home.join(&up)).unwrap().len();
        r.app.up.set(300);
        r.app.changed.notify_one();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(std::fs::metadata(home.join(&up)).unwrap().len() >= before, "la subida arrancó de cero");
        r.app.up.set(0);
        assert_eq!(r.wait().await["errors"], 0);
        assert!(std::fs::read(r.tmp.path().join(&down)).unwrap() == data && std::fs::read(home.join(&up)).unwrap() == data);
        r.app.save_queue();
        assert!(!r.tmp.path().join("cfg/cola.json").exists());
        // Si el original cambió entre medio, no se mezclan las dos versiones.
        std::fs::write(r.tmp.path().join(format!("{down}.lapiftp")), &data[..1_000_000]).unwrap();
        std::fs::write(home.join(&up), &data[..1_000_000]).unwrap();
        data.iter_mut().for_each(|b| *b ^= 0x5a);
        data.push(7);
        std::fs::write(home.join(&down), &data).unwrap();
        std::fs::write(&mine, &data).unwrap();
        for (is_up, l, rm) in [(false, r.tmp.path().join(&down), format!("/{down}")), (true, mine.clone(), format!("/{up}"))] {
            let mut j = new_job("g", is_up, false, "x".into(), l, rm, 6_000_000, Some(1_700_000_001), "overwrite");
            j.partial = true;
            j.done.store(1_000_000, Relaxed);
            r.app.push(vec![j]);
        }
        assert_eq!(r.wait().await["errors"], 0);
        assert!(std::fs::read(r.tmp.path().join(&down)).unwrap() == data && std::fs::read(home.join(&up)).unwrap() == data);
        for f in [&down, &up] { let _ = std::fs::remove_file(home.join(f)); }
    }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn resume_ftp() { resumes(2121, Protocol::Ftp).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn resume_console() { resumes(2122, Protocol::Ftp).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn resume_sftp() { resumes(2222, Protocol::Sftp).await }

    /// De un dispositivo a otro: carpetas, nombres raros, choques, errores de cada lado y continuar lo cortado.
    async fn relays(a: Site, b: Site) {
        let r = rig();
        let (a, b) = (Site { temporary: false, ..a }, Site { temporary: false, ..b });
        let root = |s: &Site| r.root.join(if s.port == 2124 { 2125 } else { s.port }.to_string());
        let dir = format!("relevo-{}-{}", a.port, b.port);
        let (from, to) = (root(&a).join(format!("{dir}-o")), root(&b).join(format!("{dir}-d")));
        for s in [&a, &b] { r.app.store.lock().unwrap().put_site(s.clone()).unwrap(); r.open(s.clone()).await; }
        for d in [&from, &to] { let _ = std::fs::remove_dir_all(d); }
        std::fs::create_dir_all(from.join("juego ñ/sub/otra")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let mut big: Vec<u8> = (0..6_000_003u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(from.join("juego ñ/grande.bin"), &big).unwrap();
        std::fs::write(from.join("juego ñ/vacio.txt"), "").unwrap();
        for i in 0..6 { std::fs::write(from.join(format!("juego ñ/sub/{i}.txt")), format!("archivo {i}")).unwrap(); }
        std::fs::write(from.join("juego ñ/sub/otra/año #1.txt"), "hola").unwrap();
        let (o, d) = (format!("/{dir}-o"), format!("/{dir}-d"));
        let file = |p: String, size: usize| vec![Item { path: p, dir: false, size: size as u64, mtime: None }];
        let send = |items, dest: &str, policy: Option<&str>| r.app.enqueue_relay(&a.id, &b.id, items, dest, policy.map(Into::into)).unwrap();
        send(vec![Item { path: format!("{o}/juego ñ"), dir: true, size: 0, mtime: None }], &d, None);
        let q = r.wait().await;
        assert_eq!((q["errors"].as_u64(), q["ask"].as_u64(), q["done"].as_u64()), (Some(0), Some(0), Some(9)), "{q}");
        assert!(std::fs::read(to.join("juego ñ/grande.bin")).unwrap() == big);
        assert_eq!(std::fs::read(to.join("juego ñ/vacio.txt")).unwrap().len(), 0);
        assert_eq!(std::fs::read_to_string(to.join("juego ñ/sub/5.txt")).unwrap(), "archivo 5");
        assert_eq!(std::fs::read_to_string(to.join("juego ñ/sub/otra/año #1.txt")).unwrap(), "hola");

        // Choques: preguntar sin tocar, y guardar los dos.
        let one = format!("{o}/juego ñ/grande.bin");
        std::fs::write(to.join("grande.bin"), &big[..1_000_000]).unwrap();
        send(file(one.clone(), big.len()), &d, None);
        assert_eq!(r.wait().await["ask"], 1);
        assert_eq!(std::fs::metadata(to.join("grande.bin")).unwrap().len(), 1_000_000);
        r.app.queue_action("resolve", &[], Some("rename"));
        assert_eq!(r.wait().await["errors"], 0);
        assert!(std::fs::read(to.join("grande (1).bin")).unwrap() == big);
        send(file(one.clone(), big.len()), &d, Some("resume"));
        assert_eq!(r.wait().await["errors"], 0);
        assert!(std::fs::read(to.join("grande.bin")).unwrap() == big, "continuar lo que había");

        // Si el origen no está, lo que había en el destino queda igual. Y si falla el destino se dice por qué.
        std::fs::write(to.join("no-esta.bin"), "queda").unwrap();
        send(file(format!("{o}/no-esta.bin"), 5), &d, Some("overwrite"));
        assert_eq!(r.wait().await["errors"], 1);
        assert_eq!(std::fs::read_to_string(to.join("no-esta.bin")).unwrap(), "queda");
        r.app.queue_action("clear", &[], None);
        send(file(one.clone(), big.len()), "/no-existe", Some("overwrite"));
        let q = r.wait().await;
        assert_eq!(q["errors"], 1, "{q}");
        r.app.queue_action("clear", &[], None);

        // Cortar a la mitad, cerrar, abrir y seguir desde ahí.
        let _ = std::fs::remove_file(to.join("grande.bin"));
        let half = || async {
            r.app.up.set(1500);
            send(file(one.clone(), big.len()), &d, Some("overwrite"));
            tokio::time::sleep(Duration::from_millis(1700)).await;
            r.app.queue_action("pause", &[], None);
            tokio::time::sleep(Duration::from_millis(500)).await;
            r.app.save_queue();
            let part = std::fs::metadata(to.join("grande.bin")).unwrap().len();
            assert!(part > 300_000 && part < 5_500_000, "{part}");
            *r.app.queue.lock().unwrap() = load_queue(&r.tmp.path().join("cfg/cola.json"), &r.app.store.lock().unwrap());
            let p = r.app.pending();
            assert_eq!((p[&a.id], p[&b.id]), (1, 1));
            part
        };
        let part = half().await;
        r.app.up.set(200);
        r.app.changed.notify_one();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(std::fs::metadata(to.join("grande.bin")).unwrap().len() >= part, "arrancó de cero");
        r.app.up.set(0);
        let q = r.wait().await;
        assert_eq!(q["errors"], 0, "{q}");
        assert!(std::fs::read(to.join("grande.bin")).unwrap() == big);
        // Si el original cambió entre medio, no se mezclan las dos versiones.
        std::fs::remove_file(to.join("grande.bin")).unwrap();
        half().await;
        big.iter_mut().for_each(|b| *b ^= 0x5a);
        big.push(7);
        std::fs::write(from.join("juego ñ/grande.bin"), &big).unwrap();
        r.app.up.set(0);
        r.app.changed.notify_one();
        assert_eq!(r.wait().await["errors"], 0);
        assert!(std::fs::read(to.join("grande.bin")).unwrap() == big);
        // Cruzados a la vez: ninguno se queda esperando al otro.
        for i in 0..5 {
            send(file(format!("{o}/juego ñ/sub/{i}.txt"), 9), &d, Some("overwrite"));
            r.app.enqueue_relay(&b.id, &a.id, file(format!("{d}/juego ñ/sub/{i}.txt"), 9), &o, Some("overwrite".into())).unwrap();
        }
        assert_eq!(r.wait().await["errors"], 0);
        assert!((0..5).all(|i| to.join(format!("{i}.txt")).exists() && from.join(format!("{i}.txt")).exists()));
        // Mover algo que se está copiando no se puede, y desconectar uno cancela lo que lo usa.
        r.app.up.set(300);
        send(file(one.clone(), big.len()), &format!("{d}/juego ñ"), Some("overwrite"));
        assert!(r.app.free(Some(&b.id), &[format!("{d}/juego ñ")]).is_err() && r.app.free(Some(&a.id), std::slice::from_ref(&one)).is_err());
        tokio::time::sleep(Duration::from_millis(500)).await;
        r.app.disconnect(&b.id).await;
        assert_eq!(r.wait().await["errors"], 1);
        // El servidor puede tardar un momento en soltar el archivo que se cortó.
        for d in [&from, &to] { let _ = std::fs::remove_dir_all(d); }
    }
    fn console() -> Site { Site { single_connection: true, ..site(2122, Protocol::Ftp) } }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn relay_ftp_sftp() { relays(site(2121, Protocol::Ftp), site(2222, Protocol::Sftp)).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn relay_sftp_console() { relays(site(2222, Protocol::Sftp), console()).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn relay_consoles() { relays(console(), Site { single_connection: true, ..site(2126, Protocol::Ftp) }).await }
    #[tokio::test(flavor = "multi_thread")] #[ignore] async fn relay_tls() { relays(site(2123, Protocol::Ftpes), site(2121, Protocol::Ftp)).await }

    /// Copiar adentro del mismo equipo, como de un USB al disco interno.
    #[tokio::test(flavor = "multi_thread")] #[ignore]
    async fn relay_same() {
        let r = rig();
        for s in [site(2121, Protocol::Ftp), site(2222, Protocol::Sftp), console()] {
            let id = s.id.clone();
            let home = r.root.join(s.port.to_string()).join("mismo");
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(home.join("a/dentro")).unwrap();
            std::fs::create_dir_all(home.join("usb")).unwrap();
            std::fs::write(home.join("a/dentro/x.bin"), vec![9; 700_000]).unwrap();
            // Con un solo turno configurado igual tiene que poder.
            r.open(Site { max_transfers: 1, ..s.clone() }).await;
            let go = |dest: &str| r.app.enqueue_relay(&id, &id, vec![Item { path: "/mismo/a".into(), dir: true, size: 0, mtime: None }], dest, None);
            if s.single_connection { assert!(go("/mismo/usb").is_err()); continue; }
            assert!(go("/mismo").is_err() && go("/mismo/a/dentro").is_err());
            go("/mismo/usb").unwrap();
            assert_eq!(r.wait().await["errors"], 0);
            assert_eq!(std::fs::read(home.join("usb/a/dentro/x.bin")).unwrap(), vec![9; 700_000]);
            // El mismo equipo guardado dos veces no puede pisar lo que está leyendo.
            r.app.connect(Site { id: "otro".into(), ..s }, Some("prueba".into())).await.unwrap();
            assert!(r.app.enqueue_relay(&id, "otro", vec![Item { path: "/mismo/a/dentro/x.bin".into(), dir: false, size: 700_000, mtime: None }], "/mismo/a/dentro", Some("overwrite".into())).is_err());
            let _ = std::fs::remove_dir_all(&home);
        }
    }
}
