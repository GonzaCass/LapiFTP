//! Lo que queda guardado: dispositivos, ajustes e identidades aceptadas.
use crate::model::{Settings, Site};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    sites: Vec<Site>,
    settings: Settings,
    /// equipo:puerto → huella aceptada
    trusted: BTreeMap<String, String>,
}

pub struct Store {
    path: PathBuf,
    data: Data,
}

impl Store {
    pub fn dir() -> PathBuf {
        std::env::var_os("LAPIFTP_HOME").map(PathBuf::from).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into())).join("LapiFTP")
        })
    }

    pub fn load(dir: PathBuf) -> Self {
        let path = dir.join("lapiftp.json");
        let data = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).unwrap_or_else(|_| {
                // No pisar un archivo dañado: puede ser recuperable.
                let _ = std::fs::copy(&path, dir.join("lapiftp.danado.json"));
                Data::default()
            }),
            Err(_) => Data::default(),
        };
        Self { path, data }
    }

    fn save(&self) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() { std::fs::create_dir_all(dir)?; }
            let tmp = self.path.with_extension("json.nuevo");
            let file = std::fs::File::create(&tmp)?;
            serde_json::to_writer_pretty(&file, &self.data)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &self.path)
        };
        write().map_err(|e| format!("No se pudo guardar la configuración: {e}"))
    }

    pub fn folder(&self) -> &std::path::Path { self.path.parent().unwrap_or(std::path::Path::new(".")) }
    pub fn sites(&self) -> &[Site] { &self.data.sites }
    pub fn site(&self, id: &str) -> Option<Site> { self.data.sites.iter().find(|s| s.id == id).cloned() }
    pub fn put_site(&mut self, site: Site) -> Result<(), String> {
        match self.data.sites.iter_mut().find(|s| s.id == site.id) {
            Some(old) => *old = site,
            None => self.data.sites.push(site),
        }
        self.save()
    }
    pub fn remove_site(&mut self, id: &str) -> Result<(), String> {
        self.data.sites.retain(|s| s.id != id);
        self.save()
    }
    pub fn touch(&mut self, id: &str, now: i64) {
        if let Some(s) = self.data.sites.iter_mut().find(|s| s.id == id) {
            s.last_used = now;
            let _ = self.save();
        }
    }
    /// Anota la IP nueva de un dispositivo guardado por nombre.
    pub fn moved(&mut self, id: &str, host: &str) {
        if let Some(s) = self.data.sites.iter_mut().find(|s| s.id == id) {
            s.host = host.into();
            let _ = self.save();
        }
    }
    pub fn settings(&self) -> &Settings { &self.data.settings }
    pub fn set_settings(&mut self, s: Settings) -> Result<(), String> { self.data.settings = s; self.save() }
    pub fn trusted(&self, endpoint: &str) -> Option<String> { self.data.trusted.get(endpoint).cloned() }
    pub fn trust(&mut self, endpoint: &str, fingerprint: &str) -> Result<(), String> {
        self.data.trusted.insert(endpoint.into(), fingerprint.into());
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_and_never_shows_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::load(dir.path().into());
        s.put_site(Site { id: "a".into(), name: "PS5".into(), secret: Some("xx".into()), ..Default::default() }).unwrap();
        s.trust("h:22", "SHA256:z").unwrap();
        let s = Store::load(dir.path().into());
        assert_eq!(s.site("a").unwrap().name, "PS5");
        assert_eq!(s.trusted("h:22").as_deref(), Some("SHA256:z"));
        let view = s.site("a").unwrap().view();
        assert_eq!(view["has_password"], true);
        assert!(view.get("secret").is_none());
    }
    #[test]
    fn keeps_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lapiftp.json"), "{roto").unwrap();
        assert!(Store::load(dir.path().into()).sites().is_empty());
        assert!(dir.path().join("lapiftp.danado.json").exists());
    }
}
