//! Mises à jour du client depuis l'application, comme le client Tauri
//! (src-tauri/src/updater.rs et core/app-update.ts du client Angular).
//!
//! Les versions sont les releases GitHub de `Thermobox-Client` (rolling
//! release YY.MM.PATCH, préversions `-alpha.N`, `-beta.N`, `-rc.N`,
//! `-nightly.N`, voir `scripts/next-version.sh`). Le canal choisi dans les
//! Préférences dit lesquelles sont proposées ; le `latest.json` de la release
//! (écrit par `.github/workflows/desktop.yml`) donne le fichier de ce système,
//! son SHA-256 et sa signature Ed25519.
//!
//! Le fichier est vérifié avant toute installation :
//! - toujours son SHA-256 (celui du manifeste) ;
//! - sa signature, avec la clé publique intégrée à la compilation
//!   (`THERMOBOX_UPDATER_PUBKEY`) : un client qui a une clé refuse un fichier
//!   non signé.
//!
//! Installation :
//! - Windows : l'installateur (Inno Setup, pour l'utilisateur courant) lancé
//!   en mode silencieux, qui relance l'application ;
//! - macOS : le `.app` remplacé par celui de l'archive, puis relancé ;
//! - Linux : l'exécutable remplacé (archive `.tar.gz`), ou le `.deb` installé
//!   (`pkexec` demande le mot de passe), puis relancé.
//!
//! Une copie qui ne peut pas se remplacer (compilée à la main, dossier en
//! lecture seule) ne propose que la page de la release.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use nativeui::Timer;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::app::{app, spawn};

pub const REPOSITORY: &str = "IbraxTheKing/Thermobox-Client";
/// Clé publique Ed25519 (32 octets en base64), intégrée par la CI.
const PUBKEY: Option<&str> = option_env!("THERMOBOX_UPDATER_PUBKEY");
const DAY: i64 = 86_400;

/// Version de cette copie : celle du tag publié (26.12.1-beta.2), écrite par
/// la CI (`THERMOBOX_VERSION`, build.rs), sinon celle de Cargo.toml.
pub fn installed() -> &'static str {
    env!("THERMOBOX_VERSION")
}

// ── Versions ────────────────────────────────────────────────────────────

/// Type de préversion, dans l'ordre des versions : nightly < alpha < beta < rc < stable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Nightly,
    Alpha,
    Beta,
    Rc,
    Stable,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Nightly => "nightly",
            Kind::Alpha => "alpha",
            Kind::Beta => "beta",
            Kind::Rc => "rc",
            Kind::Stable => "stable",
        }
    }
    pub fn from_key(k: &str) -> Option<Kind> {
        Some(match k {
            "nightly" | "dev" => Kind::Nightly,
            "alpha" => Kind::Alpha,
            "beta" => Kind::Beta,
            "rc" => Kind::Rc,
            "stable" => Kind::Stable,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub tag: String,
    core: (u32, u32, u32),
    pub kind: Kind,
    n: u32,
}

impl Version {
    /// « 26.12.1 », « v26.12.1-beta.2 », « 26.12.1-nightly-4 » ; sans correctif,
    /// « 27.1-beta.5 » est 27.1.0-beta.5, comme dans le client Angular.
    pub fn read(tag: &str) -> Option<Version> {
        let t = tag.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match t.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (t, None),
        };
        let mut it = core.split('.').map(|p| p.parse::<u32>());
        let core = (it.next()?.ok()?, it.next()?.ok()?, it.next().unwrap_or(Ok(0)).ok()?);
        if it.next().is_some() {
            return None;
        }
        let (kind, n) = match pre {
            None => (Kind::Stable, 0),
            Some(p) => {
                let (k, n) = p.split_once(['.', '-']).unwrap_or((p, "0"));
                (Kind::from_key(&k.to_ascii_lowercase())?, n.parse().unwrap_or(0))
            }
        };
        Some(Version { tag: tag.trim().to_string(), core, kind, n })
    }
    pub fn is_prerelease(&self) -> bool {
        self.kind != Kind::Stable
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        self.core.cmp(&o.core).then(self.kind.cmp(&o.kind)).then(self.n.cmp(&o.n))
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Le canal : les versions proposées vont jusqu'à ce type de préversion
/// (« beta » propose les stables, les RC et les bêtas). Sans choix dans les
/// Préférences : celui de cette copie (une bêta suit les bêtas).
pub fn channel() -> Kind {
    let chosen = app().prefs.borrow().update_channel.clone();
    chosen
        .as_deref()
        .and_then(Kind::from_key)
        .or_else(|| Version::read(installed()).map(|v| v.kind))
        .unwrap_or(Kind::Stable)
}

fn offered(v: &Version, channel: Kind) -> bool {
    match channel {
        Kind::Stable => v.kind == Kind::Stable,
        // Bêta : RC et bêtas aussi ; alpha : en plus les alphas ; nightly : tout.
        c => v.kind >= c,
    }
}

// ── Installation de cette copie ─────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// Windows : installé par l'installateur (unins000.exe à côté).
    Setup,
    /// macOS : un bundle ThermoBox.app.
    AppBundle,
    /// Linux : paquet .deb.
    Deb,
    /// Linux : archive .tar.gz, exécutable modifiable.
    Tarball,
}

impl Install {
    /// Clé du système dans `latest.json`.
    fn platform(self) -> &'static str {
        match self {
            Install::Setup => "windows-x86_64",
            Install::AppBundle => "macos-universal",
            Install::Deb => "linux-x86_64-deb",
            Install::Tarball => "linux-x86_64",
        }
    }
}

fn exe() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.canonicalize().ok().or(Some(p)))
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".thermobox-update-probe");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Comment cette copie peut se mettre à jour ; None : seulement la page de la release.
pub fn support() -> Option<Install> {
    static S: OnceLock<Option<Install>> = OnceLock::new();
    *S.get_or_init(|| {
        let exe = exe()?;
        let dir = exe.parent()?;
        if cfg!(target_os = "windows") {
            (cfg!(target_arch = "x86_64") && dir.join("unins000.exe").exists()).then_some(Install::Setup)
        } else if cfg!(target_os = "macos") {
            let bundle = app_bundle(&exe)?;
            bundle.parent().is_some_and(writable).then_some(Install::AppBundle)
        } else {
            if !cfg!(target_arch = "x86_64") {
                return None;
            }
            if exe.starts_with("/usr") {
                Path::new("/var/lib/dpkg/info/thermobox.list").exists().then_some(Install::Deb)
            } else {
                writable(dir).then_some(Install::Tarball)
            }
        }
    })
}

/// …/ThermoBox.app/Contents/MacOS/thermobox → …/ThermoBox.app
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let b = exe.parent()?.parent()?.parent()?;
    (b.extension().is_some_and(|e| e == "app")).then(|| b.to_path_buf())
}

// ── GitHub ──────────────────────────────────────────────────────────────

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // Les fichiers des releases sont servis par un autre hôte
        // (objects.githubusercontent.com) : redirections suivies, sans jeton.
        let mut b = ureq::AgentBuilder::new()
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

#[derive(Clone, Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Clone, Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Manifest {
    #[serde(default)]
    platforms: std::collections::HashMap<String, Asset>,
}

/// Le fichier d'un système dans `latest.json`.
#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Une version plus récente publiée.
#[derive(Clone, Debug)]
pub struct Found {
    pub version: Version,
    pub title: String,
    pub page: String,
    /// Son fichier pour ce système, quand cette copie peut l'installer.
    pub asset: Option<Asset>,
}

fn http_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(403 | 429, _) => crate::i18n::tr("Limite de requêtes GitHub atteinte, réessayez plus tard"),
        ureq::Error::Status(c, _) => crate::i18n::tr1("GitHub a répondu {0}", c),
        e => e.to_string(),
    }
}

/// L'API de GitHub ; en debug seulement, `THERMOBOX_UPDATE_API` la remplace (essais).
fn api_base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(b) = std::env::var("THERMOBOX_UPDATE_API") {
        return b;
    }
    "https://api.github.com".into()
}

/// La version la plus récente du canal, si elle est plus récente que celle-ci.
fn lookup(channel: Kind, support: Option<Install>) -> Result<Option<Found>, String> {
    let releases: Vec<Release> = agent()
        .get(&format!("{}/repos/{REPOSITORY}/releases?per_page=50", api_base()))
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(http_err)?
        .into_json()
        .map_err(|e| e.to_string())?;
    let mine = Version::read(installed());
    let best = releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| Version::read(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, _)| offered(v, channel) && mine.as_ref().is_none_or(|m| v > m))
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, r)) = best else { return Ok(None) };
    let mut asset = None;
    if let (Some(s), Some(m)) = (support, r.assets.iter().find(|a| a.name == "latest.json")) {
        let manifest: Manifest = agent().get(&m.browser_download_url).call().map_err(http_err)?.into_json().map_err(|e| e.to_string())?;
        asset = manifest.platforms.get(s.platform()).cloned();
    }
    Ok(Some(Found { title: r.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| r.tag_name.clone()), page: r.html_url, version, asset }))
}

// ── État (partagé par l'aperçu, À propos et les Préférences) ────────────

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Checking,
    /// 0 à 1, None quand la taille n'est pas connue.
    Downloading(Option<f32>),
    Installing,
}

#[derive(Default)]
struct State {
    phase: Option<Phase>,
    found: Option<Found>,
    checked: bool,
    checked_at: Option<i64>,
    error: Option<String>,
    dismissed: Option<String>,
    listeners: Vec<Box<dyn Fn()>>,
    timer: Option<Timer>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn phase() -> Phase {
    STATE.with(|s| s.borrow().phase.clone().unwrap_or(Phase::Idle))
}
pub fn found() -> Option<Found> {
    STATE.with(|s| s.borrow().found.clone())
}
/// GitHub a déjà répondu une fois (« à jour » a un sens).
pub fn checked() -> bool {
    STATE.with(|s| s.borrow().checked)
}
pub fn checked_at() -> Option<i64> {
    STATE.with(|s| s.borrow().checked_at)
}
pub fn error() -> Option<String> {
    STATE.with(|s| s.borrow().error.clone())
}
pub fn busy() -> bool {
    !matches!(phase(), Phase::Idle)
}

/// Le bandeau de l'aperçu : une version installable, pas écartée.
pub fn banner() -> Option<Found> {
    let f = found()?;
    f.asset.as_ref()?;
    let dismissed = STATE.with(|s| s.borrow().dismissed.clone());
    (dismissed.as_deref() != Some(&f.version.tag) || busy()).then_some(f)
}
pub fn dismiss() {
    if let Some(f) = found() {
        STATE.with(|s| s.borrow_mut().dismissed = Some(f.version.tag.clone()));
        store_dismissed(&f.version.tag);
        changed();
    }
}

/// Appelée à chaque changement d'état (sur le fil de l'interface).
pub fn on_change(f: impl Fn() + 'static) {
    STATE.with(|s| s.borrow_mut().listeners.push(Box::new(f)));
}

fn changed() {
    // Les écouteurs sont rappelés hors de l'emprunt (ils relisent l'état).
    let listeners = STATE.with(|s| std::mem::take(&mut s.borrow_mut().listeners));
    for l in &listeners {
        l();
    }
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let added = std::mem::take(&mut st.listeners);
        st.listeners = listeners;
        st.listeners.extend(added);
    });
}

fn set_phase(p: Phase) {
    STATE.with(|s| s.borrow_mut().phase = Some(p));
    changed();
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Au démarrage : quelques secondes après, puis une fois par jour (l'appli
/// laissée ouverte des jours comprise), si les Préférences le permettent.
pub fn start() {
    let dismissed = read_dismissed();
    STATE.with(|s| s.borrow_mut().dismissed = dismissed);
    Timer::single_shot(8_000, || {
        if auto() {
            check(false);
        }
    });
    let t = Timer::with_interval(3_600_000);
    t.timeout().connect(|_| {
        if auto() && checked_at().is_none_or(|at| now() - at >= DAY) {
            check(false);
        }
    });
    t.start();
    STATE.with(|s| s.borrow_mut().timer = Some(t));
}

fn auto() -> bool {
    app().prefs.borrow().update_check
}

/// Lit GitHub ; `force` : même si la dernière lecture est récente.
pub fn check(force: bool) {
    if busy() {
        return;
    }
    if !force && checked_at().is_some_and(|at| now() - at < 3_600) {
        return;
    }
    let channel = channel();
    let sup = support();
    STATE.with(|s| s.borrow_mut().error = None);
    set_phase(Phase::Checking);
    spawn(
        move || lookup(channel, sup),
        |r| {
            STATE.with(|s| {
                let mut st = s.borrow_mut();
                st.phase = Some(Phase::Idle);
                st.checked_at = Some(now());
                match r {
                    Ok(f) => {
                        st.found = f;
                        st.checked = true;
                    }
                    Err(e) => st.error = Some(e),
                }
            });
            changed();
        },
    );
}

/// Le canal a changé (Préférences) : la version proposée aussi.
pub fn channel_changed() {
    STATE.with(|s| s.borrow_mut().found = None);
    check(true);
}

// ── Téléchargement, vérification, installation ──────────────────────────

enum Msg {
    Progress(Option<f32>),
    Done(Result<PathBuf, String>),
}

/// Télécharge la version trouvée, la vérifie, l'installe et relance l'application.
pub fn install() {
    let (Some(f), Some(kind)) = (found(), support()) else { return };
    let Some(asset) = f.asset.clone() else { return };
    if busy() {
        return;
    }
    STATE.with(|s| s.borrow_mut().error = None);
    set_phase(Phase::Downloading(None));
    let (tx, rx) = nativeui::channel::<Msg>();
    rx.attach(move |m| match m {
        Msg::Progress(p) => set_phase(Phase::Downloading(p)),
        Msg::Done(Ok(file)) => {
            set_phase(Phase::Installing);
            // Laisse l'interface afficher « Installation… » avant de quitter.
            Timer::single_shot(50, move || {
                if let Err(e) = apply(kind, &file) {
                    fail(e);
                }
            });
        }
        Msg::Done(Err(e)) => fail(e),
    });
    std::thread::spawn(move || {
        let r = download(&asset, &|p| {
            let _ = tx.send(Msg::Progress(p));
        });
        let _ = tx.send(Msg::Done(r));
    });
}

fn fail(e: String) {
    STATE.with(|s| s.borrow_mut().error = Some(e));
    set_phase(Phase::Idle);
}

fn work_dir() -> PathBuf {
    std::env::temp_dir().join("thermobox-update")
}

fn download(asset: &Asset, progress: &dyn Fn(Option<f32>)) -> Result<PathBuf, String> {
    let name = asset.url.rsplit('/').next().filter(|n| !n.is_empty() && !n.contains(['\\', '/'])).unwrap_or("update.bin");
    let dir = work_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    let resp = agent().get(&asset.url).call().map_err(http_err)?;
    let total = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).or(asset.size);
    let mut reader = resp.into_reader().take(1 << 30);
    let mut data = Vec::with_capacity(total.unwrap_or(0) as usize);
    let mut buf = [0u8; 64 * 1024];
    let mut last = -1i32;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        let p = total.map(|t| (data.len() as f32 / t.max(1) as f32).min(1.0));
        let pc = p.map(|p| (p * 100.0) as i32).unwrap_or(-2);
        if pc != last {
            last = pc;
            progress(p);
        }
    }
    verify(&data, asset)?;
    std::fs::write(&path, &data).map_err(|e| e.to_string())?;
    Ok(path)
}

fn verify(data: &[u8], asset: &Asset) -> Result<(), String> {
    verify_with(data, asset, PUBKEY)
}

fn verify_with(data: &[u8], asset: &Asset, pubkey: Option<&str>) -> Result<(), String> {
    let sum = Sha256::digest(data);
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    if !hex.eq_ignore_ascii_case(asset.sha256.trim()) {
        return Err(crate::i18n::tr("Fichier corrompu : son empreinte SHA-256 ne correspond pas"));
    }
    let Some(key) = pubkey.map(str::trim).filter(|k| !k.is_empty()) else { return Ok(()) };
    let bad = || crate::i18n::tr("Signature de la mise à jour invalide : fichier refusé");
    let sig = asset.signature.as_deref().ok_or_else(bad)?;
    let key: [u8; 32] = b64(key).and_then(|k| k.try_into().ok()).ok_or_else(bad)?;
    let sig: [u8; 64] = b64(sig).and_then(|s| s.try_into().ok()).ok_or_else(bad)?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(|_| bad())?;
    key.verify_strict(data, &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| bad())
}

fn b64(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()
}

fn apply(kind: Install, file: &Path) -> Result<(), String> {
    use std::process::Command;
    let exe = exe().ok_or("exécutable introuvable")?;
    match kind {
        Install::Setup => {
            // Inno Setup : fenêtre de progression seule, ferme puis relance l'application.
            Command::new(file)
                .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Install::AppBundle => {
            let bundle = app_bundle(&exe).ok_or("bundle .app introuvable")?;
            let out = work_dir().join("app");
            run(Command::new("ditto").arg("-x").arg("-k").arg(file).arg(&out))?;
            let new = std::fs::read_dir(&out)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or("archive sans .app")?;
            let old = bundle.with_extension("app.old");
            let _ = std::fs::remove_dir_all(&old);
            std::fs::rename(&bundle, &old).map_err(|e| e.to_string())?;
            if let Err(e) = run(Command::new("ditto").arg(&new).arg(&bundle)) {
                let _ = std::fs::rename(&old, &bundle);
                return Err(e);
            }
            let _ = std::fs::remove_dir_all(&old);
            let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&bundle).status();
            Command::new("open").arg("-n").arg(&bundle).spawn().map_err(|e| e.to_string())?;
        }
        Install::Deb => {
            run(Command::new("pkexec").arg("dpkg").arg("-i").arg(file))?;
            Command::new(&exe).spawn().map_err(|e| e.to_string())?;
        }
        Install::Tarball => {
            let out = work_dir().join("tar");
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            run(Command::new("tar").arg("-xzf").arg(file).arg("-C").arg(&out))?;
            let bin = find_file(&out, "thermobox").ok_or("archive sans exécutable thermobox")?;
            let next = exe.with_extension("new");
            std::fs::copy(&bin, &next).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755));
            }
            // Le remplacement d'un exécutable en cours est permis sous Linux.
            std::fs::rename(&next, &exe).map_err(|e| e.to_string())?;
            Command::new(&exe).spawn().map_err(|e| e.to_string())?;
        }
    }
    app().app.quit();
    Ok(())
}

fn run(c: &mut std::process::Command) -> Result<(), String> {
    let s = c.status().map_err(|e| e.to_string())?;
    if s.success() {
        Ok(())
    } else {
        Err(format!("{:?} : {s}", c.get_program()))
    }
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

// ── Version écartée (bandeau « Plus tard ») ─────────────────────────────

fn dismissed_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("thermobox").join("update-dismissed"))
}
fn read_dismissed() -> Option<String> {
    std::fs::read_to_string(dismissed_file()?).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
fn store_dismissed(tag: &str) {
    if let Some(f) = dismissed_file() {
        let _ = std::fs::write(f, tag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(t: &str) -> Version {
        Version::read(t).unwrap()
    }

    #[test]
    fn order() {
        assert!(v("26.12.1-nightly.9") < v("26.12.1-alpha.1"));
        assert!(v("26.12.1-alpha.2") < v("26.12.1-beta.1"));
        assert!(v("26.12.1-beta.3") < v("26.12.1-rc.1"));
        assert!(v("26.12.1-rc.2") < v("26.12.1"));
        assert!(v("26.12.1") < v("26.12.2-nightly.1"));
        assert!(v("26.12.9") < v("27.01.0"));
        assert!(v("26.12.1-beta.2") < v("26.12.1-beta.10"));
        assert_eq!(v("v26.12.1-nightly-4").cmp(&v("26.12.1-nightly.4")), Ordering::Equal);
        // Les versions publiées depuis janvier
        assert!(v("27.1-beta.5") < v("27.1-beta.6"));
        assert!(v("27.1-beta.5") < v("27.1.0"));
        assert!(v("27.1") < v("27.1.1-nightly.1"));
        assert!(v("26.12.0-nightly.3") < v("27.1-beta.5"));
        assert!(Version::read("27").is_none());
        assert!(Version::read("27.x").is_none());
        assert!(Version::read("27.1.0.1").is_none());
        assert!(Version::read("26.12.1-foo.1").is_none());
    }

    #[test]
    fn channels() {
        assert!(offered(&v("26.12.1"), Kind::Stable));
        assert!(!offered(&v("26.12.1-rc.1"), Kind::Stable));
        assert!(offered(&v("26.12.1-rc.1"), Kind::Beta));
        assert!(!offered(&v("26.12.1-alpha.1"), Kind::Beta));
        assert!(offered(&v("26.12.1-alpha.1"), Kind::Alpha));
        assert!(offered(&v("26.12.1-nightly.1"), Kind::Nightly));
        assert!(offered(&v("26.12.1"), Kind::Nightly));
    }


    /// Vecteur produit par OpenSSL comme dans scripts/update-manifest.sh
    /// (`openssl pkeyutl -sign -rawin`).
    #[test]
    fn signature() {
        let data = b"ThermoBox update test\n";
        let key = "M+VZ6K0Lya7Y55G8+Yg6U8QSTKZT+GlS5qK5Ut91SuY=";
        let good = Asset {
            url: String::new(),
            sha256: "d99822794f190ce9794a75a6609dcabb2e27ae186d67ca0e705758a629e7f560".into(),
            signature: Some("qlrYKdZv2XpPp93sp9a5agwF0i6S0KEWcKpjAzN9gR9hhRG0auu20YPc/Lizccg3Yggm60oItuz9irNu5sORBA==".into()),
            size: None,
        };
        assert!(verify_with(data, &good, Some(key)).is_ok());
        assert!(verify_with(data, &good, None).is_ok());
        assert!(verify_with(b"autre", &good, Some(key)).is_err());
        let unsigned = Asset { signature: None, ..good.clone() };
        assert!(verify_with(data, &unsigned, Some(key)).is_err());
        assert!(verify_with(data, &unsigned, None).is_ok());
    }

    /// Chaîne complète contre un faux GitHub (`THERMOBOX_UPDATE_API`) : lecture
    /// des releases, choix selon le canal, latest.json, téléchargement vérifié.
    #[test]
    #[ignore]
    fn lookup_and_download() {
        let f = lookup(Kind::Beta, Some(Install::Tarball)).unwrap().expect("une version plus récente");
        assert_eq!(f.version.tag, "99.12.1-beta.2");
        let asset = f.asset.expect("fichier Linux");
        let file = download(&asset, &|_| {}).unwrap();
        assert!(file.exists());
        assert!(lookup(Kind::Stable, Some(Install::Tarball)).unwrap().is_none());
    }
}
