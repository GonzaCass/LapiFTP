//! Borrado en un dispositivo: primero se cuenta todo y después se borra, avisando el avance.
use crate::{app::{App, Lease}, model::*, remote::{Client, Target}};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed}, Arc, Mutex},
    time::Duration,
};

/// Hay servidores que muestran un enlace como carpeta común: más profundo que esto es una vuelta sin fin.
const DEEP: usize = 60;

pub struct Erase {
    id: String,
    site: String,
    paths: Vec<String>,
    stop: AtomicBool,
    found: AtomicU64,
    gone: AtomicU64,
    counted: AtomicBool,
    failed: Mutex<Vec<(String, String)>>,
    /// Lo que impide seguir, como quedarse sin conexión.
    fatal: Mutex<Option<Fail>>,
    scan: Mutex<Scan>,
    next: AtomicUsize,
}
#[derive(Default)]
struct Scan { todo: Vec<(String, usize)>, busy: usize, files: Vec<String>, ready: Option<Arc<Vec<String>>>, dirs: Vec<(usize, String)> }

impl Erase {
    pub fn site(&self) -> &str { &self.site }
    #[cfg(test)]
    pub fn progress(&self) -> u64 { self.gone.load(Relaxed) }
    pub fn cancel(&self) { self.stop.store(true, Relaxed); }
    fn halted(&self) -> bool { self.stop.load(Relaxed) || self.fatal.lock().unwrap().is_some() }
    fn fail(&self, e: Fail) { self.fatal.lock().unwrap().get_or_insert(e); }
    fn view(&self, over: bool) -> Value {
        json!({ "id": self.id, "site": self.site, "paths": self.paths, "counted": self.counted.load(Relaxed), "found": self.found.load(Relaxed), "gone": self.gone.load(Relaxed), "over": over })
    }
}

enum Step<'a> { List(&'a str), Files(&'a [String]), Folder(&'a str), Leave(&'a str) }
type Left = Vec<(String, String)>;

/// Conexión de un ayudante. Con una sola conexión permitida se la presta a la navegación entre un paso y otro.
struct Hand { site: String, own: Option<Lease> }

impl Hand {
    /// Hace un paso, reconectando si se corta. Devuelve lo que no se pudo borrar y por qué.
    async fn step(&mut self, app: &Arc<App>, job: &Erase, step: Step<'_>) -> Res<(Vec<Entry>, Left)> {
        let mut tries = 0;
        let mut todo: Vec<String> = match &step { Step::Files(f) => f.to_vec(), Step::Folder(d) => vec![d.to_string()], _ => vec![] };
        let mut left = vec![];
        loop {
            app.session(&self.site)?;
            let mut lease = match self.own.take() { Some(l) => Ok(l), None => app.lease(&self.site).await };
            let result = match &mut lease {
                Err(e) => Err(std::mem::replace(e, Fail::Msg(String::new()))),
                Ok(l) => {
                    let work = run(l.client(), &step, &mut todo, &mut left, tries > 0);
                    tokio::select! { r = work => r, _ = async { while !job.stop.load(Relaxed) { tokio::time::sleep(Duration::from_millis(100)).await } } => Err(Fail::Msg(String::new())) }
                }
            };
            let lost = matches!(result, Err(Fail::Lost(_)));
            if let Ok(l) = lease {
                if lost { l.discard(); } else if l.shared() || job.stop.load(Relaxed) { app.give_back(&self.site, l); } else { self.own = Some(l); }
            }
            match result {
                Err(Fail::Lost(_)) if tries < 4 && !job.halted() => { tries += 1; tokio::time::sleep(Duration::from_millis(500 << tries)).await; }
                Err(e) => return Err(e),
                Ok(list) => return Ok((list, left)),
            }
        }
    }
}

/// `todo` se va achicando: si se corta la conexión, se sigue con lo que falta.
async fn run(c: &mut Client, step: &Step<'_>, todo: &mut Vec<String>, left: &mut Left, again: bool) -> Res<Vec<Entry>> {
    c.hush(true);
    let r = async {
        match step {
            Step::List(p) => return c.list(p).await,
            Step::Leave(p) => c.leave(p).await?,
            Step::Files(_) => {
                let results = c.delete_many(todo).await;
                let mut lost = None;
                let mut keep = vec![];
                for (p, r) in std::mem::take(todo).into_iter().zip(results) {
                    match r {
                        Ok(()) => {}
                        Err(Fail::Lost(m)) => { lost = Some(Fail::Lost(m)); keep.push(p); }
                        // Si se cortó justo al borrarlo, la segunda vez ya no está.
                        Err(e) => if !(again && matches!(c.stat(&p).await, Ok(None))) { left.push((p, e.text())) },
                    }
                }
                *todo = keep;
                if let Some(e) = lost { return Err(e); }
            }
            Step::Folder(p) => match c.rmdir(p).await {
                Err(e @ Fail::Lost(_)) => return Err(e),
                Err(e) => if !(again && matches!(c.stat(p).await, Ok(None))) { left.push((p.to_string(), e.text())) },
                Ok(()) => {}
            },
        }
        Ok(vec![])
    }.await;
    c.hush(false);
    r
}

impl App {
    /// Borra todo lo pedido. Lo que falla no frena al resto: se informa al final.
    pub async fn erase(self: &Arc<Self>, id: &str, task: &str, targets: Vec<Target>) -> Res<Value> {
        let paths: Vec<String> = targets.iter().map(|t| t.path.trim_end_matches('/').to_string()).collect();
        if paths.iter().any(|p| p.is_empty()) { return Err("No se puede borrar la carpeta raíz.".into()); }
        self.free(Some(id), &paths)?;
        let session = self.session(id)?;
        let job = Arc::new(Erase {
            id: task.into(), site: id.into(), paths: paths.clone(), stop: AtomicBool::new(false), found: AtomicU64::new(targets.len() as u64), gone: Default::default(), counted: AtomicBool::new(false),
            failed: Default::default(), fatal: Default::default(), next: Default::default(),
            scan: Mutex::new(Scan {
                todo: targets.iter().zip(&paths).filter(|(t, _)| t.dir).map(|(_, p)| (p.clone(), 0)).collect(),
                files: targets.iter().zip(&paths).filter(|(t, _)| !t.dir).map(|(_, p)| p.clone()).collect(), ..Default::default()
            }),
        });
        {
            let mut all = self.erasing.lock().unwrap();
            let clash = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"));
            if all.values().any(|o| o.site == id && o.paths.iter().any(|a| paths.iter().any(|b| clash(a, b)))) { return Err("Eso ya se está borrando.".into()); }
            all.insert(task.into(), job.clone());
        }
        // El trabajo va aparte para que el aviso de avance se corte siempre, también si algo falla.
        let (app, j) = (self.clone(), job.clone());
        let work = tokio::spawn(async move { app.erase_all(&j, session.site.single_connection, session.site.max_transfers).await });
        let tell = async { loop { tokio::time::sleep(Duration::from_millis(300)).await; (self.emit)("erase", job.view(false)); } };
        let done = tokio::select! { r = work => r, _ = tell => unreachable!() };
        self.erasing.lock().unwrap().remove(task);
        (self.emit)("erase", job.view(true));
        if done.is_err() { return Err("Falló el borrado.".into()); }

        let (found, gone, failed) = (job.found.load(Relaxed), job.gone.load(Relaxed), std::mem::take(&mut *job.failed.lock().unwrap()));
        for (p, why) in failed.iter().take(20) { self.log(id, '!', &format!("No se pudo borrar {p}: {why}")); }
        let cancelled = job.stop.load(Relaxed);
        self.log(id, 'i', &format!("{}: {gone} de {found}", if cancelled { "Borrado cancelado" } else { "Borrado" }));
        let fatal = job.fatal.lock().unwrap().take().filter(|_| !cancelled);
        if let Some(e) = fatal {
            self.log(id, '!', &e.text());
            if gone == 0 { return Err(e); }
            return Ok(json!({ "found": found, "gone": gone, "cancelled": false, "failed": found - gone, "error": e.text() }));
        }
        Ok(json!({ "found": found, "gone": gone, "cancelled": cancelled, "failed": failed.len(), "error": failed.first().map(|(p, why)| format!("«{}»: {why}", split(p).1)) }))
    }

    async fn erase_all(self: &Arc<Self>, job: &Arc<Erase>, single: bool, max: usize) {
        let parent = split(&job.paths[0]).0.to_string();
        let hands = if single || job.scan.lock().unwrap().todo.is_empty() && job.paths.len() < 20 { 1 } else { max.clamp(1, 6) };
        let mut team = tokio::task::JoinSet::new();
        for n in 0..hands {
            let (app, job, parent) = (self.clone(), job.clone(), parent.clone());
            team.spawn(async move {
                let mut hand = Hand { site: job.site.clone(), own: None };
                // El primero es imprescindible. Si el equipo no acepta más conexiones, se sigue con las que haya.
                if n > 0 { match app.lease(&job.site).await { Ok(l) => hand.own = Some(l), Err(_) => return None } }
                if let Err(e) = app.erase_files(&job, &mut hand, &parent).await { job.fail(e); }
                Some(hand)
            });
        }
        let mut hands = vec![];
        while let Some(h) = team.join_next().await { match h { Ok(h) => hands.extend(h), Err(_) => job.fail("Falló el borrado.".into()) } }
        if !job.halted() { if let Some(h) = hands.first_mut() { if let Err(e) = self.erase_folders(job, h, &parent, single).await { job.fail(e); } } }
        for h in hands { if let Some(l) = h.own { self.give_back(&job.site, l); } }
    }

    async fn erase_files(self: &Arc<Self>, job: &Arc<Erase>, hand: &mut Hand, parent: &str) -> Res<()> {
        loop {
            if job.halted() { return Ok(()); }
            let next = { let mut s = job.scan.lock().unwrap(); let n = s.todo.pop(); if n.is_some() { s.busy += 1; } n.ok_or(s.busy == 0) };
            let (dir, depth) = match next {
                Ok(d) => d,
                Err(true) => break,
                Err(false) => { tokio::time::sleep(Duration::from_millis(15)).await; continue }
            };
            let list = hand.step(self, job, Step::List(&dir)).await;
            let mut s = job.scan.lock().unwrap();
            s.busy -= 1;
            match list {
                Ok((list, _)) => {
                    job.found.fetch_add(list.len() as u64, Relaxed);
                    for e in list {
                        let p = join(&dir, &e.name);
                        // Los enlaces se borran, no se siguen.
                        if !e.dir || e.link { s.files.push(p); }
                        else if depth < DEEP { s.todo.push((p, depth + 1)); }
                        else { return Err("Hay un enlace que da vueltas dentro de esa carpeta. No se borró nada.".into()); }
                    }
                    s.dirs.push((depth, dir));
                }
                Err(Fail::Msg(m)) if !job.stop.load(Relaxed) => job.failed.lock().unwrap().push((dir, m)),
                Err(e) => return Err(e),
            }
        }
        // Varios servidores no borran la carpeta en la que está parada alguna conexión.
        hand.step(self, job, Step::Leave(parent)).await?;
        // Recién se empieza a borrar cuando todos terminaron de contar.
        if !job.counted.swap(true, Relaxed) { self.log(&job.site, 'i', &format!("Borrando {} elementos…", job.found.load(Relaxed))); }
        // La lista se comparte: el primero que llega la deja armada.
        let files = { let mut s = job.scan.lock().unwrap(); let Scan { files, ready, .. } = &mut *s; ready.get_or_insert_with(|| Arc::new(std::mem::take(files))).clone() };
        let many = match &hand.own { Some(l) => l.batch(), None => 1 };
        loop {
            if job.halted() { return Ok(()); }
            let at = job.next.fetch_add(many, Relaxed);
            if at >= files.len() { return Ok(()); }
            let some = &files[at..(at + many).min(files.len())];
            let (_, left) = hand.step(self, job, Step::Files(some)).await?;
            job.gone.fetch_add((some.len() - left.len()) as u64, Relaxed);
            job.failed.lock().unwrap().extend(left);
        }
    }

    async fn erase_folders(self: &Arc<Self>, job: &Erase, hand: &mut Hand, parent: &str, single: bool) -> Res<()> {
        let mut dirs = std::mem::take(&mut job.scan.lock().unwrap().dirs);
        if dirs.is_empty() { return Ok(()); }
        if !single { self.step_out(&job.site, parent).await; }
        dirs.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, d) in dirs {
            if job.halted() { return Ok(()); }
            let under = format!("{d}/");
            // Si adentro quedó algo, no se puede borrar y el motivo ya está anotado.
            if job.failed.lock().unwrap().iter().any(|(p, _)| *p == d || p.starts_with(&under)) { continue; }
            let (_, left) = hand.step(self, job, Step::Folder(&d)).await?;
            if !left.is_empty() {
                if !single { self.step_out(&job.site, parent).await; }
                tokio::time::sleep(Duration::from_millis(300)).await;
                let (_, left) = hand.step(self, job, Step::Folder(&d)).await?;
                if !left.is_empty() { job.failed.lock().unwrap().extend(left); continue; }
            }
            job.gone.fetch_add(1, Relaxed);
        }
        Ok(())
    }
}

pub type Erasing = Mutex<HashMap<String, Arc<Erase>>>;
