//! L'état de l'application : session, arbre des salles, onglets.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui::{Connection, LifecycleEvent};
use nativeui_mobile::{AdaptiveTabs, Navigator, SafeArea, ScreenInfo};

use crate::api::models::{Node, ServerInfo, Settings, TemperatureLimits, Tree, User, UserRole};
use crate::api::{self, Api, ApiError, ApiResult};
use crate::i18n::tr;
use crate::store::{self, Account, Accounts, Preferences};
pub use crate::work::spawn;
use crate::{format, theme, ui};

/// iPhone et iPad.
pub const IOS: bool = cfg!(target_os = "ios");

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

pub struct App {
    pub app: Application,
    pub win: MainWindow,
    pub info: ScreenInfo,
    pub prefs: RefCell<Preferences>,
    pub accounts: RefCell<Accounts>,
    pub servers: RefCell<store::Servers>,
    pub session: RefCell<Option<Session>>,
    pub tree: RefCell<Option<Rc<Tree>>>,
    pub tree_changed: Signal<()>,
    pub prefs_changed: Signal<()>,
    pub style: RefCell<String>,
    pub limits: RefCell<Option<TemperatureLimits>>,
    /// Message de l'écran de connexion (session terminée…).
    pub notice: RefCell<Option<String>>,
    /// Ce qui est affiché : la connexion, ou les onglets.
    host: VBoxLayout,
    tabs: RefCell<Option<AdaptiveTabs>>,
    poll: Timer,
    loading: Cell<bool>,
    /// Actions de la barre du haut, par route d'écran.
    actions: RefCell<HashMap<String, Vec<Act>>>,
    /// Écran affiché : recalculé quand l'onglet, l'écran ou ses actions changent.
    refresh: RefCell<Option<Rc<dyn Fn()>>>,
}

/// Une action de la barre du haut.
#[derive(Clone)]
pub struct Act {
    pub icon: StandardIcon,
    pub title: String,
    /// Faux : dans le menu ⋮.
    pub shown: bool,
    pub run: Rc<dyn Fn()>,
}

pub fn act(icon: StandardIcon, title: &str, run: impl Fn() + 'static) -> Act {
    Act { icon, title: title.into(), shown: true, run: Rc::new(run) }
}

/// Action rangée dans le menu ⋮.
pub fn more(icon: StandardIcon, title: &str, run: impl Fn() + 'static) -> Act {
    Act { shown: false, ..act(icon, title, run) }
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

pub fn app() -> Rc<App> {
    APP.with(|a| a.borrow().clone().expect("application non démarrée"))
}

/// Une connexion qui s'arrête avec le widget `w` (un écran fermé).
pub fn own(w: &impl Widget, c: Connection) {
    nativeui_core::Context::current().own(w.widget_id(), c);
}

/// Appel au serveur de la session ; une session expirée ramène à la connexion.
pub fn request<T: Send + 'static>(work: impl FnOnce(&Api) -> ApiResult<T> + Send + 'static, done: impl FnOnce(ApiResult<T>) + 'static) {
    let Some(s) = app().session() else { return };
    let (api, key) = (s.api, s.key);
    spawn(
        move || work(&api),
        move |r| {
            if app().session().map(|s| s.key) != Some(key) {
                return;
            }
            if matches!(&r, Err(e) if e.is(401)) {
                return app().expire();
            }
            done(r)
        },
    );
}

/// Comme [`request`] ; une erreur s'affiche.
pub fn call<T: Send + 'static>(work: impl FnOnce(&Api) -> ApiResult<T> + Send + 'static, done: impl FnOnce(T) + 'static) {
    request(work, move |r| match r {
        Ok(v) => done(v),
        Err(e) => app().error(&e),
    })
}

/// Titre d'un champ, dans les formulaires communs à l'ordinateur et au téléphone.
pub fn field_title(t: &str) -> Label {
    ui::dim(t)
}

/// Une demande au système refusée se voit.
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

impl App {
    pub fn start(application: Application, prefs: Preferences) {
        let win = MainWindow::new();
        // Sur téléphone, le titre est dans la page : une fenêtre sans titre n'a
        // pas de barre du haut.
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            win.set_window_title("ThermoBox");
        }
        // Formes, titres et barre flottante de Material 3 Expressive
        win.add_native_class("expressive");
        // iOS : contenu bord à bord sous les barres en verre
        win.add_native_class("tabs");
        win.resize(400, 820);
        let info = ScreenInfo::of(&win);
        let host = VBoxLayout::new();
        let me = Rc::new(App {
            app: application,
            info: info.clone(),
            prefs: RefCell::new(prefs),
            accounts: RefCell::new(Accounts::load()),
            servers: RefCell::new(store::read("servers.json")),
            session: RefCell::new(None),
            tree: RefCell::new(None),
            tree_changed: Signal::new(),
            prefs_changed: Signal::new(),
            style: RefCell::new("glass".into()),
            limits: RefCell::new(None),
            notice: RefCell::new(None),
            host: host.clone(),
            tabs: RefCell::new(None),
            poll: Timer::with_interval(30_000),
            loading: Cell::new(false),
            actions: RefCell::default(),
            refresh: RefCell::new(None),
            win: win.clone(),
        });
        // Un lancement précédent dans le même processus (Android) : oublié.
        APP.with(|a| *a.borrow_mut() = Some(me.clone()));
        api::tls::set_pins(&store::load_pins());
        theme::apply();
        win.set_central_widget(&if IOS { SafeArea::sides(&info, &host) } else { SafeArea::new(&info, &host) });

        // Le retour sur l'écran de connexion : les onglets ont le leur.
        win.back_requested().connect(|_| {
            let a = app();
            if a.tabs.borrow().is_none() && cfg!(target_os = "android") {
                a.app.quit();
            }
        });
        me.app.appearance_changed().connect(|_| {
            theme::apply();
            app().prefs_changed.emit(&());
        });
        // En arrière-plan : plus aucune requête. Au retour : à jour tout de suite.
        me.app.lifecycle().connect(|e| {
            let a = app();
            match e {
                LifecycleEvent::ApplicationSuspended => {
                    a.poll.stop();
                    crate::notify::stop();
                }
                LifecycleEvent::ApplicationResumed if a.session().is_some() => {
                    a.poll.start();
                    a.reload_tree();
                    crate::notify::start();
                }
                _ => {}
            }
        });
        me.poll.timeout().connect(|_| app().reload_tree());
        win.show();

        let active = {
            let a = me.accounts.borrow();
            a.active.clone().and_then(|k| a.list.iter().find(|x| x.key == k).cloned())
        };
        match active {
            Some(acc) if acc.openable() => {
                host.add_widget(&ui::loading(&tr("Connexion…")));
                me.open_account(&acc)
            }
            _ => me.show_login(),
        }
    }

    pub fn session(&self) -> Option<Session> {
        self.session.borrow().clone()
    }

    pub fn tree(&self) -> Option<Rc<Tree>> {
        self.tree.borrow().clone()
    }

    pub fn toast(&self, text: &str, tone: Tone) {
        self.win.toast(text, tone);
    }

    pub fn error(&self, e: &ApiError) {
        match e.certificate.clone() {
            Some((host, fp)) => ui::trust_dialog(&host, &fp, || {}),
            None => self.toast(&e.message, Tone::Error),
        }
    }

    pub fn save_prefs(&self) {
        self.prefs.borrow().save();
        format::set_fahrenheit(self.prefs.borrow().unit == "F");
        theme::apply();
        self.prefs_changed.emit(&());
    }

    // ── Serveurs ────────────────────────────────────────────────────────

    pub fn server_features(&self, base: &str) -> Vec<String> {
        self.servers.borrow().get(base).map(|i| i.features.clone()).unwrap_or_default()
    }

    pub fn server_label(&self, base: &str) -> String {
        let s = self.servers.borrow();
        s.get(base).and_then(|i| i.display_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| api::readable(base))
    }

    pub fn remember_server(&self, base: &str, info: ServerInfo) {
        self.servers.borrow_mut().insert(base.to_string(), info);
        store::write("servers.json", &*self.servers.borrow());
    }

    /// Les onglets ne dépendent pas des plugins ici.
    pub fn update_navigation(&self) {}

    // ── Session ─────────────────────────────────────────────────────────

    fn show(&self, w: &impl Widget) {
        if IOS && self.tabs.borrow().is_some() {
            self.win.set_navigation(Vec::new(), Vec::new());
        }
        *self.tabs.borrow_mut() = None;
        *self.refresh.borrow_mut() = None;
        self.win.set_actions(&[]);
        self.host.clear();
        w.set_vexpand(true);
        self.host.add_widget(w);
        self.win.set_back_enabled(false);
        self.win.set_page_title("");
    }

    pub fn show_login(&self) {
        self.poll.stop();
        crate::notify::stop();
        *self.session.borrow_mut() = None;
        *self.tree.borrow_mut() = None;
        self.show(&crate::login::page());
    }

    /// Ouvre un compte enregistré : son jeton est vérifié.
    pub fn open_account(self: &Rc<Self>, acc: &Account) {
        let a = Api::new(&acc.server, acc.token.as_deref());
        let (acc, me) = (acc.clone(), self.clone());
        spawn(
            move || a.get::<User>("/auth/me", &[]),
            move |r| match r {
                Ok(user) => me.begin(acc, user),
                Err(e) => {
                    if e.is(401) {
                        me.forget_token(&acc.key);
                        *me.notice.borrow_mut() = Some(tr("Session terminée"));
                    } else {
                        *me.notice.borrow_mut() = Some(e.message.clone());
                    }
                    me.show_login();
                    if e.certificate.is_some() {
                        me.error(&e);
                    }
                }
            },
        );
    }

    fn forget_token(&self, key: &str) {
        let mut a = self.accounts.borrow_mut();
        if let Some(x) = a.list.iter_mut().find(|x| x.key == key) {
            x.token = None;
        }
        a.save();
    }

    pub fn forget_account(&self, key: &str) {
        let mut a = self.accounts.borrow_mut();
        a.list.retain(|x| x.key != key);
        a.save();
    }

    fn expire(&self) {
        if let Some(s) = self.session() {
            self.forget_token(&s.key);
        }
        *self.notice.borrow_mut() = Some(tr("Session terminée"));
        self.show_login();
    }

    pub fn log_out(&self) {
        if let Some(s) = self.session() {
            self.forget_token(&s.key);
        }
        self.accounts.borrow_mut().active = None;
        self.accounts.borrow().save();
        self.show_login();
    }

    /// Connexion réussie, ou compte rouvert.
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
        *self.session.borrow_mut() = Some(Session { api: Api::new(&acc.server, acc.token.as_deref()), user: user.clone(), key: acc.key.clone() });
        *self.tree.borrow_mut() = None;
        *self.notice.borrow_mut() = None;
        if user.must_change_password == Some(true) {
            return self.show(&crate::login::new_password(true));
        }
        let (me, base) = (self.clone(), acc.server.clone());
        request(
            move |a| Ok((a.get::<Settings>("/settings", &[]), a.get::<TemperatureLimits>("/server/limits", &[]), api::server_info(&base))),
            move |r| {
                if let Ok((s, l, i)) = r {
                    if let Ok(s) = s {
                        *me.style.borrow_mut() = s.style;
                    }
                    *me.limits.borrow_mut() = l.ok();
                    if let Ok(i) = i {
                        me.remember_server(&acc.server, i);
                    }
                }
                me.enter();
            },
        );
    }

    fn enter(&self) {
        let Some(s) = self.session() else { return };
        self.actions.borrow_mut().clear();
        // Une session rouverte : les onglets d'avant s'en vont avant les nouveaux.
        let tabs = AdaptiveTabs::new(&self.info);
        let mut navs: Vec<Navigator> = Vec::new();
        let mut tab = |title: &str, icon, nav: Navigator| {
            tabs.add_navigator(title, icon, &nav);
            navs.push(nav);
        };
        tab(&tr("Aperçu"), StandardIcon::Home, crate::overview::tab());
        tab(&tr("Mesures"), StandardIcon::Chart, crate::measurements::tab());
        if s.manager() {
            tab(&tr("Gérer"), StandardIcon::Sliders, crate::manage::tab());
        }
        tab(&tr("Plus"), StandardIcon::Settings, crate::account::tab());
        self.show(&tabs);
        // Après `show`, qui retire la barre de l'écran précédent
        if tabs.use_system_bar(&self.win) {
            tabs.set_search(&tr("Rechercher une salle"), crate::glass::search);
        }
        tabs.handle_back(&self.win);
        // La barre du haut porte le titre et les actions de l'écran affiché.
        let title: Rc<dyn Fn()> = {
            let (t, navs) = (tabs.clone(), navs.clone());
            Rc::new(move || {
                let a = app();
                let Some(n) = t.current().and_then(|i| navs.get(i)) else { return };
                // iOS : le grand titre de la page suffit.
                a.win.set_page_title(if IOS { String::new() } else { n.title() }.as_str());
                let list = n.route().and_then(|r| a.actions.borrow().get(&r).cloned()).unwrap_or_default();
                let list: Vec<Action> = list
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        let v = Action::new(&format!("act{i}"), &x.title).with_icon(x.icon);
                        let v = if x.shown { v } else { v.secondary() };
                        let run = x.run.clone();
                        v.triggered().connect(move |_| run());
                        v
                    })
                    .collect();
                a.win.set_actions(&list);
            })
        };
        *self.refresh.borrow_mut() = Some(title.clone());
        title();
        let f = title.clone();
        tabs.changed().connect(move |_| f());
        for n in &navs {
            let f = title.clone();
            n.changed().connect(move |_| f());
        }
        // Aperçu sur ordinateur : --tab 2 ouvre un onglet
        if let Some(i) = std::env::args().skip_while(|a| a != "--tab").nth(1).and_then(|x| x.parse().ok()) {
            tabs.set_current(i);
        }
        *self.tabs.borrow_mut() = Some(tabs);
        self.reload_tree();
        self.poll.start();
        crate::notify::start();
        crate::guide::maybe_start();
    }

    /// Affiche un onglet.
    pub fn show_tab(&self, i: usize) {
        let t = self.tabs.borrow().clone();
        if let Some(t) = t {
            t.set_current(i);
        }
    }

    /// Actions de la barre du haut pour l'écran de route `route`.
    pub fn set_actions(&self, route: &str, list: Vec<Act>) {
        self.actions.borrow_mut().insert(route.into(), list);
        let f = self.refresh.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    /// Le compte de la session a changé (profil).
    pub fn set_user(&self, user: User) {
        if let Some(s) = self.session.borrow_mut().as_mut() {
            s.user = user.clone();
            let mut a = self.accounts.borrow_mut();
            if let Some(x) = a.list.iter_mut().find(|x| x.key == s.key) {
                x.user = user;
            }
            a.save();
        }
    }

    pub fn server_name(&self, base: &str) -> Option<String> {
        self.servers.borrow().get(base).and_then(|i| i.display_name.clone()).filter(|n| !n.is_empty())
    }

    pub fn toggle_favorite(self: &Rc<Self>, id: i64) {
        let Some(t) = self.tree() else { return };
        let on = !t.nodes.iter().find(|n| n.id == id).map(|n| n.favorite).unwrap_or(false);
        self.patch_node(id, |n| n.favorite = on);
        request(
            move |a| {
                let path = format!("/favorites/{id}");
                if on {
                    a.send::<serde_json::Value, serde_json::Value>("PUT", &path, None)
                } else {
                    a.delete::<serde_json::Value>(&path)
                }
            },
            move |r| match r {
                Ok(_) => app().toast(&if on { tr("Ajoutée aux favoris") } else { tr("Retirée des favoris") }, Tone::Neutral),
                Err(e) => {
                    app().patch_node(id, |n| n.favorite = !on);
                    app().error(&e);
                }
            },
        );
    }

    // ── L'arbre ─────────────────────────────────────────────────────────

    pub fn reload_tree(&self) {
        if self.loading.replace(true) {
            return;
        }
        let Some(s) = self.session() else {
            self.loading.set(false);
            return;
        };
        spawn(
            move || (s.api.get::<Tree>("/hierarchy/tree", &[]), s.key),
            |(r, key)| {
                let a = app();
                a.loading.set(false);
                if a.session().map(|s| s.key) != Some(key) {
                    return;
                }
                match r {
                    Ok(t) => {
                        if a.tree().as_deref() != Some(&t) {
                            *a.tree.borrow_mut() = Some(Rc::new(t));
                            a.tree_changed.emit(&());
                        }
                    }
                    Err(e) if e.is(401) => a.expire(),
                    Err(e) => {
                        if a.tree().is_none() {
                            a.error(&e);
                        }
                    }
                }
            },
        );
    }

    /// Change une salle sans attendre le serveur.
    pub fn patch_node(&self, id: i64, f: impl FnOnce(&mut Node)) {
        let Some(t) = self.tree() else { return };
        let mut t = (*t).clone();
        if let Some(n) = t.nodes.iter_mut().find(|n| n.id == id) {
            f(n);
        }
        *self.tree.borrow_mut() = Some(Rc::new(t));
        self.tree_changed.emit(&());
    }
}
