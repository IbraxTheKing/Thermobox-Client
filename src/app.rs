//! État de l'application et navigation — l'équivalent des services
//! Angular `AuthService`, `ServerService`, `TreeStore`, `PreferencesService`
//! et du routeur (`app.routes.ts`, `shell/`).
//!
//! Tout vit sur le fil de l'interface ; le réseau passe par [`spawn`]
//! (un fil de travail, puis le résultat revient sur le fil de l'interface).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{Node, ServerInfo, TemperatureLimits, Tree, User, UserRole};
use crate::api::{self, Api, ApiError, ApiResult};
use crate::i18n::{tr, tr1, tr2};
use crate::store::{self, Account, Accounts, Preferences};
use crate::{format, theme, ui};

/// Une page de l'application (un écran du routeur Angular).
pub trait Page {
    /// Affichée (`arg` : l'élément d'une page de détail).
    fn show(&self, arg: Option<i64>);
    /// L'arbre ou la session a changé pendant qu'elle est affichée.
    fn refresh(&self) {}
    /// Quittée.
    fn leave(&self) {}
    /// Titre de la page pour `arg` (pages de détail).
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        None
    }
}

/// Un widget dont on ne connaît que l'identifiant.
#[derive(Clone, Copy)]
pub struct Any(pub WidgetId);

impl Widget for Any {
    fn widget_id(&self) -> WidgetId {
        self.0
    }
}

pub fn any(w: &impl Widget) -> Any {
    Any(w.widget_id())
}

/// La session ouverte.
#[derive(Clone)]
pub struct Session {
    pub api: Api,
    pub user: User,
    pub key: String,
}

impl Session {
    pub fn role(&self) -> UserRole {
        self.user.role.unwrap_or(UserRole::Viewer)
    }
    pub fn admin(&self) -> bool {
        self.role() == UserRole::Admin
    }
    pub fn manager(&self) -> bool {
        matches!(self.role(), UserRole::Admin | UserRole::Manager)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Route {
    pub page: String,
    pub arg: Option<i64>,
}

pub struct App {
    pub app: Application,
    pub win: MainWindow,
    pub prefs: RefCell<Preferences>,
    pub accounts: RefCell<Accounts>,
    pub servers: RefCell<store::Servers>,
    pub session: RefCell<Option<Session>>,
    pub tree: RefCell<Option<Rc<Tree>>>,
    /// L'arbre vient d'être (re)chargé.
    pub tree_changed: Signal<()>,
    /// Les préférences ont changé (unité, couleurs, tolérance…).
    pub prefs_changed: Signal<()>,
    /// Style du serveur : "glass" (Maison) ou "panel" (Panneau).
    pub style: RefCell<String>,
    pub limits: RefCell<Option<TemperatureLimits>>,
    pub pages: RefCell<HashMap<&'static str, Rc<dyn Page>>>,
    pub route: RefCell<Option<Route>>,
    pub history: RefCell<Vec<Route>>,
    /// Message à montrer sur l'écran de connexion (session terminée…).
    pub login_notice: RefCell<Option<(String, String, Tone)>>,
    pub update_badge: Cell<bool>,
    tree_loading: Cell<bool>,
    switching: Cell<bool>,
    poll: Timer,
    /// La fenêtre est-elle active, et relectures sautées depuis qu'elle ne l'est plus.
    active: Cell<bool>,
    skipped: Cell<u32>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

pub fn app() -> Rc<App> {
    APP.with(|a| a.borrow().clone().expect("application non démarrée"))
}

/// Travail en arrière-plan, puis `done` sur le fil de l'interface.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = nativeui::channel::<T>();
    let done = RefCell::new(Some(done));
    rx.attach(move |v| {
        if let Some(d) = done.borrow_mut().take() {
            d(v)
        }
    });
    pool().send(Box::new(move || {
        let _ = tx.send(work());
    }));
}

/// Travail en arrière-plan : un petit nombre de fils fixes au lieu d'un
/// fil par requête. Avec un gros serveur (des milliers de salles, des
/// millions de mesures), des centaines de requêtes simultanées faisaient
/// tomber l'application ; ici elles attendent leur tour.
const WORKERS: usize = 6;

type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    tx: std::sync::Mutex<std::sync::mpsc::Sender<Job>>,
}

impl Pool {
    fn send(&self, job: Job) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(job);
        }
    }
}

fn pool() -> &'static Pool {
    static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for i in 0..WORKERS {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("thermobox-{i}")).spawn(move || loop {
                let job = match rx.lock() {
                    Ok(r) => r.recv(),
                    Err(_) => return,
                };
                match job {
                    // Une panique dans un travail ne tue pas le fil.
                    Ok(j) => {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(j));
                    }
                    Err(_) => return,
                }
            });
        }
        Pool { tx: std::sync::Mutex::new(tx) }
    })
}

/// Appel au serveur de la session : `done` reçoit le résultat ; une
/// session expirée ramène à la connexion, un certificat inconnu propose de
/// lui faire confiance.
pub fn request<T: Send + 'static>(
    work: impl FnOnce(&Api) -> ApiResult<T> + Send + 'static,
    done: impl FnOnce(ApiResult<T>) + 'static,
) {
    let Some(api) = app().api() else { return };
    let key = app().session.borrow().as_ref().map(|s| s.key.clone());
    spawn(
        move || work(&api),
        move |r| {
            // Réponse d'une session déjà quittée : ignorée.
            if app().session.borrow().as_ref().map(|s| s.key.clone()) != key {
                return;
            }
            if let Err(e) = &r {
                if e.is(401) {
                    app().expire();
                    return;
                }
            }
            done(r)
        },
    );
}

/// Comme [`request`], une erreur s'affiche en message éphémère.
pub fn call<T: Send + 'static>(work: impl FnOnce(&Api) -> ApiResult<T> + Send + 'static, done: impl FnOnce(T) + 'static) {
    request(work, move |r| match r {
        Ok(v) => done(v),
        Err(e) => app().error(&e),
    })
}

impl App {
    pub fn start(app: Application) -> Rc<App> {
        let prefs = Preferences::load();
        let win = MainWindow::new();
        let me = Rc::new(App {
            app,
            win,
            prefs: RefCell::new(prefs),
            accounts: RefCell::new(Accounts::load()),
            servers: RefCell::new(store::read("servers.json")),
            session: RefCell::new(None),
            tree: RefCell::new(None),
            tree_changed: Signal::new(),
            prefs_changed: Signal::new(),
            style: RefCell::new("panel".into()),
            limits: RefCell::new(None),
            pages: RefCell::new(HashMap::new()),
            route: RefCell::new(None),
            history: RefCell::new(Vec::new()),
            login_notice: RefCell::new(None),
            update_badge: Cell::new(false),
            tree_loading: Cell::new(false),
            switching: Cell::new(false),
            poll: Timer::with_interval(30_000),
            active: Cell::new(true),
            skipped: Cell::new(0),
        });
        APP.with(|a| *a.borrow_mut() = Some(me.clone()));
        api::tls::set_pins(&store::load_pins());
        me.setup_window();
        me
    }

    fn setup_window(self: &Rc<Self>) {
        let w = &self.win;
        w.set_window_title("Thermobox");
        w.resize(1280, 820);
        w.set_minimum_window_size(900, 600);
        w.set_sidebar_title("Thermobox");
        theme::apply();

        let me = self.clone();
        w.current_page_changed().connect(move |p| {
            if me.switching.get() {
                return;
            }
            // Choisie dans la barre latérale : une destination de premier niveau.
            let p = p.clone();
            let me2 = me.clone();
            Timer::single_shot(0, move || me2.open_top(&p));
        });
        let me = self.clone();
        w.back_requested().connect(move |_| me.back());
        let me = self.clone();
        w.action_triggered().connect(move |id| {
            // Entrées du menu du compte, puis raccourcis de la fenêtre.
            if !me.account_menu(id) {
                me.shortcut(id);
            }
        });
        let me = self.clone();
        w.close_requested().connect(move |_| me.app.quit());
        let me = self.clone();
        self.app.appearance_changed().connect(move |_| {
            theme::apply();
            me.prefs_changed.emit(&());
        });
        let me = self.clone();
        self.app.lifecycle().connect(move |e| {
            if let LifecycleEvent::WindowActivated(_, on) = e {
                me.active.set(*on);
                // De retour sur la fenêtre : à jour tout de suite.
                if *on && me.skipped.replace(0) > 0 && me.session.borrow().is_some() {
                    me.reload_tree();
                }
            }
        });
        let me = self.clone();
        self.poll.timeout().connect(move |_| {
            if me.session.borrow().is_some() && me.due(4) {
                me.reload_tree();
            }
        });
    }

    /// Faut-il relire maintenant ? Oui quand la fenêtre est active, ou quand
    /// le système ne le dit pas (NativeUI 1.0 sur ordinateur) ; sinon une fois
    /// sur `every`.
    pub fn due(&self, every: u32) -> bool {
        if self.active.get() {
            return true;
        }
        let n = self.skipped.get() + 1;
        self.skipped.set(n);
        n % every == 0
    }

    pub fn register(&self, id: &'static str, title: &str, root: &impl Widget, page: Rc<dyn Page>) {
        self.win.add_hidden_page(id, title, root);
        self.pages.borrow_mut().insert(id, page);
    }

    pub fn api(&self) -> Option<Api> {
        self.session.borrow().as_ref().map(|s| s.api.clone())
    }

    pub fn session(&self) -> Option<Session> {
        self.session.borrow().clone()
    }

    pub fn tree(&self) -> Option<Rc<Tree>> {
        self.tree.borrow().clone()
    }

    pub fn dark(&self) -> bool {
        theme::dark()
    }

    /// Maison (verre) ou Panneau.
    pub fn home(&self) -> bool {
        self.style.borrow().as_str() == "glass"
    }

    pub fn server_name(&self, base: &str) -> Option<String> {
        self.servers.borrow().get(base).map(|i| i.display_name.clone().unwrap_or_else(|| i.name.clone())).filter(|n| !n.is_empty())
    }

    pub fn server_features(&self, base: &str) -> Vec<String> {
        self.servers.borrow().get(base).map(|i| i.features.clone()).unwrap_or_default()
    }

    pub fn server_label(&self, base: &str) -> String {
        self.server_name(base).unwrap_or_else(|| api::readable(base))
    }

    pub fn remember_server(&self, base: &str, info: ServerInfo) {
        self.servers.borrow_mut().insert(base.to_string(), info);
        store::write("servers.json", &*self.servers.borrow());
    }

    pub fn save_prefs(&self) {
        self.prefs.borrow().save();
        format::set_fahrenheit(self.prefs.borrow().unit == "F");
        theme::apply();
        self.prefs_changed.emit(&());
    }

    // ── Messages ────────────────────────────────────────────────────────

    pub fn toast(&self, text: &str, tone: Tone) {
        self.win.toast(text, tone);
    }

    pub fn error(&self, e: &ApiError) {
        if let Some((host, fp)) = e.certificate.clone() {
            ui::trust_dialog(&host, &fp, || {});
            return;
        }
        self.toast(&e.message, Tone::Error);
    }

    // ── Session ─────────────────────────────────────────────────────────

    /// Démarrage : ouvre le dernier compte utilisé s'il est encore valable.
    pub fn launch(self: &Rc<Self>) {
        let active = {
            let a = self.accounts.borrow();
            a.active.clone().and_then(|k| a.list.iter().find(|x| x.key == k).cloned())
        };
        match active {
            Some(acc) if acc.openable() => self.open_account(&acc),
            _ => self.show_login(),
        }
    }

    pub fn show_login(self: &Rc<Self>) {
        self.poll.stop();
        crate::plugins::stop_all();
        *self.session.borrow_mut() = None;
        *self.tree.borrow_mut() = None;
        self.history.borrow_mut().clear();
        self.win.set_navigation(Vec::new(), Vec::new());
        self.win.set_back_enabled(false);
        self.win.set_shortcuts(Vec::new());
        self.goto_raw("login", None);
    }

    /// Ouvre un compte enregistré (jeton valable) : vérifie `/auth/me`.
    pub fn open_account(self: &Rc<Self>, acc: &Account) {
        let a = Api::new(&acc.server, acc.token.as_deref());
        let acc = acc.clone();
        let me = self.clone();
        spawn(
            move || a.get::<User>("/auth/me", &[]),
            move |r| match r {
                Ok(user) => me.begin(acc, user),
                Err(e) if e.is(401) => {
                    me.forget_token(&acc.key);
                    *me.login_notice.borrow_mut() =
                        Some((tr("Session terminée"), tr("Reconnecte-toi pour continuer."), Tone::Warning));
                    me.show_login();
                }
                Err(e) => {
                    *me.login_notice.borrow_mut() = Some((tr("Connexion impossible"), e.message.clone(), Tone::Error));
                    me.show_login();
                    if e.certificate.is_some() {
                        me.error(&e);
                    }
                }
            },
        );
    }

    /// Connexion réussie (ou compte rouvert).
    pub fn begin(self: &Rc<Self>, mut acc: Account, user: User) {
        acc.user = user.clone();
        acc.seen = chrono::Utc::now().timestamp_millis();
        {
            let mut a = self.accounts.borrow_mut();
            a.list.retain(|x| x.key != acc.key);
            a.list.push(acc.clone());
            a.active = Some(acc.key.clone());
            a.save();
        }
        *self.session.borrow_mut() =
            Some(Session { api: Api::new(&acc.server, acc.token.as_deref()), user: user.clone(), key: acc.key.clone() });
        *self.tree.borrow_mut() = None;
        self.history.borrow_mut().clear();
        if user.must_change_password == Some(true) {
            self.win.set_navigation(Vec::new(), Vec::new());
            self.goto_raw("password", None);
            return;
        }
        // Le style et les limites du serveur, avant la première page.
        let me = self.clone();
        request(
            |a| {
                let s = a.get::<crate::api::models::Settings>("/settings", &[]);
                let l = a.get::<TemperatureLimits>("/server/limits", &[]);
                Ok((s, l))
            },
            move |r: ApiResult<_>| {
                if let Ok((s, l)) = r {
                    if let Ok(s) = s {
                        *me.style.borrow_mut() = s.style;
                    }
                    *me.limits.borrow_mut() = l.ok();
                }
                me.enter();
            },
        );
        let base = acc.server.clone();
        let me = self.clone();
        spawn(move || api::server_info(&base).map(|i| (base, i)), move |r| {
            if let Ok((b, i)) = r {
                me.remember_server(&b, i);
                me.update_navigation();
                // Les parties client des plugins de ce serveur (s'il en a et que l'appareil les accepte)
                crate::plugins::sync_server_parts();
            }
        });
    }

    fn enter(self: &Rc<Self>) {
        self.update_navigation();
        self.set_shortcuts();
        self.win.set_sidebar_visible(!self.prefs.borrow().sidebar_collapsed);
        self.goto_top("overview");
        // `thermobox --open room/12` : ouvre directement une page.
        if let Some(r) = std::env::args().skip_while(|a| a != "--open").nth(1) {
            let mut it = r.splitn(2, '/');
            let page = it.next().unwrap_or("overview").to_string();
            let arg = it.next().and_then(|x| x.parse().ok());
            if self.pages.borrow().contains_key(page.as_str()) {
                self.goto(&page, arg);
            }
        }
        self.reload_tree();
        self.poll.start();
        crate::plugins::start_all();
        crate::notify::start();
        crate::guide::maybe_start();
        let me = self.clone();
        if self.session().map(|s| s.admin()).unwrap_or(false) {
            request(
                |a| a.get::<crate::api::models::UpdatesState>("/updates", &[]),
                move |r| {
                    if let Ok(u) = r {
                        me.update_badge.set(u.update_available);
                        me.update_navigation();
                    }
                },
            );
        }
    }

    pub fn update_navigation(&self) {
        let Some(s) = self.session() else { return };
        let home = self.home();
        let mut items = if home {
            vec![
                NavItem::new("overview", &tr("Maison"), StandardIcon::Home),
                NavItem::new("measurements", &tr("Historique"), StandardIcon::Chart),
                NavItem::new("rooms", &tr("Pièces"), StandardIcon::Grid),
            ]
        } else {
            vec![
                NavItem::new("overview", &tr("Aperçu"), StandardIcon::Grid),
                NavItem::new("rooms", &tr("Salles"), StandardIcon::Building),
                NavItem::new("measurements", &tr("Mesures"), StandardIcon::Chart),
            ]
        };
        // Les pages des plugins, puis la page des plugins
        items.extend(crate::plugins::nav_items());
        if crate::plugins::enabled() {
            items.push(NavItem::new("plugins", &tr("Plugins"), StandardIcon::Extensions));
        }
        if s.manager() {
            items.push(NavItem::new("management", &tr("Gérer"), StandardIcon::Sliders));
        }
        if s.admin() {
            let mut n = NavItem::new("server", &tr("Serveur"), StandardIcon::Server);
            if self.update_badge.get() {
                n.badge = Some("1".into());
            }
            items.push(n);
        }
        let label = self.server_label(&s.api.base);
        let account = NavItem::new("account", &s.user.username, StandardIcon::User)
            .with_subtitle(&label)
            .with_avatar(&format::initial(&s.user.username))
            .with_menu(self.account_items());
        let footer = vec![NavItem::new("preferences", &tr("Préférences"), StandardIcon::Settings), account];
        self.win.set_navigation(items, footer);
    }

    fn account_items(&self) -> MenuModel {
        let a = self.accounts.borrow();
        let active = a.active.clone();
        let mut m = vec![ui::header(&tr("Comptes enregistrés"))];
        for acc in a.sorted() {
            let title = tr2("{0} sur {1}", &acc.user.username, self.server_label(&acc.server));
            m.push(ui::radio(&format!("acc:{}", acc.key), &title, Some(&acc.key) == active.as_ref()));
        }
        m.push(ui::item("acc-add", &tr("Ajouter un compte")).with_icon(StandardIcon::AddUser));
        m.push(ui::sep());
        m.push(ui::item("profile", &tr("Mon profil")).with_icon(StandardIcon::User));
        m.push(ui::item("about", &tr("À propos")).with_icon(StandardIcon::Info));
        m.push(ui::sep());
        m.push(ui::item("logout", &tr("Déconnexion")).with_icon(StandardIcon::SignOut).destructive());
        ui::menu(m)
    }

    /// `false` : pas une entrée du menu du compte.
    fn account_menu(self: &Rc<Self>, id: &str) -> bool {
        match id {
            "acc-add" => {
                *self.login_notice.borrow_mut() = None;
                self.goto_raw("login", Some(-1));
            }
            "profile" => self.goto("profile", None),
            "about" => self.goto("about", None),
            "logout" => self.logout(),
            k if k.starts_with("acc:") => {
                let key = &k[4..];
                let acc = self.accounts.borrow().list.iter().find(|a| a.key == key).cloned();
                if let Some(acc) = acc {
                    if self.session().map(|s| s.key == acc.key).unwrap_or(false) {
                        return true;
                    }
                    if acc.openable() {
                        crate::notify::stop();
                        self.open_account(&acc);
                    } else {
                        *self.login_notice.borrow_mut() = None;
                        crate::pages::login::choose(Some(acc));
                        self.goto_raw("login", Some(-1));
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Déconnexion : le jeton est révoqué, le compte reste dans la liste.
    pub fn logout(self: &Rc<Self>) {
        let Some(s) = self.session() else { return };
        let a = s.api.clone();
        spawn(move || a.send::<serde_json::Value, serde_json::Value>("POST", "/auth/logout", None), |_| {});
        self.forget_token(&s.key);
        crate::notify::stop();
        {
            let mut a = self.accounts.borrow_mut();
            a.active = None;
            a.save();
        }
        *self.login_notice.borrow_mut() = None;
        self.show_login();
    }

    pub fn forget_token(&self, key: &str) {
        let mut a = self.accounts.borrow_mut();
        for x in a.list.iter_mut() {
            if x.key == key {
                x.token = None;
                x.expires_at = None;
            }
        }
        a.save();
    }

    pub fn forget_account(&self, key: &str) {
        let mut a = self.accounts.borrow_mut();
        a.list.retain(|x| x.key != key);
        if a.active.as_deref() == Some(key) {
            a.active = None;
        }
        a.save();
    }

    /// Jeton refusé en cours de route.
    pub fn expire(self: &Rc<Self>) {
        if let Some(s) = self.session() {
            self.forget_token(&s.key);
            crate::pages::login::choose(self.accounts.borrow().list.iter().find(|a| a.key == s.key).cloned());
        }
        crate::notify::stop();
        *self.login_notice.borrow_mut() = Some((tr("Session terminée"), tr("Reconnecte-toi pour continuer."), Tone::Warning));
        self.show_login();
    }

    /// L'utilisateur de la session a changé (profil, mot de passe).
    pub fn set_user(&self, user: User) {
        if let Some(s) = self.session.borrow_mut().as_mut() {
            s.user = user.clone();
        }
        let key = self.session().map(|s| s.key);
        let mut a = self.accounts.borrow_mut();
        for x in a.list.iter_mut() {
            if Some(&x.key) == key.as_ref() {
                x.user = user.clone();
            }
        }
        a.save();
    }

    // ── Arbre ───────────────────────────────────────────────────────────

    pub fn reload_tree(self: &Rc<Self>) {
        if self.tree_loading.replace(true) {
            return;
        }
        let me = self.clone();
        request(
            |a| a.get::<Tree>("/hierarchy/tree", &[]),
            move |r| {
                me.tree_loading.set(false);
                match r {
                    Ok(t) => {
                        // Rien de changé depuis la dernière lecture : pas de
                        // nouveau rendu (l'essentiel des relectures).
                        if me.tree.borrow().as_deref() == Some(&t) {
                            return;
                        }
                        *me.tree.borrow_mut() = Some(Rc::new(t));
                        me.tree_changed.emit(&());
                        me.refresh_page();
                    }
                    Err(e) => {
                        if me.tree.borrow().is_none() {
                            me.error(&e);
                        }
                    }
                }
            },
        );
        // Une requête refusée (session changée) ne repasse pas par `done`.
        let me = self.clone();
        Timer::single_shot(20_000, move || me.tree_loading.set(false));
    }

    /// Change un nœud de l'arbre localement (favori, consigne) sans recharger.
    pub fn patch_node(&self, id: i64, f: impl FnOnce(&mut Node)) {
        let t = self.tree.borrow().clone();
        if let Some(t) = t {
            let mut t = (*t).clone();
            if let Some(n) = t.nodes.iter_mut().find(|n| n.id == id) {
                f(n);
            }
            *self.tree.borrow_mut() = Some(Rc::new(t));
            self.tree_changed.emit(&());
        }
    }

    pub fn toggle_favorite(self: &Rc<Self>, id: i64) {
        let Some(t) = self.tree() else { return };
        let on = !t.nodes.iter().find(|n| n.id == id).map(|n| n.favorite).unwrap_or(false);
        self.patch_node(id, |n| n.favorite = on);
        self.refresh_page();
        let me = self.clone();
        request(
            move |a| {
                let path = format!("/favorites/{id}");
                if on {
                    a.send::<serde_json::Value, serde_json::Value>("PUT", &path, None)
                } else {
                    a.delete::<serde_json::Value>(&path)
                }
            },
            move |r| {
                if let Err(e) = r {
                    me.patch_node(id, |n| n.favorite = !on);
                    me.refresh_page();
                    me.error(&e);
                } else {
                    me.toast(&if on { tr("Ajoutée aux favoris") } else { tr("Retirée des favoris") }, Tone::Neutral);
                }
            },
        );
    }

    // ── Navigation ──────────────────────────────────────────────────────

    fn goto_raw(&self, page: &str, arg: Option<i64>) {
        if std::env::var("TB_DEBUG").is_ok() { eprintln!("goto {page} {arg:?}"); }
        let prev = self.route.borrow().clone();
        if let Some(p) = &prev {
            if let Some(pg) = self.pages.borrow().get(p.page.as_str()).cloned() {
                if p.page != page {
                    pg.leave();
                }
            }
        }
        *self.route.borrow_mut() = Some(Route { page: page.to_string(), arg });
        // La page se remplit d'abord, puis elle entre : la transition de la
        // pile anime une page complète (sinon le contenu se reconstruisait
        // pendant la transition et les animations se chevauchaient).
        let pg = self.pages.borrow().get(page).cloned();
        if let Some(pg) = &pg {
            if let Some(t) = pg.title(arg) {
                self.set_page_name(&t);
            }
            pg.show(arg);
        }
        self.switching.set(true);
        self.win.set_current_page(page);
        // Chaque page affiche son grand titre ; pas d'en-tête en double.
        self.win.set_page_title("");
        self.switching.set(false);
    }

    /// Nom de la page dans la barre de titre (« Thermobox · Salle 101 »,
    /// comme le client Tauri) ; la page affiche son propre grand titre.
    pub fn set_page_name(&self, name: &str) {
        if cfg!(windows) {
            self.win.set_subtitle(&format!("· {name}"));
        } else {
            self.win.set_subtitle(name);
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.history.borrow().is_empty()
    }

    /// Ouvre une page en gardant la précédente dans l'historique (Retour).
    pub fn goto(&self, page: &str, arg: Option<i64>) {
        let cur = self.route.borrow().clone();
        if let Some(c) = cur {
            if c.page == page && c.arg == arg {
                return;
            }
            self.history.borrow_mut().push(c);
        }
        self.win.set_page_transition(StackTransition::SlideForward);
        self.goto_raw(page, arg);
        self.win.set_page_transition(StackTransition::Platform);
    }

    /// Destination de premier niveau : l'historique repart de zéro.
    pub fn goto_top(&self, page: &str) {
        self.history.borrow_mut().clear();
        self.goto_raw(page, None);
    }

    fn open_top(&self, page: &str) {
        if self.session().is_none() && page != "login" {
            return;
        }
        if self.route.borrow().as_ref().map(|r| r.page == page && r.arg.is_none()).unwrap_or(false) {
            return;
        }
        self.goto_top(page);
    }

    pub fn back(&self) {
        let prev = self.history.borrow_mut().pop();
        if let Some(p) = prev {
            self.win.set_page_transition(StackTransition::SlideBack);
            self.goto_raw(&p.page, p.arg);
            self.win.set_page_transition(StackTransition::Platform);
        }
    }

    pub fn open_room(&self, id: i64) {
        self.goto("room", Some(id));
    }

    pub fn refresh_page(&self) {
        let r = self.route.borrow().clone();
        if let Some(r) = r {
            let pg = self.pages.borrow().get(r.page.as_str()).cloned();
            if let Some(pg) = pg {
                pg.refresh();
            }
        }
    }

    pub fn current(&self) -> Option<Route> {
        self.route.borrow().clone()
    }

    // ── Clavier ─────────────────────────────────────────────────────────

    fn set_shortcuts(&self) {
        if !self.prefs.borrow().keyboard {
            self.win.set_shortcuts(Vec::new());
            return;
        }
        let list = [
            ("go-1", "Alt+1"),
            ("go-2", "Alt+2"),
            ("go-3", "Alt+3"),
            ("go-4", "Alt+4"),
            ("go-5", "Alt+5"),
            ("prefs", "Primary+,"),
            ("refresh", "Primary+R"),
            ("refresh", "F5"),
            ("search", "Primary+F"),
            ("back", "Alt+Left"),
            ("keys", "F1"),
            ("sidebar", "Primary+B"),
        ];
        let s: Vec<(String, Shortcut)> = list.iter().filter_map(|(id, k)| Shortcut::parse(k).map(|sc| (id.to_string(), sc))).collect();
        self.win.set_shortcuts(s);
    }

    pub fn shortcuts_changed(&self) {
        if self.session().is_some() {
            self.set_shortcuts();
        }
    }

    fn shortcut(self: &Rc<Self>, id: &str) {
        let Some(s) = self.session() else { return };
        let mut tops = vec!["overview", "rooms", "measurements"];
        if self.home() {
            tops = vec!["overview", "measurements", "rooms"];
        }
        if s.manager() {
            tops.push("management");
        }
        if s.admin() {
            tops.push("server");
        }
        match id {
            g if g.starts_with("go-") => {
                let i: usize = g[3..].parse().unwrap_or(1);
                if let Some(p) = tops.get(i - 1) {
                    self.goto_top(p);
                }
            }
            "prefs" => self.goto_top("preferences"),
            "refresh" => {
                self.reload_tree();
                self.refresh_page();
            }
            "back" => self.back(),
            "sidebar" => {
                let v = !self.win.is_sidebar_visible();
                self.win.set_sidebar_visible(v);
            }
            "search" => crate::pages::dashboard::focus_search(),
            "keys" => ui::shortcuts_dialog(),
            _ => {}
        }
    }

    /// Libellé « salle » au singulier/pluriel selon le style.
    pub fn rooms_word(&self, n: usize) -> String {
        if self.home() {
            format::plural(n, &tr("pièce"), &tr("pièces"))
        } else {
            format::plural(n, &tr("salle"), &tr("salles"))
        }
    }
}

pub fn tr_count(fr_one: &str, fr_many: &str, n: usize) -> String {
    if n > 1 {
        tr1(fr_many, n)
    } else {
        tr1(fr_one, n)
    }
}

/// Une demande au système (fichier, presse-papiers, notification) refusée ou
/// absente de ce système se voit, au lieu de ne rien faire.
pub trait OrToast {
    fn or_toast(self);
}

impl OrToast for nativeui::PlatformResult<()> {
    fn or_toast(self) {
        if let Err(e) = self {
            app().toast(&e.to_string(), Tone::Error);
        }
    }
}
