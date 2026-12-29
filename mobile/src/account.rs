//! Compte : autres comptes, préférences de l'appareil, déconnexion.

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::app::app;
use crate::i18n::{tr, tr1};
use crate::store::Preferences;
use crate::{labelled, page, row, ui};

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("account", move |_| {
        let name = app().session().map(|s| s.user.username).unwrap_or_default();
        Screen::new(name, &home(&n))
    });
    nav.register("password", |_| Screen::new(tr("Nouveau mot de passe"), &crate::login::new_password(false)));
    let _ = nav.push("account");
    nav
}

fn change(f: impl FnOnce(&mut Preferences)) {
    let a = app();
    f(&mut a.prefs.borrow_mut());
    a.save_prefs();
}

fn home(nav: &Navigator) -> ScrollArea {
    let a = app();
    let Some(s) = a.session() else { return page("").0 };
    let (root, body) = page(&format!("{} · {}", s.role().label(), a.server_label(&s.api.base)));

    let (card, v) = ui::panel(&tr("Comptes"));
    for acc in a.accounts.borrow().sorted().into_iter().filter(|x| x.key != s.key) {
        let name = acc.user.username.clone();
        let detail = a.server_label(&acc.server);
        v.add_widget(&row(
            StandardIcon::User,
            &name,
            &detail,
            Some(Box::new(move || {
                if acc.openable() {
                    app().open_account(&acc);
                } else {
                    app().show_login();
                }
            })),
        ));
    }
    v.add_widget(&row(StandardIcon::Add, &tr("Ajouter un compte"), "", Some(Box::new(|| app().show_login()))));
    let n = nav.clone();
    v.add_widget(&row(
        StandardIcon::Lock,
        &tr("Changer le mot de passe"),
        "",
        Some(Box::new(move || {
            let _ = n.push("password");
        })),
    ));
    let out = ui::button(StandardIcon::Undo, &tr("Se déconnecter"), ButtonStyle::Flat);
    out.clicked().connect(|_| Timer::single_shot(0, || app().log_out()));
    v.add_widget(&out);
    body.add_widget(&card);

    let (card, v) = ui::panel(&tr("Préférences"));
    let p = a.prefs.borrow().clone();
    let choice = |labels: &[String], at: usize| {
        let c = SegmentedControl::new(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        c.set_current_index(Some(at));
        c
    };
    let themes = ["auto", "light", "dark"];
    let t = choice(&[tr("Système"), tr("Clair"), tr("Sombre")], themes.iter().position(|x| *x == p.theme).unwrap_or(0));
    t.current_index_changed().connect(move |i| change(|p| p.theme = themes[i.unwrap_or(0)].into()));
    labelled(&v, &tr("Thème"), &t);
    let u = choice(&["°C".into(), "°F".into()], (p.unit == "F") as usize);
    u.current_index_changed().connect(|i| change(|p| p.unit = if *i == Some(1) { "F" } else { "C" }.into()));
    labelled(&v, &tr("Unité de température"), &u);
    let langs = ["auto", "fr", "en"];
    let l = choice(&[tr("Système"), "Français".into(), "English".into()], langs.iter().position(|x| *x == p.language).unwrap_or(0));
    l.current_index_changed().connect(move |i| {
        change(|p| p.language = langs[i.unwrap_or(0)].into());
        app().toast(&tr("La langue change au prochain lancement"), Tone::Neutral);
    });
    labelled(&v, &tr("Langue"), &l);
    body.add_widget(&card);
    body.add_widget(&ui::dim(&tr1("ThermoBox {0} (bêta) · composants natifs, NativeUI. L'application officielle reste celle de Thermobox-Ng-Client.", env!("THERMOBOX_VERSION"))));
    root
}
