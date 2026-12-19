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
    root: ScrollArea,
    /// La vue garde ses widgets nommés (et le rechargement à chaud).
    _view: View,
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

/// Ligne de liste (classe `list-row` du style) : icône, titre, détail,
/// valeur à droite ; lien éventuel.
fn list_row(icon: Option<StandardIcon>, title: &str, detail: &str, value: Option<&str>, url: Option<&str>) -> HBoxLayout {
    let r = HBoxLayout::new();
    r.set_class("list-row", true);
    if let Some(i) = icon {
        r.add_widget(&Icon::new(i));
    }
    let t = VBoxLayout::new();
    let tl = Label::new(title);
    tl.set_class("row-title", true);
    t.add_widget(&tl);
    if !detail.is_empty() {
        let d = Label::new(detail);
        d.set_class("dim", true);
        t.add_widget(&d);
    }
    r.add_widget(&t);
    if let Some(v) = value {
        r.add_widget(&Badge::new(v, Tone::Neutral));
    }
    if let Some(u) = url {
        let ext = Icon::new(StandardIcon::External);
        ext.set_class("go", true);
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

pub fn build() {
    let view = crate::views::view(nativeui::include_ui!("ui/views/about.nuiv"));
    let logo: ImageView = view.get("logo");
    if let Some((w, h, px)) = ui::decode(include_bytes!("../../assets/logo.png"), 128) {
        logo.set_rgba(w, h, px);
    }
    view.get::<Badge>("version").set_text(VERSION);

    // Dépôts.
    let repos: VBoxLayout = view.get("repos");
    for (i, (icon, name, detail, url)) in [
        (StandardIcon::Server, "ThermoBox", tr("Serveur REST, base de données et boîtiers"), "https://github.com/IbraxTheKing/ThermoBox"),
        (StandardIcon::Code, "Thermobox-Client", tr("Ce client natif : Windows, macOS et Linux"), "https://github.com/IbraxTheKing/Thermobox-Client"),
        (StandardIcon::Code, "Thermobox-Ng-Client", tr("Le client : web, PWA, iOS, Android, Windows, macOS et Linux"), "https://github.com/IbraxTheKing/Thermobox-Ng-Client"),
        (StandardIcon::Grid, "NativeUI", tr("Les contrôles natifs de chaque système (WinUI 3, GTK 4, AppKit)"), "https://github.com/IbraxTheKing/nativeui"),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            repos.add_widget(&Separator::new());
        }
        repos.add_widget(&list_row(Some(icon), name, &detail, None, Some(url)));
    }

    // Crédits.
    let credits: VBoxLayout = view.get("credits");
    let me_row = HBoxLayout::with_spacing(12);
    let av = ui::avatar("i", 36, crate::theme::accent_shown());
    av.set_valign(Align::Center);
    me_row.add_widget(&av);
    let who = list_row(None, &tr("ib · IbraxTheKing"), &tr("Conception et développement de ThermoBox"), None, Some("https://github.com/IbraxTheKing"));
    who.set_hexpand(true);
    me_row.add_widget(&who);
    credits.add_widget(&me_row);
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
        credits.add_widget(&Separator::new());
        credits.add_widget(&list_row(None, name, role, None, Some(url)));
    }

    let me = Rc::new(About {
        root: view.get("root"),
        versions: view.get("versions"),
        client_update: VBoxLayout::new(),
        server: RefCell::new(None),
        _view: view,
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    app().register("about", &tr("À propos"), &me.root, me.clone());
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
