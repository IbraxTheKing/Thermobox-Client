//! Les plugins du client natif — les mêmes que ceux du client Angular
//! (`src/app/plugins/`) : une archive `.tbplugin`, son JavaScript (ici dans
//! QuickJS, `js.rs`), l'API `thermobox` et les composants déclaratifs
//! (`components.rs`). Ne tournent ici que les plugins **universels** : ceux qui
//! ajoutent une fonctionnalité (les thèmes, le HTML, le mode Pro / Maison et les
//! onglets sont l'apparence du client Angular).
//!
//! Comme là-bas : chaque appel du plugin est vérifié contre ses permissions,
//! les parties client des plugins du serveur ne tournent que connecté à ce
//! serveur et une fois acceptées sur cet appareil.

pub mod components;
mod js;
pub mod package;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use nativeui::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::app::{app, request, Page};
use crate::i18n::{tr, tr1};
use crate::ui;
use components::Ctx;
use js::{Js, Outgoing};
use package::Package;

// ── Sur l'appareil ──────────────────────────────────────────────────────

fn dir() -> PathBuf {
    crate::store::dir().join("plugins")
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Saved {
    enabled: bool,
    /// « archive », ou « server:<API> » (la partie client d'un plugin de ce serveur).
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
}

#[derive(Default)]
struct Host {
    installed: Vec<Installed>,
    running: HashMap<String, Js>,
    errors: HashMap<String, String>,
    pages: Vec<PageDef>,
    panels: Vec<PanelDef>,
    views: HashMap<String, OpenView>,
    seq: u64,
    tx: Option<nativeui::Sender<(String, Outgoing)>>,
    /// Les pages déjà inscrites dans la fenêtre (une fois chacune).
    routes: HashMap<String, &'static str>,
    /// Ce que le serveur connecté offre (None : pas de plugins serveur).
    server_parts: Option<Vec<ServerPart>>,
    syncing: bool,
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
/// lu ni démarré : ni archive en mémoire, ni fil QuickJS, ni requête.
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
        with(|h| {
            h.installed.clear();
            h.tx = None;
        });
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
    let (tx, rx) = nativeui::channel::<(String, Outgoing)>();
    rx.attach(|(id, m)| receive(&id, m));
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
    with(|h| {
        h.installed = list;
        h.tx = Some(tx);
    });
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
            "Plugin du client Angular seulement (thème, HTML, mode ou onglets)",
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
    let Some(code) = p.pkg.text(p.pkg.manifest.main()) else {
        return;
    };
    let Some(tx) = with(|h| h.tx.clone()) else {
        return;
    };
    let (out, rx) = nativeui::channel::<Outgoing>();
    let pid = id.clone();
    rx.attach(move |m| {
        let _ = tx.send((pid.clone(), m));
    });
    let meta = json!({
        "id": id, "name": p.pkg.manifest.name, "version": p.pkg.manifest.version,
        "permissions": p.pkg.manifest.permissions,
    });
    let js = js::start(meta, code, p.pkg.manifest.main().to_string(), out);
    with(|h| {
        h.errors.remove(&id);
        h.running.insert(id, js);
    });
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

fn fail(id: &str, why: &str) {
    stop(id);
    with(|h| {
        h.errors
            .insert(id.to_string(), why.chars().take(500).collect())
    });
    app().toast(&tr1("Plugin arrêté : {0}", why), Tone::Error);
    changed();
}

fn send(id: &str, v: Value) {
    with(|h| {
        if let Some(js) = h.running.get(id) {
            js.send(v.to_string());
        }
    });
}

fn reply(id: &str, call: u64, r: Result<Value, String>) {
    send(
        id,
        match r {
            Ok(v) => json!({ "t": "reply", "id": call, "ok": true, "value": v }),
            Err(e) => json!({ "t": "reply", "id": call, "ok": false, "error": e }),
        },
    );
}

fn event(id: &str, name: &str, data: Value) {
    send(id, json!({ "t": "event", "name": name, "data": data }));
}

fn receive(id: &str, m: Outgoing) {
    match m {
        Outgoing::Crashed(why) => fail(id, &why),
        Outgoing::Message(json) => {
            let Ok(v) = serde_json::from_str::<Value>(&json) else {
                return;
            };
            match v["t"].as_str() {
                Some("log") => {
                    if std::env::var("TB_DEBUG").is_ok() || v["level"] == "error" {
                        eprintln!("[plugin {id}] {}", v["text"].as_str().unwrap_or_default());
                    }
                }
                Some("call") => {
                    let call = v["id"].as_u64().unwrap_or(0);
                    let method = v["method"].as_str().unwrap_or_default().to_string();
                    let args = v["args"].as_array().cloned().unwrap_or_default();
                    handle(id, call, &method, args);
                }
                _ => {}
            }
        }
    }
}

fn plugin(id: &str) -> Option<Installed> {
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

fn arg_str(a: &[Value], i: usize) -> String {
    match a.get(i) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

/// Un chemin d'API tel que le client Angular l'accepte (`/rooms/12`).
fn api_path(p: &str) -> Result<String, String> {
    let ok = p.starts_with('/')
        && !p.starts_with("//")
        && !p.contains("..")
        && p.len() < 300
        && p.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_.:%-".contains(&c));
    if ok {
        Ok(p.to_string())
    } else {
        Err("invalid path".into())
    }
}

fn query_of(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|o| {
            o.iter()
                .filter(|(_, x)| !x.is_null())
                .map(|(k, x)| {
                    (
                        k.clone(),
                        x.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| x.to_string()),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Une requête au serveur avec les droits du compte, réponse au plugin.
fn server_call(
    id: &str,
    call: u64,
    method: String,
    path: String,
    body: Value,
    query: Vec<(String, String)>,
) {
    let pid = id.to_string();
    request(
        move |a| {
            let q: Vec<(&str, String)> =
                query.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            if method == "GET" {
                a.get::<Value>(&path, &q)
            } else {
                a.send_q::<Value, Value>(
                    &method,
                    &path,
                    &q,
                    if body.is_null() { None } else { Some(&body) },
                )
            }
        },
        move |r| reply(&pid, call, r.map_err(|e| e.message)),
    );
}

fn handle(id: &str, call: u64, method: &str, a: Vec<Value>) {
    let Some(p) = plugin(id) else { return };
    let need = |perm: &str| -> Result<(), String> {
        if allowed(&p, perm) {
            Ok(())
        } else {
            Err(format!("permission \"{perm}\" not granted"))
        }
    };
    let r: Result<Value, String> = (|| {
        match method {
        "server.request" => {
            let m = arg_str(&a, 0).to_uppercase();
            if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&m.as_str()) {
                return Err("method not allowed".into());
            }
            need(if m == "GET" { "server.read" } else { "server.write" })?;
            let path = api_path(&arg_str(&a, 1))?;
            if path.starts_with("/auth") || path.starts_with("/server-plugins") || path.starts_with("/plugin-api") {
                return Err("path not allowed".into());
            }
            server_call(id, call, m, path, a.get(2).cloned().unwrap_or(Value::Null), query_of(a.get(3).unwrap_or(&Value::Null)));
            Err(String::new())
        }
        "api.request" => {
            let m = arg_str(&a, 0).to_uppercase();
            if !["GET", "POST", "PUT", "DELETE"].contains(&m.as_str()) {
                return Err("method not allowed".into());
            }
            let path = api_path(&arg_str(&a, 1))?;
            server_call(id, call, m, format!("/plugin-api/{id}{path}"), a.get(2).cloned().unwrap_or(Value::Null), query_of(a.get(3).unwrap_or(&Value::Null)));
            Err(String::new())
        }
        "ui.page" => {
            need("ui.pages")?;
            let d = a.first().cloned().unwrap_or(Value::Null);
            let vid = d["id"].as_str().unwrap_or_default().to_string();
            if vid.is_empty() || vid.len() > 40 || !vid.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') {
                return Err("ui.page: id of lowercase letters, digits and -".into());
            }
            let title: String = d["title"].as_str().unwrap_or(&p.pkg.manifest.name).chars().take(40).collect();
            let icon = d["icon"].as_str().unwrap_or("box").to_string();
            let route = route_of(id, &vid, &title);
            with(|h| {
                h.pages.retain(|x| !(x.plugin == id && x.id == vid));
                if h.pages.iter().filter(|x| x.plugin == id).count() >= 5 {
                    return Err("5 pages at most".to_string());
                }
                h.pages.push(PageDef { plugin: id.to_string(), id: vid, title, icon, route });
                Ok(())
            })?;
            app().update_navigation();
            Ok(Value::Null)
        }
        "ui.panel" => {
            need("ui.panels")?;
            let d = a.first().cloned().unwrap_or(Value::Null);
            let vid = d["id"].as_str().unwrap_or_default().to_string();
            let slot = d["slot"].as_str().unwrap_or("dashboard").to_string();
            if !["dashboard", "room"].contains(&slot.as_str()) {
                return Err("ui.panel: slot dashboard or room".into());
            }
            let title: String = d["title"].as_str().unwrap_or(&p.pkg.manifest.name).chars().take(60).collect();
            with(|h| {
                h.panels.retain(|x| !(x.plugin == id && x.id == vid));
                h.panels.push(PanelDef { plugin: id.to_string(), id: vid, title, slot });
            });
            app().refresh_page();
            Ok(Value::Null)
        }
        "ui.show" => {
            let instance = arg_str(&a, 0);
            let tree = components::check(a.get(1).unwrap_or(&Value::Null))?;
            show_tree(id, &instance, tree)?;
            Ok(Value::Null)
        }
        "ui.render" => Err(tr("view.render (HTML) n'existe que dans le client Angular : utilisez view.show (composants)")),
        "ui.closeView" => Ok(Value::Null),
        "ui.toast" => {
            let tone = match arg_str(&a, 1).as_str() {
                "error" => Tone::Error,
                "success" => Tone::Success,
                "warning" => Tone::Warning,
                _ => Tone::Neutral,
            };
            let text: String = arg_str(&a, 0).chars().take(200).collect();
            app().toast(&format!("{} · {text}", p.pkg.manifest.name), tone);
            Ok(Value::Null)
        }
        "ui.navigate" => {
            navigate(&arg_str(&a, 0));
            Ok(Value::Null)
        }
        "ui.context" => Ok(json!({ "client": "native", "theme": if crate::theme::dark() { "dark" } else { "light" }, "language": if crate::i18n::english() { "en" } else { "fr" } })),
        "storage.get" => {
            let all = read_storage(id);
            Ok(all.get(&arg_str(&a, 0)).cloned().unwrap_or(Value::Null))
        }
        "storage.set" => {
            let mut all = read_storage(id);
            let k = arg_str(&a, 0);
            match a.get(1) {
                None | Some(Value::Null) => {
                    all.remove(&k);
                }
                Some(v) => {
                    all.insert(k, v.clone());
                }
            }
            let b = serde_json::to_vec(&all).unwrap_or_default();
            if b.len() > 1024 * 1024 {
                return Err("storage: 1 MB at most".into());
            }
            write_atomic(&storage_path(id), &b).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "account.get" => {
            need("account")?;
            let s = app().session().ok_or("not connected")?;
            Ok(json!({ "username": s.user.username, "role": format!("{:?}", s.role()).to_uppercase(), "server": s.api.base }))
        }
        "notify" => {
            need("notifications")?;
            let a2 = app();
            a2.app.notify(&arg_str(&a, 0).chars().take(100).collect::<String>(), &arg_str(&a, 1).chars().take(300).collect::<String>()).ok();
            Ok(Value::Null)
        }
        m if m.starts_with("ui.mode") || m.starts_with("ui.tabs") || m == "ui.css" => Err(format!("{m}: Angular client only")),
        _ => Err(format!("unknown call {method}")),
    }
    })();
    // Err("") : la réponse viendra plus tard (requête en cours)
    match r {
        Err(e) if e.is_empty() => {}
        r => reply(id, call, r),
    }
}

fn read_storage(id: &str) -> Map<String, Value> {
    std::fs::read(storage_path(id))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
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

fn ctx_for(owner: &str, instance: &str, values: Rc<RefCell<Map<String, Value>>>) -> Ctx {
    let (p1, i1, v1) = (owner.to_string(), instance.to_string(), values.clone());
    let p2 = owner.to_string();
    Ctx {
        values,
        action: Rc::new(move |action: &str, data: Map<String, Value>| {
            let view = with(|h| h.views.get(&i1).map(|v| v.view.clone()));
            let Some(view) = view else { return };
            let values = Value::Object(v1.borrow().clone());
            event(
                &p1,
                "view:action",
                json!({ "view": view, "instance": i1, "action": action, "values": values, "data": data }),
            );
        }),
        image: Rc::new(move |path: &str| plugin(&p2).and_then(|p| p.pkg.files.get(path).cloned())),
        navigate: Rc::new(|to: &str| navigate(to)),
    }
}

fn show_tree(plugin: &str, instance: &str, tree: Vec<Value>) -> Result<(), String> {
    let v = with(|h| {
        h.views
            .get(instance)
            .map(|v| (v.plugin.clone(), v.body.clone(), v.values.clone()))
    });
    let Some((owner, body, values)) = v else {
        return Err("unknown view instance".into());
    };
    if owner != plugin {
        return Err("unknown view instance".into());
    }
    body.clear();
    let ctx = ctx_for(plugin, instance, values);
    components::render(&tree, &body, &ctx);
    Ok(())
}

/// Ouvre la vue `view` du plugin dans `body` ; son instance (pour la fermer).
fn open_view(plugin: &str, view: &str, context: Value, body: &VBoxLayout) -> String {
    let instance = with(|h| {
        h.seq += 1;
        let i = format!("v{}", h.seq);
        h.views.insert(
            i.clone(),
            OpenView {
                plugin: plugin.to_string(),
                view: view.to_string(),
                context: context.clone(),
                body: body.clone(),
                values: Rc::new(RefCell::new(Map::new())),
            },
        );
        i
    });
    body.add_widget(&loading());
    event(
        plugin,
        "view:open",
        json!({ "view": view, "instance": instance, "context": context }),
    );
    instance
}

fn close_view(instance: &str) {
    if let Some(v) = with(|h| h.views.remove(instance)) {
        event(
            &v.plugin,
            "view:close",
            json!({ "view": v.view, "instance": instance, "context": v.context }),
        );
    }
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

/// Installe une archive choisie par l'utilisateur (après son accord sur les permissions).
pub fn install_archive(bytes: &[u8]) -> Result<Package, String> {
    let pkg = package::read(bytes)?;
    if let Some(old) = plugin(&pkg.manifest.id) {
        if old.from_server() {
            return Err(tr("Un plugin du serveur porte déjà cet identifiant"));
        }
    }
    put(
        Installed {
            pkg: pkg.clone(),
            enabled: true,
            source: "archive".into(),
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
