//! À propos — `pages/about/` : les versions de ce qui compose ThermoBox ici
//! (ce client, le serveur REST auquel il parle), les dépôts GitHub et les
//! crédits.

use std::cell::RefCell;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::{self, models::UpdatesState, GhRelease};
use crate::app::{app, request, spawn, Page};
use crate::i18n::{tr, tr1};
use crate::ui;

pub struct About {
    root: ui::PageRoot,
    versions: VBoxLayout,
    client_update: VBoxLayout,
    server: RefCell<Option<Result<UpdatesState, ()>>>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<About>>> = const { RefCell::new(None) };
    /// Dernière vérification des versions du client (une par lancement).
    static RELEASES: RefCell<Option<Result<Vec<GhRelease>, String>>> = const { RefCell::new(None) };
}

fn page() -> Rc<About> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Ligne de liste : icône, titre, détail, valeur à droite ; lien éventuel.
fn list_row(icon: Option<StandardIcon>, title: &str, detail: &str, value: Option<&str>, url: Option<&str>) -> HBoxLayout {
    let r = HBoxLayout::with_spacing(12);
    if let Some(i) = icon {
        let ic = Icon::sized(i, 20);
        ic.set_tone(Tone::Accent);
        ic.set_valign(Align::Center);
        r.add_widget(&ic);
    }
    let t = VBoxLayout::with_spacing(2);
    t.add_widget(&Label::styled(title, TextStyle::Strong));
    if !detail.is_empty() {
        t.add_widget(&ui::dim(detail));
    }
    t.set_hexpand(true);
    t.set_valign(Align::Center);
    r.add_widget(&t);
    if let Some(v) = value {
        let b = Badge::new(v, Tone::Neutral);
        b.set_valign(Align::Center);
        r.add_widget(&b);
    }
    if let Some(u) = url {
        let ext = Icon::new(StandardIcon::External);
        ext.set_tone(Tone::Dim);
        ext.set_valign(Align::Center);
        r.add_widget(&ext);
        let u = u.to_string();
        r.set_tool_tip(&u);
        r.on_click(move || {
            if let Err(e) = app().app.open_url(&u) {
                app().toast(&e, Tone::Error);
            }
        });
    }
    r
}

fn group(title: &str) -> (Any, VBoxLayout) {
    ui::panel(title)
}

use crate::app::Any;

pub fn build() {
    let root = ui::page_root(720);
    let b = &root.body;
    let eyebrow = Label::styled("Thermobox", TextStyle::Caption);
    eyebrow.set_tone(Tone::Accent);
    b.add_widget(&eyebrow);
    b.add_widget(&Label::styled(&tr("À propos"), TextStyle::LargeTitle));

    // Marque : logo, nom, devise.
    let mark = HBoxLayout::with_spacing(16);
    let logo = ImageView::new();
    logo.set_minimum_size(64, 64);
    logo.set_max_width(64);
    if let Some((w, h, px)) = ui::decode(include_bytes!("../../assets/logo.png"), 128) {
        logo.set_rgba(w, h, px);
    }
    logo.set_valign(Align::Center);
    mark.add_widget(&logo);
    let mt = VBoxLayout::with_spacing(4);
    mt.add_widget(&Label::styled("Thermobox", TextStyle::Title));
    mt.add_widget(&ui::dim(&tr("La température de chaque salle, en un coup d'œil.")));
    let pill = Badge::new(VERSION, Tone::Accent);
    pill.set_tone(Tone::Accent);
    pill.set_halign(Align::Start);
    mt.add_widget(&pill);
    mt.set_valign(Align::Center);
    mark.add_widget(&mt);
    b.add_widget(&mark);

    let (versions_card, versions) = group(&tr("Versions"));
    b.add_widget(&versions_card);
    let client_update = VBoxLayout::with_spacing(12);

    // Dépôts.
    let (card, v) = group(&tr("Code source"));
    v.add_widget(&list_row(
        Some(StandardIcon::Server),
        "ThermoBox",
        &tr("Serveur REST, base de données et boîtiers"),
        None,
        Some("https://github.com/IbraxTheKing/ThermoBox"),
    ));
    v.add_widget(&Separator::new());
    v.add_widget(&list_row(
        Some(StandardIcon::Code),
        "Thermobox-Ng-Client",
        &tr("Le client : web, PWA, iOS, Android, Windows, macOS et Linux"),
        None,
        Some("https://github.com/IbraxTheKing/Thermobox-Ng-Client"),
    ));
    v.add_widget(&Separator::new());
    v.add_widget(&list_row(
        Some(StandardIcon::Grid),
        "NativeUI",
        &tr("Les contrôles natifs de chaque système (WinUI 3, GTK 4, AppKit)"),
        None,
        Some("https://github.com/IbraxTheKing/nativeui"),
    ));
    b.add_widget(&card);

    // Crédits.
    let (card, v) = group(&tr("Crédits"));
    let me_row = HBoxLayout::with_spacing(12);
    let av = ui::avatar("i", 36, crate::theme::accent_shown());
    av.set_valign(Align::Center);
    me_row.add_widget(&av);
    let who = list_row(None, &tr("ib · IbraxTheKing"), &tr("Conception et développement de ThermoBox"), None, Some("https://github.com/IbraxTheKing"));
    who.set_hexpand(true);
    me_row.add_widget(&who);
    v.add_widget(&me_row);
    let libs: [(&str, String, &str); 9] = [
        ("NativeUI", tr("interface native multiplateforme"), "https://github.com/IbraxTheKing/nativeui"),
        ("WinUI 3 · Windows App SDK", tr("application Windows"), "https://learn.microsoft.com/windows/apps/winui/winui3/"),
        ("GTK 4 · libadwaita", tr("application Linux"), "https://gnome.pages.gitlab.gnome.org/libadwaita/"),
        ("AppKit", tr("application macOS"), "https://developer.apple.com/documentation/appkit"),
        ("ureq · rustls", tr("connexion au serveur (HTTPS)"), "https://github.com/algesten/ureq"),
        ("serde", tr("lecture des réponses JSON"), "https://serde.rs"),
        ("chrono", tr("dates et heures"), "https://github.com/chronotope/chrono"),
        ("image", tr("photos des salles et logos"), "https://github.com/image-rs/image"),
        ("Kotlin, Jersey, Jetty, Jackson", tr("serveur REST"), "https://github.com/IbraxTheKing/ThermoBox"),
    ];
    for (name, role, url) in libs.iter() {
        v.add_widget(&Separator::new());
        v.add_widget(&list_row(None, name, role, None, Some(url)));
    }
    b.add_widget(&card);
    b.add_widget(&ui::dim(&tr("ThermoBox est distribué sous licence MIT. © 2026 ib.")));
    b.add_stretch();

    let me = Rc::new(About { root, versions, client_update, server: RefCell::new(None) });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    app().register("about", &tr("À propos"), &me.root.scroll, me.clone());
}

impl Page for About {
    fn show(&self, _arg: Option<i64>) {
        self.render_versions();
        // Versions du client publiées sur GitHub : une fois par lancement.
        if RELEASES.with(|r| r.borrow().is_none()) {
            spawn(api::client_releases, |r| {
                RELEASES.with(|x| *x.borrow_mut() = Some(r));
                page().render_versions();
            });
        }
        if app().session().is_some() {
            request(
                |a| a.get::<UpdatesState>("/updates", &[]),
                |r| {
                    let p = page();
                    *p.server.borrow_mut() = Some(r.map_err(|_| ()));
                    p.render_versions();
                },
            );
        }
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("À propos"))
    }
}

impl About {
    fn render_versions(&self) {
        let v = &self.versions;
        v.clear();
        let a = app();
        let toolkit = a.app.capabilities().toolkit;
        v.add_widget(&list_row(
            Some(StandardIcon::Computer),
            &tr("Client Thermobox"),
            &format!("{} · NativeUI · {}", crate::platform_name(), toolkit),
            Some(VERSION),
            None,
        ));
        // Mise à jour du client.
        let latest = RELEASES.with(|r| r.borrow().clone());
        match latest {
            Some(Ok(list)) => {
                let newest = list
                    .iter()
                    .filter(|r| !r.draft && !r.prerelease)
                    .max_by(|x, y| api::version_key(&x.tag_name).cmp(&api::version_key(&y.tag_name)));
                v.add_widget(&Separator::new());
                match newest {
                    Some(r) if api::version_key(&r.tag_name) > api::version_key(VERSION) => {
                        v.add_widget(&list_row(
                            Some(StandardIcon::CloudDownload),
                            &tr("Nouvelle version du client"),
                            r.name.as_deref().unwrap_or(&r.tag_name),
                            Some(&r.tag_name),
                            Some(&r.html_url),
                        ));
                    }
                    _ => v.add_widget(&list_row(
                        Some(StandardIcon::Check),
                        &tr("Client à jour"),
                        &tr("Aucune version plus récente sur GitHub"),
                        None,
                        None,
                    )),
                }
            }
            Some(Err(e)) => {
                v.add_widget(&Separator::new());
                v.add_widget(&list_row(Some(StandardIcon::Warning), &tr("Versions du client"), &e, None, None));
            }
            None => {}
        }
        // Serveur.
        if let Some(s) = a.session() {
            v.add_widget(&Separator::new());
            let label = a.server_label(&s.api.base);
            let (detail, value) = match &*self.server.borrow() {
                Some(Ok(u)) => {
                    let channel = if u.channel == "PRERELEASE" { tr("préversions") } else { "stable".to_string() };
                    (tr1("Canal {0}", channel) + " · " + &label, u.installed_version.clone().unwrap_or_else(|| "sources".into()))
                }
                Some(Err(())) => (tr("Version non communiquée par le serveur"), "—".to_string()),
                None => (tr("Chargement…"), "—".to_string()),
            };
            v.add_widget(&list_row(Some(StandardIcon::Server), &tr("Serveur REST"), &detail, Some(&value), None));
        }
        let _ = &self.client_update;
    }
}
