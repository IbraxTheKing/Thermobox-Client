//! À propos — `pages/about/` : les versions de ce qui compose ThermoBox ici
//! (ce client, le serveur REST auquel il parle), les dépôts GitHub et les
//! crédits.

use std::cell::RefCell;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::UpdatesState;
use crate::app::{app, request, Page};
use crate::i18n::{tr, tr1};
use crate::ui;

pub struct About {
    root: ScrollArea,
    /// La vue garde ses widgets nommés (et le rechargement à chaud).
    _view: View,
    versions: VBoxLayout,
    /// Lignes de la mise à jour du client (refaites à chaque changement d'état).
    client_update: RefCell<Option<VBoxLayout>>,
    server: RefCell<Option<Result<UpdatesState, ()>>>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<About>>> = const { RefCell::new(None) };
}

fn page() -> Rc<About> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

const VERSION: &str = env!("THERMOBOX_VERSION");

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
                app().toast(&e.to_string(), Tone::Error);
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
        client_update: RefCell::new(None),
        server: RefCell::new(None),
        _view: view,
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    crate::update::on_change(|| {
        if let Some(b) = page().client_update.borrow().as_ref() {
            crate::pages::updates::fill(b);
        }
    });
    app().register("about", &tr("À propos"), &me.root, me.clone());
}

impl Page for About {
    fn show(&self, _arg: Option<i64>) {
        self.render_versions();
        // Versions du client publiées sur GitHub (au plus une lecture par heure).
        crate::update::check(false);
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
        v.add_widget(&Separator::new());
        let box_ = VBoxLayout::with_spacing(8);
        box_.set_class("list-row", true);
        crate::pages::updates::fill(&box_);
        v.add_widget(&box_);
        *self.client_update.borrow_mut() = Some(box_);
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
    }
}
