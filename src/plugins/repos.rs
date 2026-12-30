//! Les dépôts de plugins — `plugins/plugin-repos.ts` du client Angular : celui de
//! ThermoBox et ceux que l'utilisateur ajoute, chacun l'adresse https d'un
//! `index.json`. Le client télécharge, jamais un plugin ; une archive n'est
//! acceptée qu'avec le SHA-256, l'identifiant et la version annoncés.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::package::{self, Manifest, Package};
use super::{changed, installed, load_state, save_state, with, Installed};
use crate::i18n::{tr, tr1};
use crate::update::Version;
use crate::work::spawn;

pub const OFFICIAL: &str = "https://raw.githubusercontent.com/IbraxTheKing/Thermobox-Plugins/main/index.json";
/// L'auteur dont les plugins du dépôt officiel sont marqués « vérifiés ».
const AUTHOR: &str = "ThermoBox";

/// Le dépôt officiel ; en debug seulement, `THERMOBOX_PLUGIN_REPO` le remplace (essais).
fn official() -> String {
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("THERMOBOX_PLUGIN_REPO") {
        return u;
    }
    OFFICIAL.into()
}

fn safe(url: &str) -> bool {
    url.starts_with("https://") || (cfg!(debug_assertions) && url.starts_with("http://localhost:"))
}

/// Un plugin proposé par un dépôt.
#[derive(Clone, Debug)]
pub struct Entry {
    pub manifest: Manifest,
    pub min_client: Option<String>,
    pub download: String,
    pub sha256: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Repo {
    pub url: String,
    pub official: bool,
    pub name: Option<String>,
    /// `None` : pas encore lu.
    pub entries: Option<Vec<Entry>>,
    pub error: Option<String>,
}

impl Repo {
    fn new(url: String) -> Self {
        Repo { official: url == official(), url, ..Default::default() }
    }

    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| if self.official { tr("Dépôt officiel") } else { self.url.clone() })
    }

    /// Fait par ThermoBox et distribué par le dépôt officiel.
    pub fn vouches(&self, m: &Manifest) -> bool {
        self.official && m.author.as_deref() == Some(AUTHOR)
    }
}

pub fn all() -> Vec<Repo> {
    let known = with(|h| h.repos.clone());
    if !known.is_empty() {
        return known;
    }
    let mut l = vec![Repo::new(official())];
    l.extend(load_state().repositories.into_iter().map(Repo::new).filter(|r| !r.official));
    with(|h| h.repos = l.clone());
    l
}

pub fn reading() -> bool {
    with(|h| h.reading > 0)
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let mut b = ureq::AgentBuilder::new()
            .https_only(!cfg!(debug_assertions))
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .redirects(5)
            .user_agent(concat!("ThermoBox-Native/", env!("THERMOBOX_VERSION")));
        if let Ok(cfg) = crate::api::tls::config() {
            b = b.tls_config(cfg);
        }
        b.build()
    })
}

fn get(url: &str, most: u64) -> Result<Vec<u8>, String> {
    if !safe(url) {
        return Err(tr("Le dépôt donne une adresse non sécurisée"));
    }
    let r = agent().get(url).call().map_err(|e| match e {
        ureq::Error::Status(c, _) => tr1("Le dépôt a répondu {0}", c),
        ureq::Error::Transport(t) if matches!(t.kind(), ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed) => tr("Dépôt injoignable : vérifie son adresse et ta connexion"),
        e => e.to_string(),
    })?;
    let mut out = Vec::new();
    r.into_reader().take(most + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > most {
        return Err(tr("Fichier trop gros"));
    }
    Ok(out)
}

/// Un index vérifié ; une entrée fausse est laissée de côté.
fn index(bytes: &[u8]) -> Result<(Option<String>, Vec<Entry>), String> {
    #[derive(Deserialize)]
    struct Index {
        name: Option<String>,
        plugins: Vec<Value>,
    }
    let i: Index = serde_json::from_slice(bytes).map_err(|_| tr("Ce n'est pas un index de dépôt de plugins"))?;
    let entry = |v: Value| {
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let (download, sha256) = (text("download")?, text("sha256")?.to_lowercase());
        let mut manifest: Manifest = serde_json::from_value(v.clone()).ok()?;
        // Ici des adresses, pas des fichiers d'une archive
        (manifest.icon, manifest.main, manifest.view, manifest.theme) = (None, None, None, None);
        package::check(&manifest).ok()?;
        let hash = sha256.len() == 64 && sha256.bytes().all(|c| c.is_ascii_hexdigit());
        (hash && safe(&download)).then(|| Entry { min_client: text("minClient"), icon: text("icon").filter(|u| safe(u)), manifest, download, sha256 })
    };
    let name = i.name.map(|n| n.chars().take(80).collect());
    Ok((name, i.plugins.into_iter().take(500).filter_map(entry).collect()))
}

/// Relit tous les dépôts. Illisible, un dépôt garde ce qu'on avait lu, avec l'erreur.
pub fn read_all() {
    for r in all() {
        read(r.url);
    }
}

fn read(url: String) {
    with(|h| h.reading += 1);
    let u = url.clone();
    spawn(
        move || get(&u, 2 * 1024 * 1024).and_then(|b| index(&b)),
        move |r| {
            with(|h| {
                h.reading -= 1;
                if let Some(x) = h.repos.iter_mut().find(|x| x.url == url) {
                    match r {
                        Ok((name, entries)) => {
                            x.name = name;
                            x.entries = Some(entries);
                            x.error = None;
                        }
                        Err(e) => x.error = Some(e),
                    }
                }
            });
            changed();
        },
    );
}

pub fn add(url: &str) -> Result<(), String> {
    let url = url.trim().to_string();
    if !safe(&url) || url::Url::parse(&url).is_err() {
        return Err(tr("L'adresse d'un dépôt commence par https://"));
    }
    if all().iter().any(|r| r.url == url) {
        return Err(tr("Ce dépôt est déjà dans la liste"));
    }
    with(|h| h.repos.push(Repo::new(url.clone())));
    keep();
    read(url);
    changed();
    Ok(())
}

pub fn remove(url: &str) {
    with(|h| h.repos.retain(|r| r.official || r.url != url));
    keep();
    changed();
}

fn keep() {
    let mut s = load_state();
    s.repositories = with(|h| h.repos.iter().filter(|r| !r.official).map(|r| r.url.clone()).collect());
    save_state(&s);
}

/// Pourquoi ce plugin ne peut pas être installé ici.
pub fn refusal(e: &Entry) -> Option<String> {
    if !e.manifest.for_native() {
        return Some(tr("Client Angular seulement"));
    }
    if !e.manifest.runs_here() {
        return Some(tr("Pas pour ce système"));
    }
    needs(e.min_client.as_deref()).map(|v| tr1("Demande la version {0}", v))
}

/// La version du client qu'il faut, si celle-ci est trop ancienne.
fn needs(min: Option<&str>) -> Option<String> {
    let need = Version::read(min?)?;
    let mine = Version::read(crate::update::installed())?;
    (mine < need).then_some(need.tag)
}

/// Télécharge l'archive et la vérifie ; à accepter ensuite par l'utilisateur.
pub fn download(e: &Entry, done: impl FnOnce(Result<(Package, Vec<u8>), String>) + 'static) {
    let e = e.clone();
    spawn(
        move || {
            let bytes = get(&e.download, 20 * 1024 * 1024)?;
            if package::sha256(&bytes) != e.sha256 {
                return Err(tr("L'archive téléchargée ne correspond pas au dépôt (SHA-256) : installation refusée"));
            }
            let pkg = package::read(&bytes)?;
            if pkg.manifest.id != e.manifest.id || pkg.manifest.version != e.manifest.version {
                return Err(tr("L'archive ne contient pas le plugin annoncé par le dépôt"));
            }
            Ok((pkg, bytes))
        },
        done,
    );
}

/// L'icône d'un plugin proposé, gardée tant que l'application est ouverte.
pub fn icon(url: &str, size: u32, done: impl FnOnce(std::rc::Rc<(u32, u32, Vec<u8>)>) + 'static) {
    let key = format!("plugin-icon:{url}:{size}");
    if let Some(i) = crate::ui::cached_image(&key) {
        return done(i);
    }
    let u = url.to_string();
    spawn(
        move || get(&u, 1024 * 1024).ok().and_then(|b| crate::ui::decode_square(&b, size)),
        move |i| {
            if let Some(i) = i {
                done(crate::ui::cache_image(&key, i));
            }
        },
    );
}

/// La version plus récente d'un plugin installé, dans le dépôt d'où il vient.
pub fn update_of(p: &Installed) -> Option<Entry> {
    let mine = Version::read(&p.pkg.manifest.version)?;
    let r = with(|h| h.repos.iter().find(|r| r.url == p.source).cloned())?;
    let e = r.entries?.into_iter().find(|e| e.manifest.id == p.pkg.manifest.id)?;
    (Version::read(&e.manifest.version)? > mine && refusal(&e).is_none()).then_some(e)
}

pub fn updates() -> usize {
    installed().iter().filter(|p| update_of(p).is_some()).count()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_index_is_checked() {
        let sha = "a".repeat(64);
        let j = format!(
            r#"{{"name":"D","plugins":[
            {{"id":"ax.ok","name":"Ok","version":"1.0.0","download":"https://e.org/a","sha256":"{sha}","clients":["angular","native"],"icon":"http://e.org/i.png"}},
            {{"id":"ax.http","name":"Non","version":"1.0.0","download":"http://e.org/a","sha256":"{sha}"}},
            {{"id":"ax.sha","name":"Non","version":"1.0.0","download":"https://e.org/a","sha256":"court"}},
            {{"id":"AX","name":"Non","version":"1.0.0","download":"https://e.org/a","sha256":"{sha}"}},
            {{"id":"ax.js","name":"Js","version":"1.0.0","download":"https://e.org/a","sha256":"{sha}"}}]}}"#
        );
        let (_, l) = super::index(j.as_bytes()).unwrap();
        assert_eq!(l.iter().map(|e| (e.manifest.id.as_str(), e.manifest.for_native(), e.icon.is_some())).collect::<Vec<_>>(), [("ax.ok", true, false), ("ax.js", false, false)]);
        assert!(super::index(b"{}").is_err());
    }
}
