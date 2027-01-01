//! Plus : le compte, le serveur pour les administrateurs, les préférences de
//! l'appareil, à propos.

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, Navigator, ReturnKey, Screen};
use serde_json::Value;

use crate::api::models::{UpdatesState, User, UserChanges};
use crate::app::{act, app, call, own, request, OrToast};
use crate::colors::{palette_color, DEFAULT_ACCENT, PALETTES};
use crate::i18n::{tr, tr1};
use crate::kit::{self, field, page, Group};
use crate::store::Preferences;
use crate::{theme, ui};

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("account", move |_| Screen::new(tr("Plus"), &home(&n)));
    nav.register("accounts", |_| Screen::new(tr("Comptes"), &accounts()));
    let n = nav.clone();
    nav.register("profile", move |_| Screen::new(tr("Mon profil"), &profile(&n)));
    nav.register("password", |_| Screen::new(tr("Nouveau mot de passe"), &crate::login::new_password(false)));
    nav.register("preferences", |_| Screen::new(tr("Préférences"), &preferences()));
    nav.register("about", |_| Screen::new(tr("À propos"), &about()));
    crate::room::register(&nav);
    crate::server::register(&nav);
    let _ = nav.push("account");
    if let Some(r) = std::env::args().skip_while(|a| a != "--page").nth(1) {
        let _ = nav.push(&r);
    }
    nav
}

fn change(f: impl FnOnce(&mut Preferences)) {
    let a = app();
    f(&mut a.prefs.borrow_mut());
    a.save_prefs();
}

fn open(nav: &Navigator, route: &'static str) -> impl Fn() + 'static {
    let nav = nav.clone();
    move || {
        let _ = nav.push(route);
    }
}

fn home(nav: &Navigator) -> ScrollArea {
    let a = app();
    let Some(s) = a.session() else { return page("", "").0 };
    let name = |u: &User| u.first_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| u.username.clone());
    let (root, body, head) = kit::titled(&name(&s.user), &format!("{}, {}", s.role().label(), a.server_label(&s.api.base)));
    own(&root, a.prefs_changed.connect(move |_| {
        if let Some(s) = app().session() {
            head.set(&name(&s.user), &format!("{}, {}", s.role().label(), app().server_label(&s.api.base)));
        }
    }));
    a.set_actions(
        "account",
        vec![act(StandardIcon::SignOut, &tr("Se déconnecter"), || {
            ui::confirm(&tr("Se déconnecter ?"), &tr("Ton mot de passe sera demandé à la prochaine connexion."), &tr("Se déconnecter"), false, || app().log_out());
        })],
    );

    if s.admin() {
        let mut g = Group::new();
        g.go(StandardIcon::Server, &tr("Serveur"), &tr("Ressources, mises à jour, journal, réglages"), open(nav, "server"));
        g.go(StandardIcon::Bell, &tr("Alertes"), &tr("Règles et canaux"), open(nav, "alerts"));
        body.add_widget(&g.build());
    }

    body.add_widget(&kit::section(&tr("Apparence")));
    let p = a.prefs.borrow().clone();
    let themes: Vec<(String, String)> = [("auto", tr("Système")), ("light", tr("Clair")), ("dark", tr("Sombre"))].map(|(k, l)| (k.to_string(), l)).to_vec();
    body.add_widget(&kit::choice(&themes, &p.theme, |t| change(|p| p.theme = t)));
    let mut g = Group::new();
    g.go(StandardIcon::Palette, &tr("Préférences"), &tr("Couleurs, unité, langue, notifications"), open(nav, "preferences"));
    body.add_widget(&g.build());

    body.add_widget(&kit::section(&tr("Compte")));
    let mut g = Group::new();
    g.go(StandardIcon::User, &tr("Mon profil"), &tr("Nom, adresse e-mail"), open(nav, "profile"));
    g.go(StandardIcon::Lock, &tr("Changer le mot de passe"), "", open(nav, "password"));
    g.go(StandardIcon::Users, &tr("Changer de compte"), &tr1("{0} sur cet appareil", a.accounts.borrow().list.len()), open(nav, "accounts"));
    body.add_widget(&g.build());

    let mut g = Group::new();
    g.go(StandardIcon::Help, &tr("Revoir le guide de démarrage"), "", crate::guide::start);
    g.go(StandardIcon::Info, &tr("À propos"), &tr("Versions, code source, crédits"), open(nav, "about"));
    body.add_widget(&g.build());
    root
}

fn accounts() -> ScrollArea {
    let (root, body) = page(&tr("Comptes"), &tr("Enregistrés sur cet appareil"));
    let list = VBoxLayout::new();
    body.add_widget(&list);
    fn fill(list: &VBoxLayout) {
        let a = app();
        list.clear();
        let now = a.session().map(|s| s.key);
        let mut g = Group::new();
        for acc in a.accounts.borrow().sorted() {
            let on = Some(&acc.key) == now.as_ref();
            let detail = a.server_label(&acc.server);
            if on {
                g.info(StandardIcon::Success, &acc.user.username, &format!("{detail}, {}", tr("ouvert")));
                continue;
            }
            let forget = ui::icon_button(StandardIcon::Delete, &tr("Oublier ce compte"));
            let (key, name, l) = (acc.key.clone(), acc.user.username.clone(), list.clone());
            forget.clicked().connect(move |_| {
                let (key, l) = (key.clone(), l.clone());
                ui::confirm(&tr1("Oublier {0} ?", &name), &tr("Il ne sera plus proposé sur cet appareil."), &tr("Oublier"), true, move || {
                    app().forget_account(&key);
                    fill(&l);
                });
            });
            g.with(Some(StandardIcon::User), &acc.user.username.clone(), &detail, &forget).on_click(move || {
                let acc = acc.clone();
                Timer::single_shot(0, move || if acc.openable() { app().open_account(&acc) } else { app().show_login() });
            });
        }
        g.go(StandardIcon::Add, &tr("Ajouter un compte"), "", || Timer::single_shot(0, || app().show_login()));
        list.add_widget(&g.build());
    }
    fill(&list);
    root
}

// ── Profil ──────────────────────────────────────────────────────────────

fn profile(nav: &Navigator) -> ScrollArea {
    let Some(s) = app().session() else { return page("", "").0 };
    let u = s.user.clone();
    let (root, body) = page(&tr("Mon profil"), &tr1("Rôle : {0}", s.role().label()));
    let fields = [LineEdit::new(), LineEdit::new(), LineEdit::new(), LineEdit::new()];
    let values = [Some(u.username.clone()), u.first_name.clone(), u.last_name.clone(), u.email.clone()];
    let v = VBoxLayout::with_spacing(12);
    for ((f, l), x) in fields.iter().zip([tr("Nom d'utilisateur"), tr("Prénom"), tr("Nom"), tr("Adresse e-mail")]).zip(values) {
        f.set_text(x.unwrap_or_default());
        f.set_keyboard(KeyboardInput::Text, ReturnKey::Next);
        field(&v, &l, f);
    }
    fields[3].set_keyboard(KeyboardInput::Email, ReturnKey::Done);
    body.add_widget(&v);
    let save = kit::main_button(&tr("Enregistrer"));
    body.add_widget(&save);
    let (n, id) = (nav.clone(), u.id.unwrap_or(0));
    save.clicked().connect(move |_| {
        let text = |i: usize| fields[i].text().trim().to_string();
        if !(3..=50).contains(&text(0).chars().count()) {
            return app().toast(&tr("Nom d'utilisateur : entre 3 et 50 caractères"), Tone::Warning);
        }
        let mail = text(3);
        if !mail.is_empty() && !mail.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) {
            return app().toast(&tr("Adresse e-mail invalide"), Tone::Warning);
        }
        let ch = UserChanges { username: Some(text(0)), first_name: Some(text(1)), last_name: Some(text(2)), email: Some(mail), ..Default::default() };
        let n = n.clone();
        request(
            move |a| a.put::<_, User>(&format!("/users/{id}"), &ch),
            move |r| match r {
                Ok(u) => {
                    let a = app();
                    a.set_user(u);
                    a.prefs_changed.emit(&());
                    a.toast(&tr("Profil mis à jour"), Tone::Success);
                    n.back();
                }
                Err(e) => app().toast(
                    &match e.message.as_str() {
                        "Username already taken" => tr("Ce nom d'utilisateur est déjà pris"),
                        "Email address already used" => tr("Cette adresse est déjà utilisée par un autre compte"),
                        _ => e.message.clone(),
                    },
                    Tone::Error,
                ),
            },
        );
    });
    body.add_widget(&kit::section(&tr("Zone de danger")));
    let mut g = Group::new();
    g.go(StandardIcon::Delete, &tr("Supprimer mon compte"), &tr("La suppression de ton compte est définitive."), move || {
        ui::confirm(&tr("Supprimer mon compte ?"), &tr("Es-tu sûr ? Cette action est irréversible."), &tr("Supprimer"), true, move || {
            call(move |a| a.delete::<Value>(&format!("/users/{id}")), |_| {
                let a = app();
                if let Some(s) = a.session() {
                    a.forget_account(&s.key);
                }
                a.log_out();
            });
        });
    });
    body.add_widget(&g.build());
    root
}

// ── Préférences ─────────────────────────────────────────────────────────

fn keyed(l: &[(&str, String)]) -> Vec<(String, String)> {
    l.iter().map(|(k, l)| (k.to_string(), l.clone())).collect()
}

fn preferences() -> ScrollArea {
    let (root, body) = page(&tr("Préférences"), &tr("Pour cet appareil seulement"));
    let p = app().prefs.borrow().clone();

    body.add_widget(&kit::section(&tr("Accent de couleur")));
    let swatches = accents();
    let phone = theme::SYSTEM_COLORS.load(std::sync::atomic::Ordering::Relaxed);
    if phone {
        swatches.set_visible(!p.system_colors);
        let mut g = Group::new();
        let s = swatches.clone();
        g.switch(Some(StandardIcon::Palette), &tr("Couleurs du téléphone"), &tr("Celles de ton fond d'écran"), p.system_colors, move |on| {
            s.set_visible(!on);
            change(|p| p.system_colors = on);
        });
        body.add_widget(&g.build());
    }
    body.add_widget(&swatches);

    body.add_widget(&kit::section(&tr("Couleurs des salles")));
    body.add_widget(&kit::choice(&keyed(&[("delta", tr("Selon l'état")), ("temperature", tr("Température"))]), &p.home_colors, |c| change(|p| p.home_colors = c)));
    body.add_widget(&kit::section(&tr("Mode daltonien")));
    body.add_widget(&kit::choice(&keyed(&[("none", tr("Aucun")), ("red-green", tr("Rouge-vert")), ("blue-yellow", tr("Bleu-jaune"))]), &p.color_vision, |c| change(|p| p.color_vision = c)));
    body.add_widget(&ui::dim(&tr("Des couleurs qui restent distinctes, et un signe pour chaque état (▼ ● ▲).")));

    body.add_widget(&kit::section(&tr("Unité de température")));
    body.add_widget(&kit::choice(&keyed(&[("C", "°C".into()), ("F", "°F".into())]), &p.unit, |u| change(|p| p.unit = u)));
    body.add_widget(&kit::section(&tr("Langue")));
    body.add_widget(&kit::choice(&keyed(&[("auto", tr("Système")), ("fr", "Français".into()), ("en", "English".into())]), &p.language, |l| {
        change(|p| p.language = l);
        app().toast(&tr("La langue change au prochain lancement"), Tone::Neutral);
    }));

    body.add_widget(&kit::section(&tr("Notifications de consigne")));
    let rooms = kit::choice(&keyed(&[("favorites", tr("Favoris")), ("all", tr("Toutes les salles"))]), &p.notify_rooms, |r| change(|p| p.notify_rooms = r));
    rooms.set_visible(p.notifications);
    let mut g = Group::new();
    let r = rooms.clone();
    g.switch(Some(StandardIcon::Bell), &tr("Notifications"), &tr("Quand une salle atteint sa consigne ou s'en écarte, tant que l'application est ouverte."), p.notifications, move |on| {
        r.set_visible(on);
        change(|p| p.notifications = on);
        if on {
            crate::notify::start();
        } else {
            crate::notify::stop();
        }
    });
    g.go(StandardIcon::Bell, &tr("Tester"), &tr("Envoie une notification maintenant"), crate::notify::test);
    body.add_widget(&g.build());
    body.add_widget(&rooms);

    body.add_widget(&kit::section(&tr("Divers")));
    let mut g = Group::new();
    g.switch(Some(StandardIcon::Star), &tr("Thèmes de saison"), &tr("Une couleur et un mot pour Noël, Halloween, Pâques…"), p.seasons, |on| change(|p| p.seasons = on));
    body.add_widget(&g.build());
    root
}

/// Couleurs au choix : celle de ThermoBox et ses palettes.
fn accents() -> FlowLayout {
    let flow = FlowLayout::new();
    flow.set_spacing(8);
    flow.set_item_width(56);
    let dark = theme::dark();
    let mut list = vec![("default".to_string(), tr("ThermoBox"), DEFAULT_ACCENT)];
    list.extend(PALETTES.iter().map(|x| (x.id.to_string(), tr(x.label), palette_color(x.h, x.c, dark))));
    let all: std::rc::Rc<std::cell::RefCell<Vec<(String, Canvas)>>> = Default::default();
    for (id, name, color) in list {
        let c = Canvas::new();
        c.set_minimum_size(56, 56);
        c.set_corner_radius(28);
        c.set_background(Some(color));
        c.set_accessible_name(&name);
        let me = id.clone();
        c.on_draw(move |w, h| {
            let mut d = Drawing::new();
            if !cfg!(target_os = "android") {
                d.fill(Path::rounded_rect(Rect::new(0.0, 0.0, w, h), 28.0), color);
            }
            if app().prefs.borrow().accent == me {
                let ink = if color.luminance() > 0.5 { Color::hex("#1b1b1b") } else { Color::hex("#ffffff") };
                let mut p = Path::new();
                p.move_to(w * 0.34, h * 0.52).line_to(w * 0.46, h * 0.63).line_to(w * 0.67, h * 0.39);
                d.stroke(p, Stroke::new(3.0, ink));
            }
            d
        });
        let (id2, all2) = (id.clone(), all.clone());
        c.on_click(move || {
            let id = id2.clone();
            change(|p| p.accent = id);
            all2.borrow().iter().for_each(|x| x.1.update());
        });
        all.borrow_mut().push((id, c.clone()));
        // Dans une rangée : la grille ne donne pas sa hauteur à un dessin seul.
        let cell = VBoxLayout::new();
        cell.add_widget(&c);
        flow.add_widget(&cell);
    }
    flow
}

// ── À propos ────────────────────────────────────────────────────────────

fn about() -> ScrollArea {
    let a = app();
    let (root, body) = page("ThermoBox", &tr("La température de chaque salle, en un coup d'œil."));
    let version = |t: &str| {
        let l = Label::styled(t, TextStyle::Body);
        l.set_tone(Tone::Dim);
        l
    };
    let server = a.session().map(|s| s.api.base).and_then(|b| a.servers.borrow().get(&b).map(|i| i.version.clone())).unwrap_or_default();
    body.add_widget(&kit::section(&tr("Versions")));
    let mut g = Group::new();
    g.with(Some(StandardIcon::Computer), &tr("Application"), &tr("Composants natifs, NativeUI"), &version(env!("THERMOBOX_VERSION")));
    let v = version(&server);
    g.with(Some(StandardIcon::Server), &tr("Serveur REST"), "", &v);
    body.add_widget(&g.build());
    if a.session().is_some_and(|s| s.admin()) {
        request(|a| a.get::<UpdatesState>("/updates", &[]), move |r| {
            if let Some(x) = r.ok().and_then(|u| u.installed_version) {
                v.set_text(x);
            }
        });
    }
    let link = |g: &mut Group, icon, title: &str, detail: &str, url: String| {
        g.go(icon, title, detail, move || app().app.open_url(&url).or_toast());
    };
    body.add_widget(&kit::section(&tr("Code source")));
    let mut g = Group::new();
    let base = "https://github.com/IbraxTheKing";
    link(&mut g, StandardIcon::Server, "ThermoBox", &tr("Serveur REST, base de données et boîtiers"), format!("{base}/ThermoBox"));
    link(&mut g, StandardIcon::Code, "Thermobox-Client", &tr("Ce client natif"), format!("{base}/Thermobox-Client"));
    link(&mut g, StandardIcon::Grid, "NativeUI", &tr("L'interface native de chaque système"), format!("{base}/nativeui"));
    body.add_widget(&g.build());
    body.add_widget(&kit::section(&tr("Crédits")));
    let mut g = Group::new();
    link(&mut g, StandardIcon::User, "IbraxTheKing", &tr("Conception et développement de ThermoBox"), base.into());
    body.add_widget(&g.build());
    root
}
