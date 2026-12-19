//! Connexion, création de compte et mot de passe provisoire —
//! `pages/auth/`. Les comptes enregistrés sur l'appareil s'ouvrent d'un
//! clic ; l'adresse du serveur tapée est vérifiée au vol (logo et nom).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{LoginResponse, PasswordPolicy, User, UserChanges};
use crate::api::{self, Api};
use crate::app::{app, request, spawn, Any, Page};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::store::Account;
use crate::ui;

thread_local! {
    static LOGIN: RefCell<Option<Rc<Login>>> = const { RefCell::new(None) };
}

/// Choisit (ou non) le compte à rouvrir sur l'écran de connexion.
pub fn choose(acc: Option<Account>) {
    LOGIN.with(|l| {
        if let Some(l) = l.borrow().as_ref() {
            *l.chosen.borrow_mut() = acc;
        }
    });
}

fn brand(v: &VBoxLayout) {
    let b = VBoxLayout::with_spacing(4);
    b.set_halign(Align::Center);
    let logo = ImageView::new();
    logo.set_minimum_size(72, 72);
    logo.set_max_width(72);
    logo.set_halign(Align::Center);
    if let Some((w, h, px)) = ui::decode(include_bytes!("../../assets/logo.png"), 144) {
        logo.set_rgba(w, h, px);
    }
    b.add_widget(&logo);
    let name = Label::styled("Thermobox", TextStyle::LargeTitle);
    name.set_halign(Align::Center);
    b.add_widget(&name);
    let tag = ui::dim(&tr("La température de chaque salle, en un coup d'œil."));
    tag.set_halign(Align::Center);
    b.add_widget(&tag);
    b.set_margins(Margins { left: 0, top: 24, right: 0, bottom: 8 });
    v.add_widget(&b);
}

/// Colonne centrée de l'écran de connexion.
fn auth_root() -> (ui::PageRoot, VBoxLayout) {
    let root = ui::page_root(-1);
    let col = VBoxLayout::with_spacing(16);
    col.set_max_width(440);
    col.set_minimum_size(400, 0);
    col.set_halign(Align::Center);
    col.set_hexpand(true);
    root.body.add_widget(&col);
    (root, col)
}

pub struct Login {
    root: ui::PageRoot,
    col: VBoxLayout,
    notice: InfoBar,
    accounts_box: VBoxLayout,
    accounts_card: Any,
    form_title: Label,
    chosen_box: HBoxLayout,
    chosen_name: Label,
    chosen_server: Label,
    server_field: VBoxLayout,
    server: LineEdit,
    typed: HBoxLayout,
    typed_logo: ImageView,
    typed_name: Label,
    user_field: VBoxLayout,
    username: LineEdit,
    password: LineEdit,
    error: InfoBar,
    submit: PushButton,
    back_to: PushButton,
    register: PushButton,
    pub chosen: RefCell<Option<Account>>,
    adding: Cell<bool>,
    busy: Cell<bool>,
    lookup: Cell<u32>,
}

impl Login {
    pub fn new() -> Rc<Self> {
        let (root, col) = auth_root();
        brand(&col);

        let notice = ui::message("", "", Tone::Neutral);
        notice.set_visible(false);
        col.add_widget(&notice);

        // Comptes enregistrés
        let (accounts_card, av) = ui::panel(&tr("Comptes enregistrés"));
        let accounts_box = VBoxLayout::with_spacing(4);
        av.add_widget(&accounts_box);
        col.add_widget(&accounts_card);

        // Formulaire
        let (form_card, fv) = ui::panel(&tr("Connexion"));
        let form_title = Label::styled(&tr("Connexion"), TextStyle::Heading);
        // ui::panel a déjà son titre : on le remplace par un titre modifiable.
        fv.clear();
        fv.add_widget(&form_title);

        let chosen_box = HBoxLayout::with_spacing(10);
        let chosen_text = VBoxLayout::with_spacing(0);
        let chosen_name = Label::styled("", TextStyle::Strong);
        let chosen_server = ui::dim("");
        chosen_text.add_widget(&chosen_name);
        chosen_text.add_widget(&chosen_server);
        chosen_text.set_hexpand(true);
        chosen_box.add_widget(&chosen_text);
        let other = PushButton::new(&tr("Autre compte"));
        other.set_style(ButtonStyle::Link);
        chosen_box.add_widget(&other);
        fv.add_widget(&chosen_box);

        let server = LineEdit::new();
        server.set_placeholder_text(&tr("thermobox.mon-organisation.fr"));
        let server_field = ui::field(&tr("Serveur ThermoBox"), &server, &tr("L'adresse donnée par ton administrateur, avec le port s'il y en a un."));
        let typed = HBoxLayout::with_spacing(8);
        let typed_logo = ImageView::new();
        typed_logo.set_minimum_size(20, 20);
        typed_logo.set_max_width(20);
        let typed_name = Label::styled("", TextStyle::Strong);
        typed.add_widget(&typed_logo);
        typed.add_widget(&typed_name);
        typed.set_visible(false);
        server_field.add_widget(&typed);
        fv.add_widget(&server_field);

        let username = LineEdit::new();
        let user_field = ui::field(&tr("Nom d'utilisateur"), &username, "");
        fv.add_widget(&user_field);
        let password = LineEdit::password();
        fv.add_widget(&ui::field(&tr("Mot de passe"), &password, ""));

        let error = ui::message("", "", Tone::Error);
        error.set_visible(false);
        fv.add_widget(&error);

        let submit = ui::button(StandardIcon::SignOut, &tr("Se connecter"), ButtonStyle::Accent);
        submit.set_hexpand(true);
        fv.add_widget(&submit);

        let foot = HBoxLayout::with_spacing(8);
        let register = PushButton::new(&tr("Créer un compte"));
        register.set_style(ButtonStyle::Link);
        let back_to = PushButton::with_icon(StandardIcon::Back, "");
        back_to.set_style(ButtonStyle::Link);
        foot.add_widget(&register);
        foot.add_widget(&back_to);
        foot.add_stretch();
        fv.add_widget(&foot);
        col.add_widget(&form_card);

        // Coin : réglages de l'appareil, À propos, version
        let corner = HBoxLayout::with_spacing(8);
        corner.set_halign(Align::Center);
        let settings = ui::button(StandardIcon::Settings, &tr("Paramètres"), ButtonStyle::Flat);
        settings.set_tool_tip(&tr("Paramètres de cet appareil : thème, couleurs, unité"));
        let about = ui::button(StandardIcon::Info, &tr("À propos"), ButtonStyle::Flat);
        corner.add_widget(&settings);
        corner.add_widget(&about);
        col.add_widget(&corner);
        let version = ui::dim(&format!("Thermobox {} {}", crate::platform_name(), env!("CARGO_PKG_VERSION")));
        version.set_halign(Align::Center);
        col.add_widget(&version);

        let me = Rc::new(Self {
            root,
            col,
            notice,
            accounts_box,
            accounts_card,
            form_title,
            chosen_box,
            chosen_name,
            chosen_server,
            server_field,
            server,
            typed,
            typed_logo,
            typed_name,
            user_field,
            username,
            password,
            error,
            submit,
            back_to,
            register,
            chosen: RefCell::new(None),
            adding: Cell::new(false),
            busy: Cell::new(false),
            lookup: Cell::new(0),
        });
        let m = me.clone();
        me.submit.clicked().connect(move |_| m.log_in());
        let m = me.clone();
        me.password.return_pressed().connect(move |_| m.log_in());
        let m = me.clone();
        me.username.return_pressed().connect(move |_| m.password.grab_focus());
        let m = me.clone();
        other.clicked().connect(move |_| {
            *m.chosen.borrow_mut() = None;
            m.render();
        });
        let m = me.clone();
        me.server.text_changed().connect(move |t| m.look_up(t));
        me.register.clicked().connect(|_| app().goto("register", None));
        me.back_to.clicked().connect(|_| {
            let a = app();
            let acc = a.accounts.borrow().active.clone().and_then(|k| a.accounts.borrow().list.iter().find(|x| x.key == k).cloned());
            if let Some(acc) = acc {
                a.open_account(&acc);
            }
        });
        settings.clicked().connect(|_| app().goto("preferences", None));
        about.clicked().connect(|_| app().goto("about", None));
        LOGIN.with(|l| *l.borrow_mut() = Some(me.clone()));
        me
    }

    pub fn register(me: &Rc<Self>) {
        app().register("login", &tr("Connexion"), &me.root.scroll, me.clone());
    }

    fn render(&self) {
        let a = app();
        // Message (session terminée, compte créé…)
        match a.login_notice.borrow().clone() {
            Some((t, x, tone)) => {
                self.notice.set_title(&t);
                self.notice.set_text(&x);
                self.notice.set_tone(tone);
                self.notice.set_visible(true);
            }
            None => self.notice.set_visible(false),
        }
        // Comptes
        let list = a.accounts.borrow().sorted();
        let active = a.accounts.borrow().active.clone();
        self.accounts_box.clear();
        self.accounts_card.set_visible(!list.is_empty());
        let mut servers: Vec<String> = Vec::new();
        for acc in &list {
            if !servers.contains(&acc.server) {
                servers.push(acc.server.clone());
            }
        }
        for base in servers {
            let head = HBoxLayout::with_spacing(8);
            let logo = ImageView::new();
            logo.set_minimum_size(18, 18);
            logo.set_max_width(18);
            head.add_widget(&logo);
            let lv = logo.clone();
            ui::server_logo(&base, 18, move |img| lv.set_rgba(img.0, img.1, img.2.clone()));
            let label = Label::styled(&a.server_label(&base), TextStyle::Strong);
            head.add_widget(&label);
            if a.server_name(&base).is_some() {
                head.add_widget(&ui::dim(&api::readable(&base)));
            }
            head.set_tool_tip(&api::readable(&base));
            head.set_margins(Margins { left: 0, top: 6, right: 0, bottom: 2 });
            self.accounts_box.add_widget(&head);
            for acc in list.iter().filter(|x| x.server == base) {
                let row = HBoxLayout::with_spacing(10);
                row.add_widget(&ui::avatar(&format::initial(&acc.user.username), 32, crate::theme::accent_shown()));
                let name = Label::styled(&acc.user.username, TextStyle::Strong);
                name.set_hexpand(true);
                name.set_valign(Align::Center);
                row.add_widget(&name);
                let current = a.session().map(|s| s.key == acc.key).unwrap_or(false) || (Some(&acc.key) == active.as_ref() && acc.openable() && self.adding.get());
                if current {
                    row.add_widget(&Badge::new(&tr("Ouvert"), Tone::Accent));
                } else if !acc.openable() {
                    row.add_widget(&Badge::new(&tr("Mot de passe"), Tone::Neutral));
                } else {
                    let i = Icon::new(StandardIcon::ChevronRight);
                    i.set_tone(Tone::Dim);
                    row.add_widget(&i);
                }
                row.set_padding_all(6);
                row.set_corner_radius(8);
                let accc = acc.clone();
                row.on_click(move || open_saved(&accc));
                let key = acc.key.clone();
                row.set_context_menu(Some(ui::menu(vec![
                    ui::item("open", &tr("Ouvrir")),
                    ui::sep(),
                    ui::item("forget", &tr("Oublier ce compte")).with_icon(StandardIcon::Delete).destructive(),
                ])));
                let accc = acc.clone();
                row.on_menu(move |m| match m {
                    "open" => open_saved(&accc),
                    "forget" => {
                        let k = key.clone();
                        ui::confirm(
                            &tr("Oublier ce compte ?"),
                            &tr("Il disparaît de cet appareil. Le compte lui-même reste sur le serveur."),
                            &tr("Oublier"),
                            true,
                            move || {
                                app().forget_account(&k);
                                with_login(|l| l.render());
                            },
                        );
                    }
                    _ => {}
                });
                self.accounts_box.add_widget(&row);
            }
        }

        // Formulaire
        let chosen = self.chosen.borrow().clone();
        let adding = self.adding.get();
        self.form_title.set_text(if chosen.is_some() {
            tr("Se reconnecter")
        } else if adding || !list.is_empty() {
            tr("Autre compte")
        } else {
            tr("Connexion")
        });
        self.chosen_box.set_visible(chosen.is_some());
        self.server_field.set_visible(chosen.is_none());
        self.user_field.set_visible(chosen.is_none());
        if let Some(c) = &chosen {
            self.chosen_name.set_text(c.user.username.clone());
            self.chosen_server.set_text(a.server_label(&c.server));
        } else if self.server.text().is_empty() {
            // Le dernier serveur utilisé
            if let Some(last) = list.first() {
                self.server.set_text(api::readable(&last.server));
            }
        }
        let has_session = a.session().is_some();
        self.back_to.set_visible(adding && has_session);
        if let Some(s) = a.session() {
            self.back_to.set_text(tr1("Revenir à {0}", &s.user.username));
        }
        self.register.set_visible(!adding);
        self.error.set_visible(false);
        self.password.set_text("");
    }

    /// Le serveur tapé répond-il ? Son logo et son nom.
    fn look_up(&self, text: &str) {
        let n = self.lookup.get() + 1;
        self.lookup.set(n);
        self.typed.set_visible(false);
        let Some(base) = api::to_base(text) else { return };
        Timer::single_shot(500, move || {
            with_login(|l| {
                if l.lookup.get() != n {
                    return;
                }
                let b = base.clone();
                spawn(
                    move || api::server_info(&b).map(|i| (b, i)),
                    move |r| {
                        with_login(|l| {
                            if l.lookup.get() != n {
                                return;
                            }
                            if let Ok((b, info)) = r {
                                let name = info.display_name.clone().unwrap_or_else(|| info.name.clone());
                                app().remember_server(&b, info);
                                l.typed_name.set_text(name);
                                l.typed.set_visible(true);
                                let lv = l.typed_logo.clone();
                                ui::server_logo(&b, 20, move |img| lv.set_rgba(img.0, img.1, img.2.clone()));
                                Animation::new(&l.typed).duration(durations::FAST).opacity(0.0, 1.0).translate((0.0, -4.0), (0.0, 0.0)).start();
                            }
                        })
                    },
                );
            })
        });
    }

    fn fail(&self, text: &str) {
        self.error.set_title("");
        self.error.set_text(text);
        self.error.set_visible(true);
        // Le formulaire « refuse » d'un petit mouvement latéral.
        Animation::value(0.0, 1.0, {
            let e = Any(self.error.widget_id());
            move |t| {
                let x = (t * std::f64::consts::PI * 6.0).sin() * 6.0 * (1.0 - t);
                e.set_translation(x, 0.0);
            }
        })
        .duration(durations::NORMAL)
        .start();
    }

    fn set_busy(&self, b: bool) {
        self.busy.set(b);
        self.submit.set_enabled(!b);
        self.submit.set_text(if b { tr("Connexion…") } else { tr("Se connecter") });
    }

    fn log_in(&self) {
        if self.busy.get() {
            return;
        }
        let chosen = self.chosen.borrow().clone();
        let (base, username) = match &chosen {
            Some(c) => (c.server.clone(), c.user.username.clone()),
            None => {
                let Some(b) = api::to_base(&self.server.text()) else {
                    self.fail(&tr("Adresse du serveur obligatoire"));
                    return;
                };
                (b, self.username.text().trim().to_string())
            }
        };
        let password = self.password.text();
        if username.is_empty() {
            self.fail(&tr("Nom d'utilisateur obligatoire"));
            return;
        }
        if password.is_empty() {
            self.fail(&tr("Mot de passe obligatoire"));
            return;
        }
        self.error.set_visible(false);
        self.set_busy(true);
        let b = base.clone();
        spawn(
            move || {
                let info = api::server_info(&b);
                let r = Api::new(&b, None).post::<_, LoginResponse>(
                    "/auth/login",
                    &serde_json::json!({ "username": username, "password": password }),
                );
                (info, r)
            },
            move |(info, r)| {
                with_login(|l| {
                    l.set_busy(false);
                    if let Ok(i) = info {
                        app().remember_server(&base, i);
                    }
                    match r {
                        Ok(resp) => {
                            *app().login_notice.borrow_mut() = None;
                            *l.chosen.borrow_mut() = None;
                            l.adding.set(false);
                            l.password.set_text("");
                            let acc = Account {
                                key: Account::key_of(&base, &resp.user.username),
                                server: base.clone(),
                                user: resp.user.clone(),
                                token: Some(resp.token.clone()),
                                expires_at: resp.expires_at.clone(),
                                seen: 0,
                            };
                            crate::notify::stop();
                            app().begin(acc, resp.user);
                        }
                        Err(e) if e.certificate.is_some() => {
                            let (host, fp) = e.certificate.clone().unwrap();
                            l.fail(&e.message);
                            ui::trust_dialog(&host, &fp, || with_login(|l| l.log_in()));
                        }
                        Err(e) if e.is(401) => l.fail(&tr("Nom d'utilisateur ou mot de passe incorrect")),
                        Err(e) if e.is(429) => l.fail(&tr("Trop de tentatives : réessaie dans quelques minutes")),
                        Err(e) => l.fail(&e.message),
                    }
                })
            },
        );
    }
}

fn with_login(f: impl FnOnce(&Rc<Login>)) {
    LOGIN.with(|l| {
        if let Some(l) = l.borrow().as_ref() {
            f(l)
        }
    });
}

fn open_saved(acc: &Account) {
    let a = app();
    if a.session().map(|s| s.key == acc.key).unwrap_or(false) {
        a.goto_top("overview");
        return;
    }
    if acc.openable() {
        crate::notify::stop();
        a.open_account(acc);
    } else {
        with_login(|l| {
            *l.chosen.borrow_mut() = Some(acc.clone());
            l.render();
            l.password.grab_focus();
        });
    }
}

impl Page for Login {
    fn show(&self, arg: Option<i64>) {
        // arg = -1 : « Ajouter un compte » depuis une session ouverte.
        self.adding.set(arg == Some(-1) && app().session().is_some());
        self.render();
        Animation::new(&Any(self.col.widget_id()))
            .duration(durations::SLOW)
            .easing(Easing::Decelerate)
            .opacity(0.0, 1.0)
            .translate((0.0, 24.0), (0.0, 0.0))
            .start();
        if self.chosen.borrow().is_some() {
            self.password.grab_focus();
        } else if self.username.text().is_empty() {
            self.username.grab_focus();
        }
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Connexion"))
    }
}

// ── Création de compte ──────────────────────────────────────────────────

pub struct Register {
    root: ui::PageRoot,
    server: LineEdit,
    username: LineEdit,
    password: LineEdit,
    confirm: LineEdit,
    error: InfoBar,
    submit: PushButton,
}

impl Register {
    pub fn new() -> Rc<Self> {
        let (root, col) = auth_root();
        brand(&col);
        let (card, v) = ui::panel(&tr("Créer un compte"));
        let server = LineEdit::new();
        server.set_placeholder_text(&tr("thermobox.mon-organisation.fr"));
        v.add_widget(&ui::field(&tr("Serveur ThermoBox"), &server, ""));
        let username = LineEdit::new();
        v.add_widget(&ui::field(&tr("Nom d'utilisateur"), &username, ""));
        let password = LineEdit::password();
        v.add_widget(&ui::field(&tr("Mot de passe"), &password, &tr("Choisis un mot de passe (8 caractères au moins)")));
        let confirm = LineEdit::password();
        v.add_widget(&ui::field(&tr("Confirmation"), &confirm, ""));
        let error = ui::message("", "", Tone::Error);
        error.set_visible(false);
        v.add_widget(&error);
        let submit = ui::button(StandardIcon::AddUser, &tr("Créer le compte"), ButtonStyle::Accent);
        v.add_widget(&submit);
        let login = PushButton::new(&tr("Déjà inscrit ? Se connecter"));
        login.set_style(ButtonStyle::Link);
        v.add_widget(&login);
        col.add_widget(&card);
        let me = Rc::new(Self { root, server, username, password, confirm, error, submit });
        let m = me.clone();
        me.submit.clicked().connect(move |_| m.create());
        let m = me.clone();
        me.confirm.return_pressed().connect(move |_| m.create());
        login.clicked().connect(|_| app().back());
        me
    }

    pub fn register(me: &Rc<Self>) {
        app().register("register", &tr("Créer un compte"), &me.root.scroll, me.clone());
    }

    fn fail(&self, t: &str) {
        self.error.set_text(t);
        self.error.set_visible(true);
    }

    fn create(self: &Rc<Self>) {
        let Some(base) = api::to_base(&self.server.text()) else {
            self.fail(&tr("Adresse du serveur obligatoire"));
            return;
        };
        let username = self.username.text().trim().to_string();
        let password = self.password.text();
        if username.is_empty() {
            self.fail(&tr("Nom d'utilisateur obligatoire"));
            return;
        }
        if password.chars().count() < 8 {
            self.fail(&tr("Le mot de passe doit faire 8 caractères au moins"));
            return;
        }
        if password != self.confirm.text() {
            self.fail(&tr("Les deux mots de passe sont différents"));
            return;
        }
        self.error.set_visible(false);
        self.submit.set_enabled(false);
        let me = self.clone();
        let (b, u) = (base.clone(), username.clone());
        spawn(
            move || {
                Api::new(&b, None).post::<_, serde_json::Value>(
                    "/users",
                    &UserChanges { username: Some(u), password: Some(password), ..Default::default() },
                )
            },
            move |r| {
                me.submit.set_enabled(true);
                match r {
                    Ok(_) => {
                        *app().login_notice.borrow_mut() = Some((tr("Compte créé"), tr("Tu peux maintenant te connecter."), Tone::Success));
                        with_login(|l| {
                            l.server.set_text(api::readable(&base));
                            l.username.set_text(username.clone());
                        });
                        me.password.set_text("");
                        me.confirm.set_text("");
                        app().back();
                    }
                    Err(e) if e.is(409) => me.fail(&tr("Ce nom d'utilisateur est déjà pris")),
                    Err(e) => me.fail(&e.message),
                }
            },
        );
    }
}

impl Page for Register {
    fn show(&self, _arg: Option<i64>) {
        with_login(|l| self.server.set_text(l.server.text()));
        self.error.set_visible(false);
        self.username.grab_focus();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Créer un compte"))
    }
}

// ── Mot de passe provisoire ─────────────────────────────────────────────

pub struct Password {
    root: ui::PageRoot,
    intro: Label,
    expiry: Label,
    current: LineEdit,
    password: LineEdit,
    confirm: LineEdit,
    rules: VBoxLayout,
    error: InfoBar,
    submit: PushButton,
    policy: RefCell<PasswordPolicy>,
}

impl Password {
    pub fn new() -> Rc<Self> {
        let (root, col) = auth_root();
        brand(&col);
        let (card, v) = ui::panel(&tr("Choisis ton mot de passe"));
        let intro = ui::wrap(&tr("Ton compte a un mot de passe provisoire : choisis-en un pour continuer."));
        v.add_widget(&intro);
        let expiry = ui::dim("");
        v.add_widget(&expiry);
        let current = LineEdit::password();
        v.add_widget(&ui::field(&tr("Mot de passe provisoire"), &current, ""));
        let password = LineEdit::password();
        v.add_widget(&ui::field(&tr("Nouveau mot de passe"), &password, ""));
        let rules = VBoxLayout::with_spacing(2);
        v.add_widget(&rules);
        let confirm = LineEdit::password();
        v.add_widget(&ui::field(&tr("Confirmer le mot de passe"), &confirm, ""));
        let error = ui::message("", "", Tone::Error);
        error.set_visible(false);
        v.add_widget(&error);
        let submit = ui::button(StandardIcon::Check, &tr("Enregistrer"), ButtonStyle::Accent);
        v.add_widget(&submit);
        let out = ui::button(StandardIcon::SignOut, &tr("Se déconnecter"), ButtonStyle::Link);
        v.add_widget(&out);
        col.add_widget(&card);
        let me = Rc::new(Self {
            root,
            intro,
            expiry,
            current,
            password,
            confirm,
            rules,
            error,
            submit,
            policy: RefCell::new(PasswordPolicy { min_length: 10, max_bytes: 72, letter: true, digit: true, not_username: true }),
        });
        let m = me.clone();
        me.password.text_changed().connect(move |_| m.render_rules());
        let m = me.clone();
        me.current.text_changed().connect(move |_| m.render_rules());
        let m = me.clone();
        me.submit.clicked().connect(move |_| m.save());
        out.clicked().connect(|_| app().logout());
        me
    }

    pub fn register(me: &Rc<Self>) {
        app().register("password", &tr("Mot de passe"), &me.root.scroll, me.clone());
    }

    fn rules_of(&self) -> Vec<(bool, String)> {
        let p = self.password.text();
        let policy = self.policy.borrow().clone();
        let name = app().session().map(|s| s.user.username.to_lowercase()).unwrap_or_default();
        vec![
            (p.chars().count() >= policy.min_length, tr1("Au moins {0} caractères", policy.min_length)),
            (p.chars().any(char::is_alphabetic) && p.chars().any(|c| c.is_ascii_digit()), tr("Des lettres et des chiffres")),
            (!p.is_empty() && (name.chars().count() < 3 || !p.to_lowercase().contains(&name)), tr("Pas ton nom d'utilisateur")),
            (!p.is_empty() && p != self.current.text(), tr("Pas le mot de passe provisoire")),
            (p.len() <= policy.max_bytes, tr1("{0} octets au plus", policy.max_bytes)),
        ]
    }

    fn render_rules(&self) {
        self.rules.clear();
        for (ok, text) in self.rules_of() {
            let h = HBoxLayout::with_spacing(6);
            let i = Icon::sized(if ok { StandardIcon::Success } else { StandardIcon::Close }, 14);
            i.set_tone(if ok { Tone::Success } else { Tone::Dim });
            h.add_widget(&i);
            let l = Label::styled(&text, TextStyle::Caption);
            l.set_tone(if ok { Tone::Success } else { Tone::Dim });
            h.add_widget(&l);
            self.rules.add_widget(&h);
        }
    }

    fn save(self: &Rc<Self>) {
        let current = self.current.text();
        let next = self.password.text();
        if current.is_empty() {
            self.error.set_text(&tr("Mot de passe provisoire obligatoire"));
            self.error.set_visible(true);
            return;
        }
        if !self.rules_of().iter().all(|r| r.0) {
            self.error.set_text(&tr("Le mot de passe ne respecte pas les règles"));
            self.error.set_visible(true);
            return;
        }
        if next != self.confirm.text() {
            self.error.set_text(&tr("Les deux mots de passe sont différents"));
            self.error.set_visible(true);
            return;
        }
        self.error.set_visible(false);
        self.submit.set_enabled(false);
        let me = self.clone();
        request(
            move |a| {
                a.post::<_, serde_json::Value>("/auth/password", &serde_json::json!({ "currentPassword": current, "newPassword": next }))?;
                a.get::<User>("/auth/me", &[])
            },
            move |r| {
                me.submit.set_enabled(true);
                match r {
                    Ok(user) => {
                        let a = app();
                        a.set_user(user.clone());
                        let acc = a.accounts.borrow().list.iter().find(|x| Some(&x.key) == a.session().map(|s| s.key).as_ref()).cloned();
                        if let Some(acc) = acc {
                            a.begin(acc, user);
                        }
                    }
                    Err(e) => {
                        let text = match e.code.as_deref() {
                            Some("wrong_password") => tr("Le mot de passe provisoire est incorrect"),
                            Some("password_refused") => tr2("{0} : {1}", tr("Le serveur refuse ce mot de passe"), &e.message),
                            _ => e.message.clone(),
                        };
                        me.error.set_text(&text);
                        me.error.set_visible(true);
                    }
                }
            },
        );
    }
}

impl Page for Password {
    fn show(&self, _arg: Option<i64>) {
        let a = app();
        let at = a.session().and_then(|s| s.user.provisional_expires_at.clone()).and_then(|d| format::parse_str(&d));
        self.expiry.set_visible(at.is_some());
        if let Some(at) = at {
            self.expiry.set_text(tr1("Le mot de passe provisoire expire le {0}.", format::long(Some(at))));
        }
        self.current.set_text("");
        self.password.set_text("");
        self.confirm.set_text("");
        self.render_rules();
        request(
            |a| a.get::<PasswordPolicy>("/auth/password-policy", &[]),
            |r| {
                if let Ok(p) = r {
                    with_password(|pw| {
                        *pw.policy.borrow_mut() = p;
                        pw.render_rules();
                    });
                }
            },
        );
        let _ = &self.intro;
        self.current.grab_focus();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Mot de passe"))
    }
}

thread_local! {
    static PASSWORD: RefCell<Option<Rc<Password>>> = const { RefCell::new(None) };
}

pub fn set_password_page(p: Rc<Password>) {
    PASSWORD.with(|x| *x.borrow_mut() = Some(p));
}

fn with_password(f: impl FnOnce(&Rc<Password>)) {
    PASSWORD.with(|x| {
        if let Some(p) = x.borrow().as_ref() {
            f(p)
        }
    });
}
