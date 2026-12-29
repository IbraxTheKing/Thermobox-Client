//! Plugins — `pages/plugins/` du client Angular : les plugins de cet appareil
//! (installer une archive, activer, retirer) et ceux du serveur (les accepter).
//! Seuls les plugins universels tournent ici ; les autres sont listés avec la
//! raison.

use std::rc::Rc;

use nativeui::prelude::*;

use crate::app::OrToast;
use crate::app::{app, Page};
use crate::i18n::{tr, tr1};
use crate::plugins::{self, package};
use crate::ui;

pub struct Plugins {
    root: ScrollArea,
    add: PushButton,
    body: VBoxLayout,
}

thread_local! {
    static PAGE: std::cell::RefCell<Option<Rc<Plugins>>> = const { std::cell::RefCell::new(None) };
}

fn page() -> Option<Rc<Plugins>> {
    PAGE.with(|p| p.borrow().clone())
}

pub fn build() {
    let root = ScrollArea::new();
    root.set_class("page", true);
    let col = VBoxLayout::new();
    col.set_class("page-body", true);
    let head = HBoxLayout::new();
    head.set_class("page-head", true);
    let titles = VBoxLayout::new();
    titles.set_class("page-titles", true);
    let t = Label::new(&tr("Plugins"));
    t.set_class("page-title", true);
    titles.add_widget(&t);
    titles.add_widget(&ui::dim(&tr("Des fonctionnalités ajoutées à l'application. Chacun tourne isolé, avec les permissions affichées.")));
    head.add_widget(&titles);
    let add = ui::button(
        StandardIcon::Add,
        &tr("Installer une archive…"),
        ButtonStyle::Accent,
    );
    add.set_valign(Align::Center);
    add.clicked().connect(|_| choose());
    head.add_widget(&add);
    col.add_widget(&head);
    let body = VBoxLayout::with_spacing(14);
    col.add_widget(&body);
    root.set_widget(&col);
    let me = Rc::new(Plugins { root, add, body });
    app().register("plugins", &tr("Plugins"), &me.root, me.clone());
    PAGE.with(|p| *p.borrow_mut() = Some(me));
    plugins::on_change(|| {
        if app()
            .current()
            .map(|r| r.page == "plugins")
            .unwrap_or(false)
        {
            if let Some(p) = page() {
                p.render();
            }
        }
    });
}

fn choose() {
    let a = app();
    a.app.pick_file(
        &a.win,
        &tr("Installer un plugin"),
        &[FileFilter::new(
            &tr("Plugins ThermoBox"),
            &["tbplugin", "zip"],
        )],
        |path| {
            let Some(path) = path else { return };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => return app().toast(&e.to_string(), Tone::Error),
            };
            match package::read(&bytes) {
                Ok(pkg) => confirm(pkg.manifest.clone(), bytes),
                Err(e) => app().toast(&e, Tone::Error),
            }
        },
    ).or_toast();
}

/// Les permissions, avant l'installation.
fn confirm(m: package::Manifest, bytes: Vec<u8>) {
    let mut text = tr1("{0} demande :", &m.name);
    if m.permissions.is_empty() {
        text.push_str(&format!(
            "\n• {}",
            tr("Aucune permission : il ne fait que s'exécuter, isolé")
        ));
    }
    for p in &m.permissions {
        text.push_str(&format!("\n• {}", package::permission_label(p)));
    }
    if !m.universal() {
        text.push_str(&format!("\n\n{}", tr("Il ne tournera pas ici : il est fait pour le client Angular (thème, HTML, mode ou onglets).")));
    }
    ui::confirm(
        &tr("Installer ce plugin ?"),
        &text,
        &tr("Installer"),
        false,
        move || match plugins::install_archive(&bytes) {
            Ok(p) => app().toast(&tr1("{0} installé", &p.manifest.name), Tone::Success),
            Err(e) => app().toast(&e, Tone::Error),
        },
    );
}

impl Plugins {
    fn render(&self) {
        self.body.clear();
        self.add.set_visible(plugins::enabled());
        if !plugins::enabled() {
            self.body.add_widget(&ui::empty_state(
                StandardIcon::Extensions,
                &tr("Le support des plugins est désactivé"),
                &tr("Rien n'est chargé tant que vous ne l'activez pas."),
            ));
            let on = ui::button(StandardIcon::Check, &tr("Activer les plugins"), ButtonStyle::Accent);
            on.set_halign(Align::Center);
            on.clicked().connect(|_| plugins::set_support(true));
            self.body.add_widget(&on);
            return;
        }
        // Plugins du serveur
        if let Some(parts) = plugins::server_parts() {
            let card = Card::new();
            card.set_class("panel", true);
            let v = VBoxLayout::with_spacing(12);
            let sw = Switch::new(plugins::server_accepted());
            sw.toggled().connect(|on| plugins::set_server_accepted(*on));
            v.add_widget(&ui::setting_row(
                &tr("Accepter les plugins du serveur"),
                &tr("Les plugins installés sur ce serveur par son administrateur peuvent ajouter des pages et des panneaux à l'application. Ils s'exécutent isolés, comme les autres, avec les permissions affichées ; ils ne tournent que lorsque vous êtes connecté à ce serveur."),
                &sw,
            ));
            if plugins::server_accepted() {
                if plugins::syncing() && parts.is_empty() {
                    v.add_widget(&ui::dim(&tr("Lecture des plugins du serveur…")));
                } else if parts.is_empty() {
                    v.add_widget(&ui::dim(&tr("Ce serveur n'envoie aucun plugin")));
                } else {
                    v.add_widget(&ui::dim(&crate::format::plural(
                        parts.len(),
                        &tr("plugin du serveur"),
                        &tr("plugins du serveur"),
                    )));
                }
            }
            card.set_layout(&v);
            self.body.add_widget(&card);
        }
        let list = plugins::installed();
        if list.is_empty() {
            self.body.add_widget(&ui::empty_state(
                StandardIcon::Extensions,
                &tr("Aucun plugin"),
                &tr("Installez une archive .tbplugin, ou acceptez les plugins du serveur."),
            ));
            return;
        }
        let new = ui::arrivals("plugins", list.iter().map(|p| p.pkg.manifest.id.clone()));
        for p in list {
            let card = card_of(&p);
            self.body.add_widget(&card);
            if new.contains(&p.pkg.manifest.id) {
                ui::enter(&card);
            }
        }
    }
}

fn card_of(p: &plugins::Installed) -> Card {
    let m = &p.pkg.manifest;
    let card = Card::new();
    card.set_class("panel", true);
    let v = VBoxLayout::with_spacing(10);
    let head = HBoxLayout::new();
    head.set_class("list-row", true);
    head.add_widget(&Icon::new(if p.from_server() {
        StandardIcon::Server
    } else {
        StandardIcon::Extensions
    }));
    let t = VBoxLayout::new();
    let name = Label::new(&format!("{} {}", m.name, m.version));
    name.set_class("row-title", true);
    t.add_widget(&name);
    let mut sub = m.id.clone();
    if let Some(a) = &m.author {
        sub.push_str(&format!(" · {a}"));
    }
    if p.from_server() {
        sub.push_str(&format!(" · {}", tr("Plugin du serveur")));
    }
    t.add_widget(&ui::dim(&sub));
    head.add_widget(&t);
    let why = plugins::why_not(p);
    if why.is_none() {
        head.add_widget(&Badge::new(&tr("Angular et natif"), Tone::Accent));
    }
    let sw = Switch::new(p.enabled);
    sw.set_valign(Align::Center);
    let id = m.id.clone();
    sw.toggled()
        .connect(move |on| plugins::set_enabled(&id, *on));
    head.add_widget(&sw);
    v.add_widget(&head);
    if let Some(d) = &m.description {
        let l = Label::new(d);
        l.set_word_wrap(true);
        v.add_widget(&l);
    }
    let perms = FlowLayout::new();
    perms.set_spacing(6);
    if m.permissions.is_empty() {
        perms.add_widget(&Badge::new(&tr("Aucune permission"), Tone::Neutral));
    }
    for perm in &m.permissions {
        let b = Badge::new(
            perm,
            if perm == "server.write" {
                Tone::Warning
            } else {
                Tone::Neutral
            },
        );
        b.set_tool_tip(&package::permission_label(perm));
        perms.add_widget(&b);
    }
    v.add_widget(&perms);
    if let Some(w) = why {
        v.add_widget(&ui::message("", &w, Tone::Warning));
    } else if let Some(e) = plugins::error_of(&m.id) {
        v.add_widget(&ui::message(&tr("Erreur"), &e, Tone::Error));
    }
    if !p.from_server() {
        let actions = HBoxLayout::new();
        actions.set_class("actions", true);
        let rm = ui::button(StandardIcon::Delete, &tr("Retirer"), ButtonStyle::Flat);
        let (id, name) = (m.id.clone(), m.name.clone());
        rm.clicked().connect(move |_| {
            let (id, name) = (id.clone(), name.clone());
            ui::confirm(
                &tr("Retirer ce plugin ?"),
                &tr1(
                    "{0} et ses données seront supprimés de cet appareil.",
                    &name,
                ),
                &tr("Retirer"),
                true,
                move || plugins::remove(&id),
            );
        });
        actions.add_widget(&rm);
        v.add_widget(&actions);
    }
    card.set_layout(&v);
    card
}

impl Page for Plugins {
    fn show(&self, _arg: Option<i64>) {
        self.render();
        plugins::sync_server_parts();
    }
    fn refresh(&self) {
        self.render();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Plugins"))
    }
}
