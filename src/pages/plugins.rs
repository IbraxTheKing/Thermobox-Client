//! Plugins — `pages/plugins/` du client Angular : ceux de cet appareil, ceux
//! des dépôts (le dépôt officiel et ceux de l'utilisateur), une archive du
//! disque, et ceux du serveur. Rien n'est installé avant que l'utilisateur ait
//! lu ce que le plugin demande.
//!
//! Toutes les cartes ont la même forme : icône, nom et auteur, puis l'action,
//! toujours à droite.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::app::{app, OrToast, Page};
use crate::i18n::{tr, tr1, tr2};
use crate::plugins::repos::{self, Entry, Repo};
use crate::plugins::{self, package};
use crate::{format, ui};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Installed,
    Browse,
    Repositories,
    Server,
}

const TABS: [Tab; 4] = [Tab::Installed, Tab::Browse, Tab::Repositories, Tab::Server];
const KINDS: [&str; 5] = ["", "feature", "customization", "accessibility", "theme"];
const ICON: i32 = 36;

pub struct Plugins {
    root: ScrollArea,
    add: PushButton,
    tabs: SegmentedControl,
    filters: VBoxLayout,
    body: VBoxLayout,
    tab: Cell<Tab>,
    words: RefCell<String>,
    kind: Cell<usize>,
    /// Montrer aussi ce qui ne peut pas tourner ici.
    others: Cell<bool>,
    read: Cell<bool>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Plugins>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Plugins> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

fn kind_label(k: &str) -> String {
    match k {
        "" => tr("Tous"),
        "theme" => tr("Thèmes"),
        "customization" => tr("Personnalisation"),
        "accessibility" => tr("Accessibilité"),
        _ => tr("Fonctionnalités"),
    }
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
    titles.add_widget(&ui::dim(&tr("Des pages et des panneaux ajoutés à l'application. Un plugin les décrit, sans code : il ne fait que ce que ses permissions disent.")));
    head.add_widget(&titles);
    let add = ui::button(StandardIcon::FolderOpen, &tr("Installer une archive…"), ButtonStyle::Tonal);
    add.set_valign(Align::Center);
    add.clicked().connect(|_| choose());
    head.add_widget(&add);
    col.add_widget(&head);
    let tabs = SegmentedControl::new(&[]);
    tabs.set_halign(Align::Start);
    col.add_widget(&tabs);

    let filters = VBoxLayout::with_spacing(10);
    let row = HBoxLayout::with_spacing(8);
    let search = LineEdit::search();
    search.set_placeholder_text(&tr("Rechercher un plugin…"));
    search.set_accessible_name(&tr("Rechercher un plugin…"));
    search.set_hexpand(true);
    row.add_widget(&search);
    let kinds: Vec<String> = KINDS.iter().map(|k| kind_label(k)).collect();
    let kind = ComboBox::new(&kinds.iter().map(String::as_str).collect::<Vec<_>>());
    kind.set_accessible_name(&tr("Catégorie"));
    row.add_widget(&kind);
    let again = ui::icon_button(StandardIcon::Refresh, &tr("Relire les dépôts"));
    again.clicked().connect(|_| {
        repos::read_all();
        page().render();
    });
    row.add_widget(&again);
    filters.add_widget(&row);
    col.add_widget(&filters);

    let body = VBoxLayout::with_spacing(12);
    col.add_widget(&body);
    root.set_widget(&col);
    let me = Rc::new(Plugins {
        root,
        add,
        tabs,
        filters,
        body,
        tab: Cell::new(Tab::Installed),
        words: RefCell::default(),
        kind: Cell::new(0),
        others: Cell::new(false),
        read: Cell::new(false),
    });
    app().register("plugins", &tr("Plugins"), &me.root, me.clone());
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    me.tabs.current_index_changed().connect(|i| {
        let p = page();
        let t = TABS[i.unwrap_or(0).min(3)];
        if p.tab.replace(t) != t {
            p.render();
        }
    });
    search.text_changed().connect(|t| {
        *page().words.borrow_mut() = t.trim().to_string();
        page().render();
    });
    kind.current_index_changed().connect(|i| {
        page().kind.set(i.unwrap_or(0));
        page().render();
    });
    plugins::on_change(|| {
        if app().current().is_some_and(|r| r.page == "plugins") {
            page().render();
        }
    });
}

// ── Installer ───────────────────────────────────────────────────────────

fn choose() {
    let a = app();
    let types = [FileFilter::new(&tr("Plugins ThermoBox"), &["tbplugin", "zip"])];
    a.app
        .pick_file(&a.win, &tr("Installer un plugin"), &types, |path| {
            let Some(path) = path else { return };
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| Ok((package::read(&b)?, b))) {
                Ok((pkg, bytes)) => confirm(pkg, bytes, "archive".into()),
                Err(e) => app().toast(&e, Tone::Error),
            }
        })
        .or_toast();
}

fn fetch(e: &Entry, repo: &str) {
    let repo = repo.to_string();
    app().toast(&tr1("Téléchargement de {0}…", &e.manifest.name), Tone::Neutral);
    repos::download(e, move |r| match r {
        Ok((pkg, bytes)) => confirm(pkg, bytes, repo),
        Err(e) => app().toast(&e, Tone::Error),
    });
}

/// Ce que le plugin est et demande, avant de l'installer ou de le mettre à jour.
fn confirm(pkg: package::Package, bytes: Vec<u8>, source: String) {
    let m = &pkg.manifest;
    if !m.universal() {
        return app().toast(&tr1("{0} contient du code ou change l'apparence : il ne tourne que dans le client Angular", &m.name), Tone::Warning);
    }
    if !m.runs_here() {
        return app().toast(&tr("Pas pour ce système"), Tone::Warning);
    }
    let before = plugins::plugin(&m.id).map(|p| p.pkg.manifest);
    let mut text = format!("{} {}", m.name, m.version);
    if let Some(a) = &m.author {
        text.push_str(&format!(" · {a}"));
    }
    text.push_str(&format!("\n{} : {}\n\n{}", tr("Provenance"), source_label(&source), tr("Ce plugin pourra :")));
    if m.permissions.is_empty() {
        text.push_str(&format!("\n• {}", tr("rien de plus que s'afficher")));
    }
    for p in &m.permissions {
        let new = before.as_ref().is_some_and(|b| !b.permissions.contains(p));
        text.push_str(&format!("\n• {}{}", package::permission_label(p), if new { format!(" ({})", tr("nouveau")) } else { String::new() }));
    }
    if source == "archive" {
        text.push_str(&format!("\n\n{}", tr("Archive installée à la main : n'installe que des plugins dont tu connais l'auteur.")));
    }
    let update = before.is_some();
    let (title, ok) = if update { (tr("Mettre à jour ce plugin ?"), tr("Mettre à jour")) } else { (tr("Installer ce plugin ?"), tr("Installer")) };
    ui::confirm(&title, &text, &ok, false, move || match plugins::install(&bytes, &source) {
        Ok(p) => app().toast(&if update { tr2("{0} mis à jour ({1})", p.manifest.name, p.manifest.version) } else { tr1("{0} installé", &p.manifest.name) }, Tone::Success),
        Err(e) => app().toast(&e, Tone::Error),
    });
}

fn source_label(source: &str) -> String {
    if source == "archive" {
        tr("Archive")
    } else if source.starts_with("server:") {
        tr("Plugin du serveur")
    } else {
        repos::all().iter().find(|r| r.url == source).map(Repo::label).unwrap_or_else(|| source.to_string())
    }
}

// ── Cartes ──────────────────────────────────────────────────────────────

/// Icône, nom, auteur et description ; `end` : ce qu'on peut en faire, à droite.
fn card(m: &package::Manifest, icon: impl FnOnce(&Card, &Icon, &HBoxLayout), verified: bool, about: &str, end: &[&dyn Fn(&HBoxLayout)]) -> (Card, VBoxLayout) {
    let card = Card::new();
    card.set_class("panel", true);
    let v = VBoxLayout::with_spacing(10);
    let head = HBoxLayout::with_spacing(12);
    let place = HBoxLayout::new();
    place.set_fixed_width(ICON);
    place.set_hexpand(false);
    place.set_valign(Align::Center);
    let none = Icon::sized(StandardIcon::Extensions, 22);
    none.set_hexpand(true);
    none.set_halign(Align::Center);
    none.set_tone(Tone::Dim);
    place.add_widget(&none);
    icon(&card, &none, &place);
    head.add_widget(&place);
    let t = VBoxLayout::with_spacing(1);
    t.set_hexpand(true);
    t.set_valign(Align::Center);
    let name = HBoxLayout::with_spacing(6);
    let l = Label::styled(&m.name, TextStyle::Strong);
    name.add_widget(&l);
    if verified {
        let i = Icon::sized(StandardIcon::Badge, 16);
        i.set_tone(Tone::Accent);
        i.set_valign(Align::Center);
        i.set_tool_tip(&tr("Vérifié : fait par ThermoBox, distribué par le dépôt officiel"));
        i.set_accessible_name(&tr("Vérifié"));
        name.add_widget(&i);
    }
    name.add_widget(&ui::dim(&m.version));
    t.add_widget(&name);
    let sub = ui::dim(about);
    sub.set_elided(true);
    sub.set_hexpand(true);
    sub.set_halign(Align::Fill);
    t.add_widget(&sub);
    head.add_widget(&t);
    let right = HBoxLayout::with_spacing(8);
    right.set_hexpand(false);
    right.set_valign(Align::Center);
    end.iter().for_each(|f| f(&right));
    head.add_widget(&right);
    v.add_widget(&head);
    if let Some(d) = &m.description {
        v.add_widget(&ui::wrap(d));
    }
    card.set_layout(&v);
    (card, v)
}

fn put_icon(place: &HBoxLayout, none: &Icon, img: &(u32, u32, Vec<u8>)) {
    none.set_visible(false);
    place.add_widget(&ui::image_view(img, ICON, ICON));
}

fn installed_card(p: &plugins::Installed) -> Card {
    let m = p.pkg.manifest.clone();
    let mut about = m.author.clone().unwrap_or_else(|| m.id.clone());
    about.push_str(&format!(" · {}", source_label(&p.source)));
    let vouched = repos::all().iter().any(|r| r.url == p.source && r.vouches(&m));
    let update = repos::update_of(p);
    let picture = m.icon.as_ref().and_then(|i| p.pkg.files.get(i)).and_then(|b| ui::decode_square(b, 2 * ICON as u32));
    let (card, v) = card(
        &m,
        |_, none, place| {
            if let Some(i) = &picture {
                put_icon(place, none, i);
            }
        },
        vouched,
        &about,
        &[
            &|h| {
                if let Some(e) = update.clone() {
                    let b = ui::button(StandardIcon::Download, &tr1("Mettre à jour ({0})", &e.manifest.version), ButtonStyle::Accent);
                    let repo = p.source.clone();
                    b.clicked().connect(move |_| fetch(&e, &repo));
                    h.add_widget(&b);
                }
            },
            &|h| {
                let sw = Switch::new(p.enabled);
                sw.set_accessible_name(&m.name);
                sw.set_tool_tip(&if p.enabled { tr("Désactiver") } else { tr("Activer") });
                let id = m.id.clone();
                sw.toggled().connect(move |on| plugins::set_enabled(&id, *on));
                h.add_widget(&sw);
            },
            &|h| {
                let b = ui::icon_button(StandardIcon::Delete, &tr1("Supprimer {0}", &m.name));
                // Ceux du serveur partent avec lui : la place reste, vide
                b.set_enabled(!p.from_server());
                let (id, name) = (m.id.clone(), m.name.clone());
                b.clicked().connect(move |_| {
                    let id = id.clone();
                    ui::confirm(&tr("Supprimer ce plugin ?"), &tr1("{0} et ses données seront supprimés de cet appareil.", &name), &tr("Supprimer"), true, move || plugins::remove(&id));
                });
                h.add_widget(&b);
            },
        ],
    );
    permissions(&v, &m);
    if let Some(w) = plugins::why_not(p) {
        v.add_widget(&ui::message("", &w, Tone::Warning));
    } else if let Some(e) = plugins::error_of(&m.id) {
        v.add_widget(&ui::message(&tr("Erreur"), &e, Tone::Error));
    }
    card
}

fn offered_card(e: &Entry, r: &Repo) -> Card {
    let m = &e.manifest;
    let mine = plugins::plugin(&m.id);
    let newer = mine.as_ref().is_some_and(|p| p.source == r.url && repos::update_of(p).is_some());
    let refusal = repos::refusal(e);
    let kinds: Vec<String> = m.kinds().iter().map(|k| kind_label(k)).collect();
    let about = format!("{} · {}", m.author.clone().unwrap_or_else(|| m.id.clone()), kinds.join(", "));
    let (card, v) = card(
        m,
        |_, none, place| {
            if let Some(u) = &e.icon {
                let (place, none) = (place.clone(), none.clone());
                repos::icon(u, 2 * ICON as u32, move |i| put_icon(&place, &none, &i));
            }
        },
        r.vouches(m),
        &about,
        &[&|h| match (&mine, &refusal) {
            (_, Some(why)) => drop(h.add_widget(&Badge::new(why, Tone::Neutral))),
            (Some(_), _) if !newer => drop(h.add_widget(&Badge::new(&tr("Installé"), Tone::Success))),
            _ => {
                let text = if newer { tr("Mettre à jour") } else { tr("Installer…") };
                let b = ui::button(StandardIcon::Download, &text, ButtonStyle::Accent);
                b.set_accessible_name(&format!("{text} {}", m.name));
                let (e, url) = (e.clone(), r.url.clone());
                b.clicked().connect(move |_| fetch(&e, &url));
                h.add_widget(&b);
            }
        }],
    );
    permissions(&v, m);
    card
}

fn permissions(v: &VBoxLayout, m: &package::Manifest) {
    if m.permissions.is_empty() {
        return;
    }
    let row = HBoxLayout::with_spacing(6);
    row.set_halign(Align::Start);
    for p in &m.permissions {
        let b = Badge::new(p, if p == "server.write" { Tone::Warning } else { Tone::Neutral });
        b.set_tool_tip(&package::permission_label(p));
        row.add_widget(&b);
    }
    v.add_widget(&row);
}

// ── Onglets ─────────────────────────────────────────────────────────────

impl Plugins {
    fn keeps(&self, m: &package::Manifest) -> bool {
        let kind = KINDS[self.kind.get().min(4)];
        let all = [Some(&m.name), m.description.as_ref(), m.author.as_ref(), Some(&m.id)].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
        (kind.is_empty() || m.kinds().iter().any(|k| k == kind)) && self.words.borrow().split_whitespace().all(|w| format::matches(&all, w))
    }

    fn render(&self) {
        self.body.clear();
        let on = plugins::enabled();
        self.add.set_visible(on);
        self.tabs.set_visible(on);
        self.filters.set_visible(on && matches!(self.tab.get(), Tab::Installed | Tab::Browse));
        if !on {
            self.body.add_widget(&ui::empty_state(
                StandardIcon::Extensions,
                &tr("Le support des plugins est désactivé"),
                &tr("Rien n'est chargé tant que vous ne l'activez pas."),
            ));
            let b = ui::button(StandardIcon::Check, &tr("Activer les plugins"), ButtonStyle::Accent);
            b.set_halign(Align::Center);
            b.clicked().connect(|_| {
                plugins::set_support(true);
                page().open();
            });
            self.body.add_widget(&b);
            return;
        }
        let server = plugins::server_parts().is_some();
        if !server && self.tab.get() == Tab::Server {
            self.tab.set(Tab::Installed);
        }
        let n = repos::updates();
        let first = if n > 0 { format!("{} ({})", tr("Installés"), format::plural(n, &tr("mise à jour"), &tr("mises à jour"))) } else { tr("Installés") };
        let names = [first, tr("Parcourir"), tr("Dépôts"), tr("Du serveur")];
        self.tabs.set_items(&names[..if server { 4 } else { 3 }].iter().map(String::as_str).collect::<Vec<_>>());
        self.tabs.set_current_index(TABS.iter().position(|t| *t == self.tab.get()));
        match self.tab.get() {
            Tab::Installed => self.installed(),
            Tab::Browse => self.browse(),
            Tab::Repositories => self.repositories(),
            Tab::Server => self.server(),
        }
    }

    /// Relit les dépôts à la première ouverture de la page.
    fn open(&self) {
        if plugins::enabled() && !self.read.replace(true) {
            repos::read_all();
        }
        self.render();
    }

    fn nothing_matches(&self) {
        self.body.add_widget(&ui::empty_state(StandardIcon::Search, &tr("Aucun plugin ne correspond"), ""));
    }

    fn installed(&self) {
        let list = plugins::installed();
        if list.is_empty() {
            self.body.add_widget(&ui::empty_state(StandardIcon::Extensions, &tr("Aucun plugin installé"), &tr("Parcours les dépôts, ou installe une archive .tbplugin.")));
            let b = ui::button(StandardIcon::Search, &tr("Parcourir les dépôts"), ButtonStyle::Accent);
            b.set_halign(Align::Center);
            b.clicked().connect(|_| {
                page().tab.set(Tab::Browse);
                page().render();
            });
            self.body.add_widget(&b);
            return;
        }
        let new = ui::arrivals("plugins", list.iter().map(|p| p.pkg.manifest.id.clone()));
        let shown: Vec<_> = list.iter().filter(|p| self.keeps(&p.pkg.manifest)).collect();
        if shown.is_empty() {
            self.nothing_matches();
        }
        for p in shown {
            let c = installed_card(p);
            self.body.add_widget(&c);
            if new.contains(&p.pkg.manifest.id) {
                ui::enter(&c);
            }
        }
    }

    fn browse(&self) {
        let (mut any, mut hidden) = (false, 0);
        for r in repos::all() {
            let kept: Vec<&Entry> = r.entries.iter().flatten().filter(|e| self.keeps(&e.manifest)).collect();
            let (usable, not): (Vec<&Entry>, Vec<&Entry>) = kept.into_iter().partition(|e| repos::refusal(e).is_none());
            hidden += not.len();
            let shown: Vec<&Entry> = if self.others.get() { usable.into_iter().chain(not).collect() } else { usable };
            if shown.is_empty() && r.error.is_none() && r.entries.is_some() {
                continue;
            }
            any = true;
            self.body.add_widget(&ui::section_title(&r.label()));
            if let Some(e) = &r.error {
                self.body.add_widget(&ui::message(&tr("Dépôt illisible"), e, Tone::Warning));
            } else if r.entries.is_none() {
                self.body.add_widget(&ui::loading(&tr("Lecture du dépôt…")));
            }
            for e in shown {
                self.body.add_widget(&offered_card(e, &r));
            }
        }
        if !any {
            if self.words.borrow().is_empty() && self.kind.get() == 0 {
                self.body.add_widget(&ui::empty_state(StandardIcon::Extensions, &tr("Aucun plugin pour ce client pour l'instant"), &tr("Ceux des dépôts sont faits pour le client Angular : ils contiennent du code, ou changent son apparence.")));
            } else {
                self.nothing_matches();
            }
        }
        if hidden > 0 {
            let text = if self.others.get() { tr("Masquer ceux qui ne tournent pas ici") } else { tr1("Montrer aussi ceux qui ne tournent pas ici ({0})", hidden) };
            let b = PushButton::new(&text);
            b.set_style(ButtonStyle::Flat);
            b.set_halign(Align::Center);
            b.clicked().connect(|_| {
                let p = page();
                p.others.set(!p.others.get());
                p.render();
            });
            self.body.add_widget(&b);
        }
    }

    fn repositories(&self) {
        let c = Card::new();
        c.set_class("panel", true);
        let v = VBoxLayout::with_spacing(12);
        for r in repos::all() {
            let b = ui::icon_button(StandardIcon::Delete, &tr("Retirer ce dépôt"));
            b.set_enabled(!r.official);
            let url = r.url.clone();
            b.clicked().connect(move |_| repos::remove(&url));
            let mut hint = r.url.clone();
            match (&r.error, &r.entries) {
                (Some(e), _) => hint.push_str(&format!("\n{e}")),
                (_, Some(l)) => hint.push_str(&format!("\n{}", format::plural(l.len(), &tr("plugin"), &tr("plugins")))),
                _ => {}
            }
            v.add_widget(&ui::setting_row(&r.label(), &hint, &b));
        }
        c.set_layout(&v);
        self.body.add_widget(&c);
        let row = HBoxLayout::with_spacing(8);
        let url = LineEdit::new();
        url.set_placeholder_text("https://exemple.org/thermobox/index.json");
        url.set_accessible_name(&tr("Ajouter un dépôt"));
        url.set_hexpand(true);
        row.add_widget(&url);
        let add = ui::button(StandardIcon::Add, &tr("Ajouter"), ButtonStyle::Accent);
        row.add_widget(&add);
        let go = Rc::new(move || {
            if let Err(e) = repos::add(&url.text()) {
                app().toast(&e, Tone::Error);
            }
        });
        let g = go.clone();
        add.clicked().connect(move |_| g());
        self.body.add_widget(&ui::field(&tr("Ajouter un dépôt"), &row, &tr("L'adresse du fichier index.json du dépôt. N'ajoute que des dépôts dont tu connais l'auteur.")));
    }

    fn server(&self) {
        let parts = plugins::server_parts().unwrap_or_default();
        let c = Card::new();
        c.set_class("panel", true);
        let v = VBoxLayout::with_spacing(12);
        let sw = Switch::new(plugins::server_accepted());
        sw.toggled().connect(|on| plugins::set_server_accepted(*on));
        v.add_widget(&ui::setting_row(
            &tr("Accepter les plugins du serveur"),
            &tr("Les plugins installés sur ce serveur par son administrateur peuvent ajouter des pages et des panneaux à l'application, avec les permissions affichées ; seulement quand tu es connecté à ce serveur."),
            &sw,
        ));
        c.set_layout(&v);
        self.body.add_widget(&c);
        if !plugins::server_accepted() {
            return;
        }
        if plugins::syncing() && parts.is_empty() {
            self.body.add_widget(&ui::loading(&tr("Lecture des plugins du serveur…")));
        } else if parts.is_empty() {
            self.body.add_widget(&ui::empty_state(StandardIcon::Server, &tr("Ce serveur n'envoie aucun plugin"), &tr("Son administrateur les installe dans Serveur › Plugins serveur.")));
        }
        for part in parts {
            match plugins::plugin(&part.id) {
                Some(p) if p.from_server() => drop(self.body.add_widget(&installed_card(&p))),
                Some(_) => drop(self.body.add_widget(&ui::message(&part.name, &tr("Un plugin du même identifiant est déjà installé sur cet appareil : la partie du serveur n'est pas utilisée."), Tone::Warning))),
                None => {
                    if let Some(e) = plugins::error_of(&part.id) {
                        self.body.add_widget(&ui::message(&part.name, &e, Tone::Error));
                    }
                }
            }
        }
    }
}

impl Page for Plugins {
    /// `plugins/1` : l'onglet Parcourir.
    fn show(&self, arg: Option<i64>) {
        if let Some(t) = arg {
            self.tab.set(TABS[(t.max(0) as usize).min(3)]);
        }
        self.open();
        plugins::sync_server_parts();
    }
    fn refresh(&self) {}
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Plugins"))
    }
}
