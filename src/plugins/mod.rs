//! Les plugins du client natif — les mêmes archives `.tbplugin` que le client
//! Angular (`src/app/plugins/`). Ne tournent ici que les plugins **sans code** :
//! `view.json` décrit leurs pages et panneaux (`engine.rs`), dessinés avec les
//! widgets du système (`components.rs`). Aucun JavaScript : ceux qui en ont
//! (thèmes, HTML, onglets) sont l'apparence du client Angular.
//!
//! Chaque requête est vérifiée contre les permissions du plugin ; les parties
//! client des plugins du serveur ne tournent que connecté à ce serveur et une
//! fois acceptées sur cet appareil.

pub mod components;
mod engine;
pub mod package;
pub mod repos;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use nativeui::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::app::{app, request, Page};
use crate::i18n::{tr, tr1};
use crate::{format, ui};
use components::Ctx;
use engine::{From, Local, Plan, Request, Scope, Step, Wanted};
use package::Package;

// ── Sur l'appareil ──────────────────────────────────────────────────────

fn dir() -> PathBuf {
    crate::store::dir().join("plugins")
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Saved {
    enabled: bool,
    /// L'adresse de son dépôt, « archive », ou « server:<API> » (la partie client d'un plugin de ce serveur).
    source: String,
    sha256: String,
    installed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct State {
    #[serde(default)]
    plugins: HashMap<String, Saved>,
    /// Les serveurs dont cet appareil accepte les plugins.
    #[serde(default)]
    accepted_servers: Vec<String>,
    /// Les dépôts ajoutés, en plus de l'officiel.
    #[serde(default)]
    repositories: Vec<String>,
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn load_state() -> State {
    std::fs::read(dir().join("state.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_state(s: &State) {
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        let _ = write_atomic(&dir().join("state.json"), &b);
    }
}

fn archive_path(id: &str) -> PathBuf {
    dir().join(format!("{id}.tbplugin"))
}

fn storage_path(id: &str) -> PathBuf {
    dir().join("data").join(format!("{id}.json"))
}

pub fn server_source(base: &str) -> String {
    format!("server:{base}")
}

// ── L'hôte ──────────────────────────────────────────────────────────────

/// Un plugin installé sur l'appareil.
#[derive(Clone)]
pub struct Installed {
    pub pkg: Package,
    pub enabled: bool,
    pub source: String,
}

impl Installed {
    pub fn from_server(&self) -> bool {
        self.source.starts_with("server:")
    }
}

#[derive(Clone)]
pub struct PageDef {
    pub plugin: String,
    pub id: String,
    pub title: String,
    pub icon: String,
    /// L'identifiant de la page dans l'application (`plugin/<id>/<page>`).
    pub route: &'static str,
}

#[derive(Clone)]
pub struct PanelDef {
    pub plugin: String,
    pub id: String,
    pub title: String,
    pub slot: String,
}

struct OpenView {
    plugin: String,
    view: String,
    context: Value,
    body: VBoxLayout,
    values: Rc<RefCell<Map<String, Value>>>,
    state: Map<String, Value>,
    data: Map<String, Value>,
    errors: Map<String, Value>,
    /// La dernière demande de chaque source, et son numéro.
    asked: HashMap<String, Wanted>,
    tickets: HashMap<String, u64>,
    /// Requêtes en route.
    waiting: usize,
    _refresh: Option<Timer>,
}

#[derive(Default)]
struct Host {
    installed: Vec<Installed>,
    running: HashMap<String, Rc<Plan>>,
    errors: HashMap<String, String>,
    pages: Vec<PageDef>,
    panels: Vec<PanelDef>,
    views: HashMap<String, OpenView>,
    seq: u64,
    /// Les pages déjà inscrites dans la fenêtre (une fois chacune).
    routes: HashMap<String, &'static str>,
    /// Ce que le serveur connecté offre (None : pas de plugins serveur).
    server_parts: Option<Vec<ServerPart>>,
    syncing: bool,
    repos: Vec<repos::Repo>,
    /// Dépôts en cours de lecture.
    reading: usize,
    /// Rappelé quand la liste change (la page Plugins).
    on_change: Vec<Rc<dyn Fn()>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ServerPart {
    pub id: String,
    pub name: String,
    pub version: String,
    pub sha256: String,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

fn with<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with(|h| f(&mut h.borrow_mut()))
}

fn changed() {
    let cbs = with(|h| h.on_change.clone());
    for f in cbs {
        f();
    }
}

/// Rappelé quand les plugins changent (installés, démarrés, en erreur).
pub fn on_change(f: impl Fn() + 'static) {
    with(|h| h.on_change.push(Rc::new(f)));
}

pub fn installed() -> Vec<Installed> {
    with(|h| h.installed.clone())
}

pub fn error_of(id: &str) -> Option<String> {
    with(|h| h.errors.get(id).cloned())
}

pub fn pages() -> Vec<PageDef> {
    with(|h| h.pages.clone())
}

pub fn server_parts() -> Option<Vec<ServerPart>> {
    with(|h| h.server_parts.clone())
}

pub fn syncing() -> bool {
    with(|h| h.syncing)
}

/// Préférences › Support des plugins. Désactivé (le choix de départ), rien n'est
/// lu ni démarré : ni archive en mémoire, ni requête.
pub fn enabled() -> bool {
    let chosen = app().prefs.borrow().plugins;
    chosen.unwrap_or_else(|| {
        // Avant ce réglage, les plugins étaient toujours là : qui en a les garde.
        let s = load_state();
        !s.plugins.is_empty() || !s.accepted_servers.is_empty()
    })
}

pub fn set_support(on: bool) {
    let a = app();
    a.prefs.borrow_mut().plugins = Some(on);
    a.save_prefs();
    if on {
        init();
        if a.session().is_some() {
            start_all();
        }
    } else {
        stop_all();
        with(|h| h.installed.clear());
    }
    a.update_navigation();
    changed();
}

/// Lit les plugins de l'appareil (au démarrage de l'application), s'ils sont
/// activés.
pub fn init() {
    if !enabled() {
        return;
    }
    let state = load_state();
    let mut list = Vec::new();
    for (id, s) in &state.plugins {
        let Ok(bytes) = std::fs::read(archive_path(id)) else {
            continue;
        };
        match package::read(&bytes) {
            Ok(pkg) if pkg.manifest.id == *id => list.push(Installed {
                pkg,
                enabled: s.enabled,
                source: s.source.clone(),
            }),
            _ => {}
        }
    }
    list.sort_by(|a, b| {
        a.pkg
            .manifest
            .name
            .to_lowercase()
            .cmp(&b.pkg.manifest.name.to_lowercase())
    });
    with(|h| h.installed = list);
}

fn current_base() -> Option<String> {
    app().session().map(|s| s.api.base.clone())
}

/// Cet appareil accepte les plugins du serveur connecté.
pub fn server_accepted() -> bool {
    current_base()
        .map(|b| load_state().accepted_servers.contains(&b))
        .unwrap_or(false)
}

/// Ce qui ne tourne pas ici, ou pas maintenant, et pourquoi (None : il peut tourner).
pub fn why_not(p: &Installed) -> Option<String> {
    if !p.pkg.manifest.universal() {
        return Some(tr(
            "Plugin du client Angular seulement (il contient du code, ou change son apparence)",
        ));
    }
    if !p.pkg.manifest.runs_here() {
        return Some(tr("Pas pour ce système"));
    }
    if p.from_server() {
        if Some(p.source.clone()) != current_base().map(|b| server_source(&b)) {
            return Some(tr("Plugin d'un autre serveur"));
        }
        if !server_has_plugins() {
            return Some(tr("PluginEngine n'est pas installé sur ce serveur"));
        }
        if !server_accepted() {
            return Some(tr(
                "Les plugins du serveur ne sont pas acceptés sur cet appareil",
            ));
        }
    }
    None
}

/// Démarre les plugins activés (connexion à un compte).
pub fn start_all() {
    stop_all();
    for p in installed() {
        if p.enabled {
            start(&p);
        }
    }
    sync_server_parts();
    changed();
}

/// Arrête tout (déconnexion, changement de compte).
pub fn stop_all() {
    let ids: Vec<String> = with(|h| h.running.keys().cloned().collect());
    for id in ids {
        stop(&id);
    }
    with(|h| h.server_parts = None);
}

fn start(p: &Installed) {
    let id = p.pkg.manifest.id.clone();
    if with(|h| h.running.contains_key(&id)) || why_not(p).is_some() {
        return;
    }
    let Some(view) = p.pkg.manifest.view.as_deref().and_then(|v| p.pkg.text(v)) else {
        return;
    };
    let plan = match engine::read(&view) {
        Ok(plan) => Rc::new(plan),
        Err(e) => return note(&id, &e),
    };
    with(|h| {
        h.errors.remove(&id);
        h.running.insert(id.clone(), plan.clone());
    });
    for page in &plan.pages {
        let need = if page.slot.is_some() { "ui.panels" } else { "ui.pages" };
        if !allowed(p, need) {
            note(&id, &tr1("Permission non déclarée : {0}", need));
            continue;
        }
        let title = say(&plan, &page.title);
        match &page.slot {
            Some(slot) => {
                let def = PanelDef { plugin: id.clone(), id: page.id.clone(), title, slot: slot.clone() };
                with(|h| h.panels.push(def));
            }
            None => {
                let route = route_of(&id, &page.id, &title);
                let def = PageDef { plugin: id.clone(), id: page.id.clone(), title, icon: page.icon.clone(), route };
                with(|h| h.pages.push(def));
            }
        }
    }
    app().update_navigation();
}

/// Un texte du plugin dans la langue de l'application.
fn say(plan: &Plan, text: &str) -> String {
    plan.strings.get(language()).and_then(|m| m.get(text)).cloned().unwrap_or_else(|| text.to_string())
}

fn language() -> &'static str {
    if crate::i18n::english() {
        "en"
    } else {
        "fr"
    }
}

fn stop(id: &str) {
    with(|h| {
        h.running.remove(id);
        h.pages.retain(|p| p.plugin != id);
        h.panels.retain(|p| p.plugin != id);
        let gone: Vec<String> = h
            .views
            .iter()
            .filter(|(_, v)| v.plugin == id)
            .map(|(k, _)| k.clone())
            .collect();
        for k in gone {
            if let Some(v) = h.views.remove(&k) {
                v.body.clear();
            }
        }
    });
    app().update_navigation();
}

/// Une erreur montrée dans la page Plugins.
fn note(id: &str, why: &str) {
    with(|h| {
        h.errors
            .insert(id.to_string(), why.chars().take(500).collect())
    });
}

pub fn plugin(id: &str) -> Option<Installed> {
    with(|h| {
        h.installed
            .iter()
            .find(|p| p.pkg.manifest.id == id)
            .cloned()
    })
}

fn allowed(p: &Installed, perm: &str) -> bool {
    p.pkg.manifest.permissions.iter().any(|x| x == perm)
}

/// L'adresse d'une requête, si le plugin y a droit. La même règle que le
/// client Angular.
fn address(p: &Installed, r: &Request) -> Result<String, String> {
    let s = &r.path;
    let ok = s.starts_with('/') && !s.starts_with("//") && !s.contains("..") && s.len() < 300 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"/_.:%~-".contains(&c));
    if !ok {
        return Err(format!("invalid path {s}"));
    }
    if r.from == From::Plugin {
        return Ok(format!("/plugin-api/{}{s}", p.pkg.manifest.id));
    }
    let need = if r.method == "GET" { "server.read" } else { "server.write" };
    if !allowed(p, need) {
        return Err(tr1("Permission non déclarée : {0}", need));
    }
    // Ni la session, ni les plugins ; « %2F » n'y mène pas non plus
    let plain = s.to_lowercase().replace("%2f", "/");
    let first = plain.trim_start_matches('/').split('/').next().unwrap_or_default();
    if ["auth", "server-plugins", "plugin-api"].contains(&first) || first.contains('%') {
        return Err(format!("path not allowed {s}"));
    }
    Ok(s.clone())
}

fn ask(a: &crate::api::Api, path: &str, r: &Request) -> crate::api::ApiResult<Value> {
    let q: Vec<(&str, String)> = r.query.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    if r.method == "GET" {
        a.get::<Value>(path, &q)
    } else {
        a.send_q::<Value, Value>(r.method, path, &q, Some(&r.body).filter(|b| !b.is_null()))
    }
}

/// Ce que l'appareil garde pour ce plugin.
fn read_storage(id: &str) -> Map<String, Value> {
    std::fs::read(storage_path(id))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Langue, unité et heure de l'appareil, pour les expressions.
struct Here;

impl Local for Here {
    fn number(&self, f: f64) -> String {
        let s = format::num(f, 2);
        if f.fract() == 0.0 {
            format::num(f, 0)
        } else {
            s.trim_end_matches('0').trim_end_matches([',', '.']).to_string()
        }
    }
    fn fixed(&self, f: f64, digits: usize) -> String {
        format::num(f, digits)
    }
    fn temp(&self, celsius: f64) -> String {
        format::with_symbol(Some(celsius))
    }
    fn date(&self, iso: &str) -> Option<String> {
        format::parse_str(iso).map(format::ddmm)
    }
    fn time(&self, iso: &str) -> Option<String> {
        format::parse_str(iso).map(format::hhmm)
    }
    fn millis(&self, iso: Option<&str>) -> Option<i64> {
        match iso {
            Some(s) => format::parse_str(s).map(|d| d.timestamp_millis()),
            None => Some(chrono::Utc::now().timestamp_millis()),
        }
    }
    fn iso(&self, millis: i64) -> String {
        chrono::DateTime::from_timestamp_millis(millis).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default()
    }
}

/// Les pages de l'app des deux clients (`/app/room/12`…).
pub fn navigate(to: &str) {
    if !components::valid_route(to) {
        return;
    }
    let path = to
        .split('?')
        .next()
        .unwrap_or("")
        .trim_start_matches("/app/");
    let parts: Vec<&str> = path.split('/').collect();
    let a = app();
    match parts.as_slice() {
        ["overview"] => a.goto_top("overview"),
        ["room", n] => a.open_room(n.parse().unwrap_or(0)),
        ["plugin", p, v] => {
            if let Some(pg) = pages().into_iter().find(|x| x.plugin == *p && x.id == *v) {
                a.goto(pg.route, None);
            }
        }
        [page] => a.goto(page, None),
        _ => {}
    }
}

// ── Vues ────────────────────────────────────────────────────────────────

/// La page d'un plugin et son plan.
fn page_of(plugin: &str, view: &str) -> Option<(Rc<Plan>, engine::Page)> {
    let plan = with(|h| h.running.get(plugin).cloned())?;
    let page = plan.pages.iter().find(|p| p.id == view)?.clone();
    Some((plan, page))
}

/// Ce que voient les expressions d'une vue ouverte.
fn vars(instance: &str) -> Option<Map<String, Value>> {
    let (owner, mut m) = with(|h| {
        let v = h.views.get(instance)?;
        let mut m = Map::new();
        m.insert("data".into(), Value::Object(v.data.clone()));
        m.insert("error".into(), Value::Object(v.errors.clone()));
        m.insert("state".into(), Value::Object(v.state.clone()));
        m.insert("values".into(), Value::Object(v.values.borrow().clone()));
        m.insert("context".into(), v.context.clone());
        m.insert("lang".into(), json!(language()));
        Some((v.plugin.clone(), m))
    })?;
    if plugin(&owner).is_some_and(|p| allowed(&p, "account")) {
        if let Some(s) = app().session() {
            m.insert("account".into(), json!({ "username": s.user.username, "role": format!("{:?}", s.role()).to_uppercase() }));
        }
    }
    Some(m)
}

fn scope(plan: &Plan, vars: Map<String, Value>, display: bool) -> Scope<'_> {
    Scope { vars, local: &Here, display, strings: plan.strings.get(language()) }
}

/// Demande ce qui manque ou a changé, puis montre la vue quand tout est là.
/// `force` : tout relire.
fn update(instance: &str, force: bool) {
    let Some((owner, view)) = with(|h| {
        let v = h.views.get_mut(instance)?;
        if force {
            v.asked.clear();
        }
        Some((v.plugin.clone(), v.view.clone()))
    }) else {
        return;
    };
    let (Some((plan, page)), Some(p), Some(vars)) = (page_of(&owner, &view), plugin(&owner), vars(instance)) else { return };
    let mut s = scope(&plan, vars, false);
    for second in [false, true] {
        for source in page.sources.iter().filter(|x| x.second == second) {
            let wanted = source.wanted(&mut s);
            let known = with(|h| h.views.get(instance).and_then(|v| v.asked.get(&source.name).cloned()));
            if known.is_some() && known == wanted.clone().ok() {
                continue;
            }
            fetch(instance, &p, &source.name, wanted);
        }
        // Les sources qui se servent des autres les attendent
        if with(|h| h.views.get(instance).is_none_or(|v| v.waiting > 0)) {
            return;
        }
        if !second {
            let Some(vars) = self::vars(instance) else { return };
            s.vars = vars;
        }
    }
    draw(instance, &plan, &page);
}

/// Une source lue ; sa réponse rappelle `update`.
fn fetch(instance: &str, p: &Installed, name: &str, wanted: Result<Wanted, String>) {
    let settle = |instance: &str, name: &str, ticket: u64, r: Result<Value, String>| {
        with(|h| {
            let Some(v) = h.views.get_mut(instance) else { return false };
            if v.tickets.get(name) != Some(&ticket) {
                return false; // une demande plus récente est partie
            }
            match r {
                Ok(x) => {
                    v.errors.remove(name);
                    v.data.insert(name.into(), x);
                }
                Err(e) => {
                    v.data.remove(name);
                    v.errors.insert(name.into(), json!(e));
                }
            }
            true
        })
    };
    let ticket = with(|h| {
        h.seq += 1;
        let t = h.seq;
        if let Some(v) = h.views.get_mut(instance) {
            v.tickets.insert(name.into(), t);
            if let Ok(w) = &wanted {
                v.asked.insert(name.into(), w.clone());
            }
        }
        t
    });
    let (list, one) = match wanted {
        Err(e) => return drop(settle(instance, name, ticket, Err(e))),
        Ok(Wanted::Nothing) => return drop(settle(instance, name, ticket, Ok(Value::Null))),
        Ok(Wanted::One(r)) => (vec![r], true),
        Ok(Wanted::Each(l)) => (l, false),
    };
    let ready: Result<Vec<(String, Request)>, String> = list.into_iter().map(|r| Ok((address(p, &r)?, r))).collect();
    let ready = match ready {
        Ok(l) => l,
        Err(e) => {
            note(&p.pkg.manifest.id, &e);
            return drop(settle(instance, name, ticket, Err(e)));
        }
    };
    with(|h| {
        if let Some(v) = h.views.get_mut(instance) {
            v.waiting += 1;
        }
    });
    let (instance, name) = (instance.to_string(), name.to_string());
    request(
        move |a| ready.iter().map(|(path, r)| ask(a, path, r)).collect::<Result<Vec<Value>, _>>(),
        move |r| {
            settle(&instance, &name, ticket, r.map_err(|e| e.message).map(|mut l| if one { l.pop().unwrap_or(Value::Null) } else { Value::Array(l) }));
            with(|h| {
                if let Some(v) = h.views.get_mut(&instance) {
                    v.waiting = v.waiting.saturating_sub(1);
                }
            });
            update(&instance, false);
        },
    );
}

fn draw(instance: &str, plan: &Plan, page: &engine::Page) {
    let Some(vars) = vars(instance) else { return };
    let Some((owner, body, values, errors)) = with(|h| h.views.get(instance).map(|v| (v.plugin.clone(), v.body.clone(), v.values.clone(), v.errors.clone()))) else { return };
    let failed = page.sources.iter().filter(|s| !s.optional).find_map(|s| errors.get(&s.name).and_then(Value::as_str));
    let shown = match failed {
        Some(e) => Err(e.to_string()),
        None => page.show(&mut scope(plan, vars, true)).and_then(|t| components::check(&t)).inspect_err(|e| note(&owner, &format!("{} : {e}", page.id))),
    };
    body.clear();
    match shown {
        Ok(tree) => components::render(&tree, &body, &ctx_for(&owner, instance, values)),
        Err(e) => {
            body.add_widget(&ui::message(&tr("Indisponible"), &e, Tone::Warning));
            let again = ui::button(StandardIcon::Refresh, &tr("Réessayer"), ButtonStyle::Flat);
            again.set_halign(Align::Start);
            let i = instance.to_string();
            again.clicked().connect(move |_| update(&i, true));
            body.add_widget(&again);
        }
    }
}

fn ctx_for(owner: &str, instance: &str, values: Rc<RefCell<Map<String, Value>>>) -> Ctx {
    let (i, p) = (instance.to_string(), owner.to_string());
    Ctx {
        values,
        action: Rc::new(move |action: &str, data: Map<String, Value>| {
            // Après le clic : la vue peut être refaite, son bouton avec elle
            let (i, action) = (i.clone(), action.to_string());
            Timer::single_shot(0, move || act(&i, &action, 0, Rc::new(Value::Object(data.clone()))));
        }),
        image: Rc::new(move |path: &str| plugin(&p).and_then(|p| p.pkg.files.get(path).cloned())),
        navigate: Rc::new(|to: &str| navigate(to)),
    }
}

/// Les étapes de `action`, à partir de `from` ; une requête ou une question
/// reprend ici quand elle a sa réponse.
fn act(instance: &str, action: &str, from: usize, event: Rc<Value>) {
    let Some((owner, view)) = with(|h| h.views.get(instance).map(|v| (v.plugin.clone(), v.view.clone()))) else { return };
    let (Some((plan, page)), Some(p)) = (page_of(&owner, &view), plugin(&owner)) else { return };
    let name = p.pkg.manifest.name.clone();
    let mut force = false;
    for (i, (_, step)) in page.steps(action).into_iter().enumerate().skip(from) {
        let Some(mut vars) = vars(instance) else { return };
        vars.insert("event".into(), (*event).clone());
        let mut s = scope(&plan, vars, true);
        if !page.happens(action, i, &s) {
            continue;
        }
        let words = |s: &mut Scope, t: &engine::Template, max: usize| -> String {
            match t.fill(s) {
                Ok(Value::String(x)) => x.chars().take(max).collect(),
                Ok(Value::Null) | Err(_) => String::new(),
                Ok(x) => x.to_string().chars().take(max).collect(),
            }
        };
        match step {
            Step::Set(t) => {
                s.display = false;
                if let Ok(Value::Object(new)) = t.fill(&mut s) {
                    let kept = with(|h| {
                        let v = h.views.get_mut(instance)?;
                        v.state.extend(new);
                        let kept: Map<String, Value> = page.remember.iter().filter_map(|k| Some((k.clone(), v.state.get(k)?.clone()))).collect();
                        Some(kept).filter(|k| !k.is_empty())
                    });
                    if let Some(kept) = kept {
                        let mut all = read_storage(&owner);
                        all.extend(kept);
                        let b = serde_json::to_vec(&all).unwrap_or_default();
                        if b.len() <= 1024 * 1024 {
                            let _ = write_atomic(&storage_path(&owner), &b);
                        }
                    }
                }
            }
            Step::Send(x) => {
                s.display = false;
                let ready = x.request(&mut s).and_then(|r| Ok((address(&p, &r)?, r)));
                let (path, r) = match ready {
                    Ok(x) => x,
                    Err(e) => {
                        note(&owner, &e);
                        return app().toast(&format!("{name} · {e}"), Tone::Error);
                    }
                };
                let (instance, action) = (instance.to_string(), action.to_string());
                request(
                    move |a| ask(a, &path, &r),
                    move |r| match r {
                        Ok(v) => {
                            if let Some(k) = x.into {
                                with(|h| h.views.get_mut(&instance).map(|w| w.state.insert(k, v)));
                            }
                            act(&instance, &action, i + 1, event);
                        }
                        Err(e) => {
                            app().toast(&format!("{name} · {}", e.message), Tone::Error);
                            update(&instance, false);
                        }
                    },
                );
                return;
            }
            Step::Confirm(t) => {
                let (instance, action, event) = (instance.to_string(), action.to_string(), event.clone());
                let text = words(&mut s, &t, 500);
                return ui::confirm(&name, &text, &tr("Continuer"), false, move || act(&instance, &action, i + 1, event.clone()));
            }
            Step::Toast { text, tone } => {
                let tone = match tone.as_str() {
                    "bad" => Tone::Error,
                    "good" => Tone::Success,
                    "warn" => Tone::Warning,
                    _ => Tone::Neutral,
                };
                app().toast(&format!("{name} · {}", words(&mut s, &text, 200)), tone);
            }
            Step::Notify { title, text } => {
                if allowed(&p, "notifications") {
                    let _ = app().app.notify(&format!("{name} · {}", words(&mut s, &title, 100)), &words(&mut s, &text, 300));
                } else {
                    note(&owner, &tr1("Permission non déclarée : {0}", "notifications"));
                }
            }
            Step::Navigate(t) => {
                s.display = false;
                let to = words(&mut s, &t, 300);
                return navigate(&to);
            }
            Step::Reload => force = true,
            Step::Clear => with(|h| {
                if let Some(v) = h.views.get(instance) {
                    v.values.borrow_mut().clear();
                }
            }),
        }
    }
    update(instance, force);
}

/// Ouvre la vue `view` du plugin dans `body` ; son instance (pour la fermer).
fn open_view(plugin: &str, view: &str, context: Value, body: &VBoxLayout) -> String {
    let page = page_of(plugin, view).map(|(_, p)| p);
    let mut state = page.as_ref().map(|p| p.state.clone()).unwrap_or_default();
    // Partagé par les vues du plugin
    let keep = page.as_ref().map(|p| p.remember.clone()).unwrap_or_default();
    state.extend(read_storage(plugin).into_iter().filter(|(k, _)| keep.contains(k)));
    let instance = with(|h| {
        h.seq += 1;
        format!("v{}", h.seq)
    });
    // Relue tant qu'elle est ouverte : le minuteur part avec elle
    let refresh = page.and_then(|p| p.refresh).map(|secs| {
        let t = Timer::with_interval(secs * 1000);
        let i = instance.clone();
        t.timeout().connect(move |_| update(&i, true));
        t.start();
        t
    });
    with(|h| {
        h.views.insert(
            instance.clone(),
            OpenView {
                plugin: plugin.to_string(),
                view: view.to_string(),
                context,
                body: body.clone(),
                values: Rc::default(),
                state,
                data: Map::new(),
                errors: Map::new(),
                asked: HashMap::new(),
                tickets: HashMap::new(),
                waiting: 0,
                _refresh: refresh,
            },
        )
    });
    body.add_widget(&loading());
    update(&instance, false);
    instance
}

fn close_view(instance: &str) {
    let v = with(|h| h.views.remove(instance));
    drop(v);
}

fn loading() -> HBoxLayout {
    let h = HBoxLayout::with_spacing(10);
    let s = Spinner::new();
    s.set_active(true);
    s.set_size(18);
    h.add_widget(&s);
    h.add_widget(&ui::dim(&tr("Chargement…")));
    h
}

/// Ce qui identifie les panneaux de `slot` (pour ne les rouvrir que s'ils changent).
pub fn panels_key(slot: &str) -> String {
    with(|h| {
        h.panels
            .iter()
            .filter(|p| p.slot == slot)
            .map(|p| format!("{}/{}", p.plugin, p.id))
            .collect::<Vec<_>>()
            .join(",")
    })
}

thread_local! {
    /// Les vues ouvertes par conteneur (Aperçu, salle) : refermées quand il se remplit à nouveau.
    static SLOTS: RefCell<HashMap<u64, Vec<String>>> = RefCell::new(HashMap::new());
}

/// Les panneaux des plugins pour `slot` (« dashboard », « room ») dans `into`,
/// avec `context` (la salle). `key` : le conteneur (ses vues précédentes sont fermées).
pub fn fill_panels(key: u64, slot: &str, context: Value, into: &VBoxLayout) {
    let old = SLOTS
        .with(|s| s.borrow_mut().remove(&key))
        .unwrap_or_default();
    for i in old {
        close_view(&i);
    }
    into.clear();
    let panels: Vec<PanelDef> = with(|h| {
        h.panels
            .iter()
            .filter(|p| p.slot == slot)
            .cloned()
            .collect()
    });
    into.set_visible(!panels.is_empty());
    let mut open = Vec::new();
    for p in panels {
        let card = Card::new();
        card.set_class("panel", true);
        let v = VBoxLayout::with_spacing(12);
        let head = HBoxLayout::new();
        head.set_class("card-head", true);
        let ic = Icon::new(StandardIcon::Extensions);
        ic.set_class("section-icon", true);
        head.add_widget(&ic);
        let t = ui::text(&p.title, "panel-title");
        t.set_hexpand(true);
        head.add_widget(&t);
        let name = plugin(&p.plugin)
            .map(|x| x.pkg.manifest.name)
            .unwrap_or_default();
        head.add_widget(&Badge::new(&name, Tone::Neutral));
        v.add_widget(&head);
        let body = VBoxLayout::with_spacing(12);
        v.add_widget(&body);
        card.set_layout(&v);
        into.add_widget(&card);
        open.push(open_view(&p.plugin, &p.id, context.clone(), &body));
    }
    SLOTS.with(|s| s.borrow_mut().insert(key, open));
}

// ── Pages des plugins ───────────────────────────────────────────────────

struct PluginPage {
    root: ScrollArea,
    body: VBoxLayout,
    title: Label,
    plugin: String,
    view: String,
    instance: RefCell<Option<String>>,
}

impl Page for PluginPage {
    fn show(&self, _arg: Option<i64>) {
        if let Some(i) = self.instance.borrow_mut().take() {
            close_view(&i);
        }
        self.body.clear();
        if let Some(pg) = pages()
            .into_iter()
            .find(|p| p.plugin == self.plugin && p.id == self.view)
        {
            self.title.set_text(&pg.title);
        }
        if !with(|h| h.running.contains_key(&self.plugin)) {
            self.body.add_widget(&ui::empty_state(
                StandardIcon::Extensions,
                &tr("Plugin arrêté"),
                &tr("Activez-le dans Plugins."),
            ));
            return;
        }
        let i = open_view(&self.plugin, &self.view, Value::Null, &self.body);
        *self.instance.borrow_mut() = Some(i);
    }
    fn leave(&self) {
        if let Some(i) = self.instance.borrow_mut().take() {
            close_view(&i);
        }
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(self.title.text())
    }
}

/// La page de l'application d'une page de plugin (inscrite une fois).
fn route_of(plugin: &str, view: &str, title: &str) -> &'static str {
    let key = format!("plugin/{plugin}/{view}");
    if let Some(r) = with(|h| h.routes.get(&key).copied()) {
        return r;
    }
    let route: &'static str = Box::leak(key.clone().into_boxed_str());
    let root = ScrollArea::new();
    root.set_class("page", true);
    let col = VBoxLayout::new();
    col.set_class("page-body", true);
    let head = HBoxLayout::new();
    head.set_class("page-head", true);
    let titles = VBoxLayout::new();
    titles.set_class("page-titles", true);
    let eyebrow = Label::new(&plugin_name(plugin));
    eyebrow.set_class("eyebrow", true);
    let t = Label::new(title);
    t.set_class("page-title", true);
    titles.add_widget(&eyebrow);
    titles.add_widget(&t);
    head.add_widget(&titles);
    col.add_widget(&head);
    let body = VBoxLayout::with_spacing(16);
    col.add_widget(&body);
    root.set_widget(&col);
    let page = Rc::new(PluginPage {
        root: root.clone(),
        body,
        title: t,
        plugin: plugin.to_string(),
        view: view.to_string(),
        instance: RefCell::new(None),
    });
    app().register(route, title, &page.root, page.clone());
    with(|h| h.routes.insert(key, route));
    route
}

fn plugin_name(id: &str) -> String {
    plugin(id)
        .map(|p| p.pkg.manifest.name)
        .unwrap_or_else(|| id.to_string())
}

/// Les entrées de la navigation des pages des plugins en marche.
pub fn nav_items() -> Vec<NavItem> {
    pages()
        .into_iter()
        .map(|p| NavItem::new(p.route, &p.title, components::icon(&p.icon)))
        .collect()
}

// ── Installer, activer, retirer ─────────────────────────────────────────

fn persist(p: &Installed, bytes: Option<&[u8]>) -> Result<(), String> {
    if let Some(b) = bytes {
        write_atomic(&archive_path(&p.pkg.manifest.id), b).map_err(|e| e.to_string())?;
    }
    let mut s = load_state();
    s.plugins.insert(
        p.pkg.manifest.id.clone(),
        Saved {
            enabled: p.enabled,
            source: p.source.clone(),
            sha256: p.pkg.sha256.clone(),
            installed_at: chrono::Utc::now().to_rfc3339(),
        },
    );
    save_state(&s);
    Ok(())
}

fn put(p: Installed, bytes: Option<&[u8]>) -> Result<(), String> {
    persist(&p, bytes)?;
    let id = p.pkg.manifest.id.clone();
    stop(&id);
    with(|h| {
        h.installed.retain(|x| x.pkg.manifest.id != id);
        h.installed.push(p.clone());
        h.installed.sort_by(|a, b| {
            a.pkg
                .manifest
                .name
                .to_lowercase()
                .cmp(&b.pkg.manifest.name.to_lowercase())
        });
    });
    if p.enabled && app().session().is_some() {
        start(&p);
    }
    changed();
    Ok(())
}

/// Installe une archive, ou met à jour (après l'accord de l'utilisateur sur les
/// permissions). `source` : « archive » ou l'adresse du dépôt.
pub fn install(bytes: &[u8], source: &str) -> Result<Package, String> {
    let pkg = package::read(bytes)?;
    let mut enabled = true;
    if let Some(old) = plugin(&pkg.manifest.id) {
        if old.from_server() {
            return Err(tr("Un plugin du serveur porte déjà cet identifiant"));
        }
        enabled = old.enabled;
    }
    put(
        Installed {
            pkg: pkg.clone(),
            enabled,
            source: source.into(),
        },
        Some(bytes),
    )?;
    Ok(pkg)
}

pub fn set_enabled(id: &str, on: bool) {
    let Some(mut p) = plugin(id) else { return };
    p.enabled = on;
    let _ = put(p, None);
}

pub fn remove(id: &str) {
    stop(id);
    with(|h| {
        h.installed.retain(|x| x.pkg.manifest.id != id);
        h.errors.remove(id);
    });
    let mut s = load_state();
    s.plugins.remove(id);
    save_state(&s);
    let _ = std::fs::remove_file(archive_path(id));
    let _ = std::fs::remove_file(storage_path(id));
    changed();
}

// ── Plugins du serveur ──────────────────────────────────────────────────

fn server_has_plugins() -> bool {
    let a = app();
    a.session()
        .map(|s| {
            a.server_features(&s.api.base)
                .iter()
                .any(|f| f == "server-plugins")
        })
        .unwrap_or(false)
}

pub fn set_server_accepted(on: bool) {
    let Some(base) = current_base() else { return };
    let mut s = load_state();
    s.accepted_servers.retain(|b| *b != base);
    if on {
        s.accepted_servers.push(base.clone());
    }
    save_state(&s);
    if on {
        sync_server_parts();
    } else {
        let source = server_source(&base);
        for p in installed() {
            if p.source == source {
                remove(&p.pkg.manifest.id);
            }
        }
    }
    changed();
}

/// Les parties client des plugins du serveur : téléchargées (SHA-256 vérifié)
/// et lancées quand elles changent, retirées quand le serveur ne les a plus.
pub fn sync_server_parts() {
    if !enabled() || !server_has_plugins() {
        with(|h| h.server_parts = None);
        return;
    }
    if !server_accepted() || with(|h| h.syncing) {
        with(|h| h.server_parts = Some(h.server_parts.clone().unwrap_or_default()));
        return;
    }
    let Some(base) = current_base() else { return };
    with(|h| h.syncing = true);
    changed();
    let have: HashMap<String, String> = installed()
        .into_iter()
        .map(|p| (p.pkg.manifest.id.clone(), p.pkg.sha256.clone()))
        .collect();
    #[derive(Deserialize)]
    struct List {
        plugins: Vec<ServerPart>,
    }
    request(
        move |a| {
            let list = a.get::<List>("/server-plugins/client", &[])?.plugins;
            let mut got = Vec::new();
            for part in &list {
                if have.get(&part.id) == Some(&part.sha256) {
                    continue;
                }
                let valid = (3..=64).contains(&part.id.len())
                    && part.id.bytes().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-'
                    });
                if !valid {
                    continue;
                }
                got.push((
                    part.id.clone(),
                    part.sha256.clone(),
                    a.get_bytes(&format!("/server-plugins/{}/client.tbplugin", part.id), &[]),
                ));
            }
            Ok((list, got))
        },
        move |r| {
            with(|h| h.syncing = false);
            if current_base().as_deref() != Some(base.as_str()) {
                return;
            }
            let source = server_source(&base);
            match r {
                Ok((list, got)) => {
                    with(|h| h.server_parts = Some(list.clone()));
                    for (id, sha, bytes) in got {
                        let res = bytes.map_err(|e| e.message).and_then(|b| {
                            let pkg = package::read(&b)?;
                            if pkg.sha256 != sha {
                                return Err(tr(
                                    "l'archive reçue n'est pas celle annoncée par le serveur",
                                ));
                            }
                            if pkg.manifest.id != id {
                                return Err(tr("l'archive est celle d'un autre plugin"));
                            }
                            let mine = plugin(&id);
                            if mine.as_ref().map(|m| !m.from_server()).unwrap_or(false) {
                                return Ok(());
                            }
                            let enabled = mine.map(|m| m.enabled).unwrap_or(true);
                            put(
                                Installed {
                                    pkg,
                                    enabled,
                                    source: source.clone(),
                                },
                                Some(&b),
                            )
                        });
                        if let Err(e) = res {
                            with(|h| {
                                h.errors.insert(
                                    id.clone(),
                                    tr1("Partie client du plugin serveur non installée : {0}", e),
                                )
                            });
                        }
                    }
                    for p in installed() {
                        if p.source == source && !list.iter().any(|x| x.id == p.pkg.manifest.id) {
                            remove(&p.pkg.manifest.id);
                        }
                    }
                }
                Err(e) => app().toast(
                    &tr1("Plugins du serveur indisponibles : {0}", e.message),
                    Tone::Error,
                ),
            }
            changed();
        },
    );
}
