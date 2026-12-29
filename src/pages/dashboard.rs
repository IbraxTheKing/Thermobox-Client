//! Aperçu / Maison — `pages/dashboard/` : les salles par bâtiment et par
//! étage, en cases colorées par l'écart à la consigne (Panneau) ou en
//! tuiles (Maison), avec leur courbe des 24 dernières heures.
//!
//! Recherche, filtre par bâtiment, voyants par état, barre d'écarts à deux
//! poignées, tolérance, taille des cartes, sections repliables et
//! réordonnables, favoris, aperçu rapide (appui long), menu contextuel,
//! actualisation toutes les 30 s.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::Point as ApiPoint;
use crate::app::OrToast;
use crate::app::{app, call, request, Any, Page};
use crate::chart::{self, Pt};
use crate::colors::{delta_color, room_color, tint_soft, tint_strong, RoomState, STATE_ORDER};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::{self, RoomSummary};
use crate::theme;
use crate::ui;

const NO_BUILDING: i64 = -1;
const TREND_PERIOD: i64 = 24 * 3_600_000;
const TREND_VALIDITY: i64 = 5 * 60_000;
const SPARKLINE_POINTS: usize = 96;
const MAX_IDS: usize = 200;
/// Cartes construites d'un coup : un écran et demi environ, puis la suite
/// entre deux images. Au-delà de `AUTO`, un bouton : avec des centaines de
/// salles, ni les cartes ni leurs courbes ne sont toutes demandées.
const BATCH: usize = 24;
/// Cartes construites d'office ; les suivantes à la demande.
const AUTO: usize = 120;
/// Tailles des cartes (petites, moyennes, grandes) du client Tauri.
const SIZES: [(f64, StandardIcon, &str); 3] = [
    (0.75, StandardIcon::Grid, "Petites cartes"),
    (1.0, StandardIcon::Dashboard, "Cartes moyennes"),
    (1.35, StandardIcon::Page, "Grandes cartes"),
];

/// Étape de construction différée.
enum Step {
    /// Une section apparaît (en-tête), avant ses cartes.
    Show(String),
    Card(String, FlowLayout, RoomSummary),
}

/// Section repliable (Favoris, un bâtiment) façon client Tauri : en-tête
/// « titre  nombre ⌄ », corps masqué quand elle est repliée.
struct Section {
    root: VBoxLayout,
    body: VBoxLayout,
    /// Cartes en attente d'une section repliée (construites à l'ouverture).
    pending: Vec<(FlowLayout, RoomSummary)>,
    open: Rc<Cell<bool>>,
}

thread_local! {
    static SEARCH: RefCell<Option<LineEdit>> = const { RefCell::new(None) };
}

/// Ctrl+F : la recherche de l'aperçu.
pub fn focus_search() {
    let a = app();
    if a.current().map(|r| r.page != "overview").unwrap_or(true) {
        a.goto_top("overview");
    }
    SEARCH.with(|s| {
        if let Some(e) = s.borrow().as_ref() {
            e.set_focus();
        }
    });
}

#[derive(Default)]
struct Filters {
    search: String,
    state: Option<RoomState>,
    building: Option<i64>,
    bottom: Option<f64>,
    top: Option<f64>,
}

pub struct Dashboard {
    root: ScrollArea,
    _view: View,
    title: Label,
    under: Label,
    greeting: Label,
    sentence: RichText,
    sizes: Vec<PushButton>,
    update: ui::Banner,
    /// Nouvelle version du client, installable depuis l'application.
    client: ui::Banner,
    lights: HBoxLayout,
    light_buttons: RefCell<Vec<(RoomState, PushButton)>>,
    toolbar: HBoxLayout,
    /// Les panneaux des plugins (`ui.panel`, slot « dashboard »).
    plugins: VBoxLayout,
    plugins_key: RefCell<String>,
    search: LineEdit,
    building: ComboBox,
    building_ids: RefCell<Vec<Option<i64>>>,
    scale: Scale,
    devices: ui::Banner,
    content: VBoxLayout,
    sections: RefCell<HashMap<String, Section>>,
    queue: RefCell<VecDeque<Step>>,
    /// « Afficher la suite », sous la dernière carte construite.
    more: PushButton,
    /// Cartes encore à construire sans qu'on le demande.
    budget: Cell<usize>,
    filling: Cell<bool>,
    waiting: Cell<bool>,
    filters: RefCell<Filters>,
    trends: RefCell<HashMap<i64, Option<Vec<Pt>>>>,
    trends_at: Cell<i64>,
    trends_asked: RefCell<HashSet<i64>>,
    cards: RefCell<HashMap<i64, RoomCard>>,
    layout_key: RefCell<String>,
    shown: Cell<bool>,
    animate_next: Cell<bool>,
}

impl Dashboard {
    pub fn new() -> Rc<Self> {
        let view = crate::views::view(nativeui::include_ui!("ui/views/dashboard.nuiv"));
        let root: ScrollArea = view.get("root");
        let title: Label = view.get("title");
        let greeting: Label = view.get("greeting");
        let under: Label = view.get("under");
        let sentence: RichText = view.get("sentence");
        sentence.set_selectable(false);
        sentence.set_halign(Align::Start);
        let size_box: HBoxLayout = view.get("sizes");
        let mut sizes = Vec::new();
        for (_, icon, tip) in SIZES {
            let b = ui::icon_button(icon, &tr(tip));
            size_box.add_widget(&b);
            sizes.push(b);
        }
        let refresh: PushButton = view.get("refresh");
        let update = ui::Banner::new(StandardIcon::Download, &tr("Nouvelle version de ThermoBox disponible"), "", Tone::Accent);
        update.set_action(&tr("Voir"));
        update.set_visible(false);
        view.fill("update", &update.root);
        let client = ui::Banner::new(StandardIcon::CloudDownload, "", "", Tone::Accent);
        client.set_action(&tr("Installer et redémarrer"));
        client.set_dismiss(&tr("Plus tard"));
        client.set_visible(false);
        view.fill("client-update", &client.root);
        let lights: HBoxLayout = view.get("lights");
        let toolbar: HBoxLayout = view.get("toolbar");
        let search: LineEdit = view.get("search");
        let building: ComboBox = view.get("building");
        let scale = Scale::new();
        view.fill("scale", &scale.root);
        let devices = ui::Banner::new(StandardIcon::Warning, "", &tr("Leurs mesures ne comptent dans aucune salle tant qu'ils ne sont pas rattachés."), Tone::Warning);
        devices.set_visible(false);
        view.fill("devices", &devices.root);
        let content: VBoxLayout = view.get("content");
        let more = PushButton::new("");
        more.set_halign(Align::Center);
        more.set_visible(false);
        view.fill("more", &more);
        let plugins_box: VBoxLayout = view.get("plugins");

        SEARCH.with(|s| *s.borrow_mut() = Some(search.clone()));

        let me = Rc::new(Self {
            root,
            _view: view,
            title,
            under,
            greeting,
            sentence,
            sizes,
            update,
            client,
            lights,
            light_buttons: RefCell::new(Vec::new()),
            toolbar,
            plugins: plugins_box,
            plugins_key: RefCell::new(String::new()),
            search,
            building,
            building_ids: RefCell::new(Vec::new()),
            scale,
            devices,
            content,
            sections: RefCell::new(HashMap::new()),
            queue: RefCell::new(VecDeque::new()),
            more,
            budget: Cell::new(AUTO),
            filling: Cell::new(false),
            waiting: Cell::new(false),
            filters: RefCell::new(Filters::default()),
            trends: RefCell::new(HashMap::new()),
            trends_at: Cell::new(0),
            trends_asked: RefCell::new(HashSet::new()),
            cards: RefCell::new(HashMap::new()),
            layout_key: RefCell::new(String::new()),
            shown: Cell::new(false),
            animate_next: Cell::new(true),
        });

        let m = me.clone();
        refresh.clicked().connect(move |_| {
            m.trends_at.set(0);
            app().reload_tree();
        });
        for (i, b) in me.sizes.iter().enumerate() {
            let m = me.clone();
            b.clicked().connect(move |_| {
                app().prefs.borrow_mut().card_size = SIZES[i].0;
                app().prefs.borrow().save();
                m.relayout_cards();
            });
        }
        let m = me.clone();
        me.more.clicked().connect(move |_| {
            m.budget.set(AUTO);
            m.fill(BATCH);
        });
        let m = me.clone();
        me.search.text_changed().connect(move |t| {
            m.filters.borrow_mut().search = t.clone();
            m.animate_next.set(true);
            m.render();
        });
        let m = me.clone();
        me.building.current_index_changed().connect(move |i| {
            let id = i.and_then(|i| m.building_ids.borrow().get(i).copied().flatten());
            if m.filters.borrow().building != id {
                m.filters.borrow_mut().building = id;
                m.animate_next.set(true);
                m.render();
            }
        });
        me.update.action.clicked().connect(|_| crate::pages::server::open_tab("updates"));
        me.client.action.clicked().connect(|_| crate::update::install());
        me.client.dismiss.clicked().connect(|_| crate::update::dismiss());
        let c = me.client.clone();
        crate::update::on_change(move || client_banner(&c));
        me.devices.action.clicked().connect(|_| app().goto_top("rooms"));
        let m = me.clone();
        me.scale.changed.connect(move |_| {
            {
                let mut f = m.filters.borrow_mut();
                let (lo, hi) = m.scale.bounds();
                f.bottom = lo;
                f.top = hi;
            }
            m.render();
        });
        let m = me.clone();
        me.scale.tolerance.value_changed().connect(move |v| {
            let t = (*v * 2.0).round() / 2.0;
            if (app().prefs.borrow().tolerance - t).abs() < 1e-9 {
                return;
            }
            app().prefs.borrow_mut().tolerance = t;
            app().prefs.borrow().save();
            m.scale.set_extent(extent());
            m.render_all();
        });
        let m = me.clone();
        me.scale.show_all.clicked().connect(move |_| {
            m.scale.reset();
            let mut f = m.filters.borrow_mut();
            f.bottom = None;
            f.top = None;
            drop(f);
            m.animate_next.set(true);
            m.render();
        });
        let m = me.clone();
        app().prefs_changed.connect(move |_| {
            if m.shown.get() {
                m.render_all();
            }
        });
        me
    }

    pub fn register(me: &Rc<Self>) {
        app().register("overview", &tr("Aperçu"), &me.root, me.clone());
    }

    fn panel(&self) -> bool {
        !app().home()
    }

    /// Recalcule tout (préférences, style).
    fn render_all(&self) {
        self.layout_key.borrow_mut().clear();
        self.cards.borrow_mut().clear();
        self.render();
    }

    fn all(&self) -> Vec<RoomSummary> {
        app().tree().map(|t| model::summaries(&t)).unwrap_or_default()
    }

    fn in_range(&self, delta: Option<f64>) -> bool {
        let f = self.filters.borrow();
        if f.bottom.is_none() && f.top.is_none() {
            return true;
        }
        let Some(d) = delta else { return false };
        f.bottom.map(|b| d >= b - 1e-9).unwrap_or(true) && f.top.map(|t| d <= t + 1e-9).unwrap_or(true)
    }

    fn visible(&self, all: &[RoomSummary]) -> Vec<RoomSummary> {
        let f = self.filters.borrow();
        let panel = self.panel();
        let mut v: Vec<RoomSummary> = all
            .iter()
            .filter(|r| match f.building {
                None => true,
                Some(NO_BUILDING) => r.building.is_none(),
                Some(b) => r.building.as_ref().map(|x| x.0) == Some(b),
            })
            .filter(|r| f.search.trim().is_empty() || format::matches(&format!("{} {}", r.room.name(), r.path), &f.search))
            .filter(|r| f.state.map(|s| s == r.state).unwrap_or(true))
            .cloned()
            .collect();
        drop(f);
        if panel {
            v.retain(|r| self.in_range(r.delta));
        }
        v.sort_by(|a, b| format::cmp_names(&a.room.name(), &b.room.name()));
        v
    }

    /// Le contenu de la page à partir de l'arbre.
    fn render(&self) {
        let a = app();
        let panel = self.panel();
        let Some(tree) = a.tree() else {
            if self.content.count() == 0 {
                self.content.add_widget(&ui::loading(&tr("Chargement des salles…")));
            }
            return;
        };
        let all = self.all();
        let ix = model::Index::new(&tree);

        // En-tête
        self.title.set_text(if panel { tr("Aperçu") } else { tr("Maison") });
        if panel {
            let mut under = a.rooms_word(all.len());
            if let Some(h) = last_reading(&all) {
                under.push_str(&tr1(", dernier relevé à {0}", h));
            }
            self.under.set_text(under);
            self.under.set_visible(true);
            self.sentence.set_visible(false);
            self.greeting.set_visible(false);
        } else {
            self.under.set_visible(false);
            let s = theme::season();
            self.greeting.set_visible(s.is_some());
            if let Some(s) = s {
                self.greeting.set_text(tr(s.greeting));
            }
            let text = sentence(&all);
            self.sentence.set_visible(!text.is_empty());
            self.sentence.set_spans(spans_of(&text));
        }
        let z = a.prefs.borrow().card_size;
        let current = SIZES.iter().enumerate().min_by(|x, y| (x.1 .0 - z).abs().total_cmp(&(y.1 .0 - z).abs())).map(|x| x.0);
        for (i, b) in self.sizes.iter().enumerate() {
            let on = Some(i) == current;
            b.set_style(if on { ButtonStyle::Tonal } else { ButtonStyle::Flat });
            b.set_foreground(if on { Some(theme::accent_shown()) } else { None });
        }
        self.update.paint();
        self.client.paint();
        self.devices.paint();

        // Voyants (Panneau)
        self.render_lights(&all, panel);

        // Barre d'outils
        let has_filters = panel || all.len() > 12;
        self.toolbar.set_visible(has_filters);
        self.search.set_placeholder_text(&if panel {
            tr("Rechercher une salle, un étage, un bâtiment")
        } else {
            tr("Rechercher une pièce")
        });
        let buildings = ix.buildings();
        let several = buildings.len() > 1;
        self.building.set_visible(several);
        if several {
            let mut ids: Vec<Option<i64>> = vec![None];
            let mut names = vec![tr("Tous les bâtiments")];
            for b in &buildings {
                ids.push(Some(b.id));
                names.push(b.name());
            }
            ids.push(Some(NO_BUILDING));
            names.push(tr("Sans bâtiment"));
            if *self.building_ids.borrow() != ids {
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                *self.building_ids.borrow_mut() = ids.clone();
                self.building.set_items(&refs);
                let cur = self.filters.borrow().building;
                self.building.set_current_index(ids.iter().position(|i| *i == cur).or(Some(0)));
            }
        }

        // Barre d'écarts (Panneau)
        self.scale.root.set_visible(panel && !all.is_empty());
        if panel {
            self.scale.set_extent(extent());
            let marks: Vec<(f64, bool)> = all.iter().filter_map(|r| r.delta.map(|d| (d, self.in_range(Some(d))))).collect();
            let visible_count = self.visible(&all).len();
            self.scale.set_marks(marks, visible_count, all.len());
        }

        // Boîtiers non rattachés
        let sees_devices = tree.devices_visible;
        let unattached = ix.unattached_devices();
        self.devices.set_visible(sees_devices && unattached > 0);
        if unattached > 0 {
            self.devices.set_title(&tr1("{0} boîtier(s) non rattaché(s)", unattached));
            if a.session().map(|s| s.admin()).unwrap_or(false) {
                self.devices.set_action(&tr("Les ranger"));
            }
        }

        // Sections
        let visible = self.visible(&all);
        let favorites: Vec<RoomSummary> = visible.iter().filter(|r| r.room.favorite).cloned().collect();
        let groups = groups(&visible, &ix);
        let key = layout_key(panel, &favorites, &groups, all.is_empty());
        if *self.layout_key.borrow() != key {
            *self.layout_key.borrow_mut() = key;
            self.rebuild(&all, &favorites, &groups, several);
        } else {
            // Même disposition : les cartes se mettent à jour sur place.
            let by_id: HashMap<i64, &RoomSummary> = visible.iter().map(|r| (r.room.id, r)).collect();
            for (id, c) in self.cards.borrow().iter() {
                if let Some(r) = by_id.get(id) {
                    c.set_summary((*r).clone());
                }
            }
            // Cartes pas encore construites : les valeurs du jour.
            for step in self.queue.borrow_mut().iter_mut() {
                if let Step::Card(_, _, r) = step {
                    if let Some(n) = by_id.get(&r.room.id) {
                        *r = (*n).clone();
                    }
                }
            }
        }
        self.load_trends(false);
    }

    fn render_lights(&self, all: &[RoomSummary], panel: bool) {
        self.lights.set_visible(panel);
        if !panel {
            return;
        }
        let mut count: HashMap<RoomState, usize> = HashMap::new();
        for r in all {
            *count.entry(r.state).or_default() += 1;
        }
        let mut states = vec![RoomState::TooHot, RoomState::Heating, RoomState::Stable];
        if count.get(&RoomState::Unknown).copied().unwrap_or(0) > 0 {
            states.push(RoomState::Unknown);
        }
        let current = self.filters.borrow().state;
        let same = self.light_buttons.borrow().iter().map(|(s, _)| *s).collect::<Vec<_>>() == states;
        if !same {
            self.lights.clear();
            let mut v = Vec::new();
            for s in &states {
                let b = PushButton::new("");
                b.set_style(ButtonStyle::Tonal);
                b.set_hexpand(true);
                let st = *s;
                b.clicked().connect(move |_| {
                    let pg = crate::pages::dashboard_page();
                    let cur = pg.filters.borrow().state;
                    pg.filters.borrow_mut().state = if cur == Some(st) { None } else { Some(st) };
                    pg.animate_next.set(true);
                    pg.render();
                });
                self.lights.add_widget(&b);
                v.push((*s, b));
            }
            *self.light_buttons.borrow_mut() = v;
        }
        for (s, b) in self.light_buttons.borrow().iter() {
            let n = count.get(s).copied().unwrap_or(0);
            b.set_text(format!("{n}   ●  {}", light_name(*s)));
            b.set_foreground(Some(s.color(theme::dark())));
            b.set_checked(current == Some(*s));
            b.set_style(if current == Some(*s) { ButtonStyle::Accent } else { ButtonStyle::Tonal });
            b.set_enabled(n > 0 || current == Some(*s));
        }
    }

    fn rebuild(&self, all: &[RoomSummary], favorites: &[RoomSummary], groups: &[Group], several: bool) {
        let a = app();
        let panel = self.panel();
        self.content.clear();
        self.cards.borrow_mut().clear();
        self.sections.borrow_mut().clear();
        self.queue.borrow_mut().clear();
        if all.is_empty() {
            let admin = a.session().map(|s| s.admin()).unwrap_or(false);
            let every = a.tree().map(|t| t.all).unwrap_or(true);
            let e = ui::empty_state(
                StandardIcon::Building,
                &if every { tr("Aucune salle pour le moment") } else { tr("Aucune salle ne vous est accessible pour le moment") },
                &if every { String::new() } else { tr("Un administrateur vous donne accès aux bâtiments, étages ou salles à suivre.") },
            );
            if admin {
                let go = ui::button(StandardIcon::Building, &tr("Gérer les bâtiments et salles"), ButtonStyle::Tonal);
                go.set_halign(Align::Center);
                go.clicked().connect(|_| app().goto_top("rooms"));
                e.add_widget(&go);
            }
            self.content.add_widget(&e);
            return;
        }
        if favorites.is_empty() && groups.is_empty() {
            let e = ui::empty_state(StandardIcon::Search, &tr("Rien ne correspond à ta recherche"), "");
            let clear = ui::button(StandardIcon::Close, &tr("Effacer les filtres"), ButtonStyle::Tonal);
            clear.set_halign(Align::Center);
            clear.clicked().connect(|_| {
                let pg = crate::pages::dashboard_page();
                *pg.filters.borrow_mut() = Filters::default();
                pg.search.set_text("");
                pg.building.set_current_index(Some(0));
                pg.scale.reset();
                pg.animate_next.set(true);
                pg.render();
            });
            e.add_widget(&clear);
            self.content.add_widget(&e);
            return;
        }
        if !favorites.is_empty() {
            let flow = self.section("favorites", &tr("Favoris"), Some(StandardIcon::StarFilled), &favorites.len().to_string(), 0, 1);
            for r in favorites {
                self.enqueue("favorites", &flow, r);
            }
        }
        let titled = panel || several || !favorites.is_empty();
        let count = groups.len();
        for (gi, g) in groups.iter().enumerate() {
            let meta = if panel {
                let mut m = a.rooms_word(g.rooms.len());
                if let Some(avg) = g.average {
                    m.push_str(&tr2(", moyenne {0} {1}", format::t(Some(avg)), format::symbol()));
                }
                m
            } else {
                g.rooms.len().to_string()
            };
            let name = if panel || several { g.name.clone() } else { tr("Toutes les pièces") };
            if !titled {
                let flow = self.flow();
                self.content.add_widget(&flow);
                for r in &g.rooms {
                    self.enqueue("", &flow, r);
                }
                continue;
            }
            let arrange = if count > 1 { gi + 1 } else { 0 };
            let body = self.section_box(&g.key, &name, None, &meta, arrange, count);
            let floors_titled = g.floors.len() > 1 || g.floors.iter().any(|f| f.name.is_some());
            for f in &g.floors {
                if floors_titled {
                    let row = HBoxLayout::with_spacing(8);
                    let l = Label::styled(&f.name.clone().unwrap_or_else(|| tr("Sans étage")), TextStyle::Strong);
                    row.add_widget(&l);
                    row.add_widget(&ui::dim(&f.rooms.len().to_string()));
                    row.add_stretch();
                    row.set_margins(Margins { left: 0, top: 6, right: 0, bottom: 0 });
                    body.add_widget(&row);
                }
                let flow = self.flow();
                body.add_widget(&flow);
                for r in &f.rooms {
                    self.enqueue(&g.key, &flow, r);
                }
            }
        }
        // Le premier écran tout de suite, la suite à l'approche du bas.
        self.budget.set(AUTO);
        self.fill(BATCH + BATCH / 2);
    }

    /// Carte à construire plus tard (dans l'ordre de la page).
    fn enqueue(&self, key: &str, flow: &FlowLayout, r: &RoomSummary) {
        let mut sections = self.sections.borrow_mut();
        if let Some(sec) = sections.get_mut(key) {
            if !sec.open.get() {
                sec.pending.push((flow.clone(), r.clone()));
                return;
            }
        }
        self.queue.borrow_mut().push_back(Step::Card(key.to_string(), flow.clone(), r.clone()));
    }

    /// Construit jusqu'à `n` cartes de plus (dans l'ordre), puis demande
    /// leurs courbes.
    fn fill(&self, n: usize) {
        if self.filling.replace(true) {
            return;
        }
        let mut order = self.cards.borrow().len();
        let mut made = 0usize;
        while made < n {
            let step = self.queue.borrow_mut().pop_front();
            let Some(step) = step else { break };
            match step {
                Step::Show(key) => {
                    if let Some(sec) = self.sections.borrow().get(&key) {
                        sec.root.set_visible(true);
                    }
                }
                Step::Card(key, flow, r) => {
                    if let Some(sec) = self.sections.borrow().get(&key) {
                        sec.root.set_visible(true);
                    }
                    self.add_card(&flow, &r, &mut order);
                    made += 1;
                }
            }
        }
        self.filling.set(false);
        self.budget.set(self.budget.get().saturating_sub(made));
        if made > 0 {
            self.load_trends(false);
        }
        if self.queue.borrow().is_empty() {
            self.animate_next.set(false);
        } else if self.budget.get() > 0 {
            // La suite petit à petit, sans bloquer l'affichage.
            if !self.waiting.replace(true) {
                Timer::single_shot(60, || {
                    let p = crate::pages::dashboard_page();
                    p.waiting.set(false);
                    if p.budget.get() > 0 {
                        p.fill(BATCH);
                    }
                });
            }
        }
        // Au-delà, un grand site attend qu'on le demande : des centaines de
        // cartes jamais regardées coûteraient leur mémoire pour rien.
        let left = self.queue.borrow().iter().filter(|s| matches!(s, Step::Card(..))).count();
        self.more.set_visible(left > 0 && self.budget.get() == 0);
        self.more.set_text(&tr1("Afficher la suite ({0} salles)", left));
    }

    fn flow(&self) -> FlowLayout {
        let flow = FlowLayout::new();
        flow.set_spacing(12);
        flow.set_item_width(card_width(self.panel()));
        flow
    }

    /// Section contenant une seule grille.
    fn section(&self, key: &str, title: &str, icon: Option<StandardIcon>, meta: &str, position: usize, count: usize) -> FlowLayout {
        let body = self.section_box(key, title, icon, meta, position, count);
        let flow = self.flow();
        body.add_widget(&flow);
        flow
    }

    /// En-tête « titre  nombre ⌄ » et corps repliable (client Tauri). La
    /// section reste cachée jusqu'à sa première carte.
    fn section_box(&self, key: &str, title: &str, icon: Option<StandardIcon>, meta: &str, position: usize, count: usize) -> VBoxLayout {
        let root = VBoxLayout::new();
        root.set_class("section", true);
        root.set_visible(false);
        let head = HBoxLayout::new();
        head.set_class("section-head", true);
        if let Some(i) = icon {
            let ic = Icon::sized(i, 18);
            ic.set_foreground(Some(if theme::dark() { Color::hex("#e0a93a") } else { Color::hex("#b57a14") }));
            ic.set_valign(Align::Center);
            head.add_widget(&ic);
        }
        head.add_widget(&ui::text(title, "section-name"));
        let m = ui::dim(meta);
        m.set_valign(Align::Center);
        head.add_widget(&m);
        head.add_stretch();
        let folded = app().prefs.borrow().folded.iter().any(|k| k == key);
        let chevron = ui::icon_button(if folded { StandardIcon::ChevronRight } else { StandardIcon::ChevronDown }, &if folded { tr("Déplier") } else { tr("Replier") });
        head.add_widget(&chevron);
        root.add_widget(&head);
        let body = VBoxLayout::new();
        body.set_class("section-body", true);
        body.set_visible(!folded);
        root.add_widget(&body);
        self.content.add_widget(&root);
        let k = key.to_string();
        let open_state = Rc::new(Cell::new(!folded));
        let (b, c, st) = (body.clone(), chevron.clone(), open_state.clone());
        chevron.clicked().connect(move |_| {
            let open = !st.get();
            st.set(open);
            b.set_visible(open);
            c.set_icon(if open { StandardIcon::ChevronDown } else { StandardIcon::ChevronRight });
            c.set_tool_tip(&if open { tr("Replier") } else { tr("Déplier") });
            let a = app();
            {
                let mut p = a.prefs.borrow_mut();
                p.folded.retain(|x| *x != k);
                if !open {
                    p.folded.push(k.clone());
                }
                p.save();
            }
            if open {
                // Les cartes de la section, construites à l'ouverture.
                let pg = crate::pages::dashboard_page();
                let pending = pg.sections.borrow_mut().get_mut(&k).map(|s| std::mem::take(&mut s.pending)).unwrap_or_default();
                let n = pending.len();
                {
                    let mut q = pg.queue.borrow_mut();
                    for (f, r) in pending.into_iter().rev() {
                        q.push_front(Step::Card(k.clone(), f, r));
                    }
                }
                pg.fill(n.min(BATCH * 2));
            }
        });
        let e = head;
        self.sections.borrow_mut().insert(key.to_string(), Section { root: root.clone(), body: body.clone(), pending: Vec::new(), open: open_state });
        if folded {
            self.queue.borrow_mut().push_back(Step::Show(key.to_string()));
        }
        // Réordonner les bâtiments : menu de la section (glisser sous le web).
        if position > 0 {
            let mut items = Vec::new();
            items.push(ui::item("up", &tr("Monter")).with_icon(StandardIcon::ArrowUp));
            items.push(ui::item("down", &tr("Descendre")).with_icon(StandardIcon::ArrowDown));
            if position == 1 {
                items[0] = items[0].clone().disabled();
            }
            if position == count {
                items[1] = items[1].clone().disabled();
            }
            items.push(ui::sep());
            items.push(ui::item("reset", &tr("Ordre alphabétique")));
            e.set_context_menu(Some(ui::menu(items)));
            let k = key.to_string();
            e.on_menu(move |id| crate::pages::dashboard_page().move_section(&k, id));
        }
        body
    }

    fn move_section(&self, key: &str, how: &str) {
        let a = app();
        let all = self.all();
        let Some(tree) = a.tree() else { return };
        let ix = model::Index::new(&tree);
        let visible = self.visible(&all);
        let mut keys: Vec<String> = groups(&visible, &ix).into_iter().map(|g| g.key).collect();
        if how == "reset" {
            a.prefs.borrow_mut().building_order.clear();
        } else {
            let Some(i) = keys.iter().position(|k| k == key) else { return };
            let j = if how == "up" { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < keys.len()) };
            let Some(j) = j else { return };
            keys.swap(i, j);
            let mut p = a.prefs.borrow_mut();
            let rest: Vec<String> = p.building_order.iter().filter(|c| !keys.contains(c)).cloned().collect();
            p.building_order = keys.into_iter().chain(rest).collect();
        }
        a.prefs.borrow().save();
        self.animate_next.set(true);
        self.render_all();
    }

    fn add_card(&self, flow: &FlowLayout, r: &RoomSummary, order: &mut usize) {
        let trend = self.trends.borrow().get(&r.room.id).cloned();
        let card = RoomCard::new(r.clone(), trend, self.panel());
        flow.add_widget(&card.root);
        if self.animate_next.get() && *order < 30 {
            let delay = (*order as u64) * 18;
            Animation::new(&card.root)
                .duration(durations::NORMAL)
                .delay(delay)
                .easing(Easing::Decelerate)
                .opacity(0.0, 1.0)
                .translate((0.0, 14.0), (0.0, 0.0))
                .start();
        }
        *order += 1;
        self.cards.borrow_mut().insert(r.room.id, card);
    }

    fn relayout_cards(&self) {
        // Taille des cartes : largeur des grilles et hauteur des cartes.
        self.render_all();
    }

    /// Courbes des 24 dernières heures (moyennes des salles).
    fn load_trends(&self, force: bool) {
        let now = chrono::Utc::now().timestamp_millis();
        let stale = force || now - self.trends_at.get() >= TREND_VALIDITY;
        let ids: Vec<i64> = self.cards.borrow().keys().copied().collect();
        let wanted: Vec<i64> = ids
            .into_iter()
            .filter(|id| (stale || !self.trends.borrow().contains_key(id)) && !self.trends_asked.borrow().contains(id))
            .collect();
        if wanted.is_empty() {
            return;
        }
        for id in &wanted {
            self.trends_asked.borrow_mut().insert(*id);
        }
        if stale {
            self.trends_at.set(now);
        }
        let end = chrono::Local::now();
        let start = end - chrono::Duration::milliseconds(TREND_PERIOD);
        let ids = wanted.clone();
        request(
            move |a| {
                let mut out: HashMap<String, Vec<ApiPoint>> = HashMap::new();
                for chunk in ids.chunks(MAX_IDS) {
                    let r: HashMap<String, Vec<ApiPoint>> = a.get(
                        "/climate/averages",
                        &[
                            ("ids", chunk.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")),
                            ("start", format::instant(start)),
                            ("end", format::instant(end)),
                            ("points", SPARKLINE_POINTS.to_string()),
                        ],
                    )?;
                    out.extend(r);
                }
                Ok(out)
            },
            move |r| {
                let pg = crate::pages::dashboard_page();
                for id in &wanted {
                    pg.trends_asked.borrow_mut().remove(id);
                }
                match r {
                    Ok(m) => {
                        for id in &wanted {
                            let pts = m.get(&id.to_string()).map(|l| chart::points_of(l)).unwrap_or_default();
                            let v = if pts.len() >= 2 { Some(pts) } else { None };
                            pg.trends.borrow_mut().insert(*id, v.clone());
                            if let Some(c) = pg.cards.borrow().get(id) {
                                c.set_trend(v);
                            }
                        }
                    }
                    Err(_) => {
                        for id in &wanted {
                            pg.trends.borrow_mut().entry(*id).or_insert(None);
                            if let Some(c) = pg.cards.borrow().get(id) {
                                c.set_trend(None);
                            }
                        }
                    }
                }
            },
        );
    }

    fn update_notice(&self) {
        client_banner(&self.client);
        self.server_update_notice();
    }

    fn server_update_notice(&self) {
        let Some(s) = app().session() else { return };
        if !s.admin() {
            self.update.set_visible(false);
            return;
        }
        let up = self.update.clone();
        request(
            |a| a.get::<crate::api::models::UpdatesState>("/updates", &[]),
            move |r| {
                if let Ok(u) = r {
                    if u.update_available {
                        let v = u.latest_feature.as_ref().or(u.latest_patch.as_ref());
                        if let Some(v) = v {
                            let t = if v.title.is_empty() || v.title == v.version { tr1("ThermoBox {0}", &v.version) } else { v.title.clone() };
                            up.set_text(&t);
                        }
                    }
                    up.set_visible(u.update_available);
                }
            },
        );
    }
}

impl Dashboard {
    /// Les panneaux des plugins : à l'affichage, ou quand leur liste change.
    fn fill_plugins(&self, always: bool) {
        let key = crate::plugins::panels_key("dashboard");
        if !always && *self.plugins_key.borrow() == key {
            return;
        }
        *self.plugins_key.borrow_mut() = key;
        crate::plugins::fill_panels(1, "dashboard", serde_json::Value::Null, &self.plugins);
    }
}

impl Page for Dashboard {
    fn show(&self, _arg: Option<i64>) {
        self.shown.set(true);
        // La transition de page suffit : pas d'entrée carte par carte en plus.
        self.animate_next.set(false);
        self.layout_key.borrow_mut().clear();
        self.render();
        self.update_notice();
        self.fill_plugins(true);
    }
    fn refresh(&self) {
        self.render();
        self.fill_plugins(false);
    }
    fn leave(&self) {
        self.shown.set(false);
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(if app().home() { tr("Maison") } else { tr("Aperçu") })
    }
}

// ── Regroupements ───────────────────────────────────────────────────────

struct Floor {
    name: Option<String>,
    key: String,
    rooms: Vec<RoomSummary>,
}

struct Group {
    key: String,
    name: String,
    has_building: bool,
    average: Option<f64>,
    rooms: Vec<RoomSummary>,
    floors: Vec<Floor>,
}

fn groups(visible: &[RoomSummary], ix: &model::Index) -> Vec<Group> {
    let mut by: Vec<(Option<i64>, Vec<RoomSummary>)> = Vec::new();
    for r in visible.iter().filter(|r| !r.room.favorite) {
        let k = r.building.as_ref().map(|b| b.0);
        match by.iter_mut().find(|(x, _)| *x == k) {
            Some((_, v)) => v.push(r.clone()),
            None => by.push((k, vec![r.clone()])),
        }
    }
    let every = ix.tree.all;
    let mut out: Vec<Group> = by
        .into_iter()
        .map(|(id, rooms)| {
            let name = rooms[0].building.as_ref().map(|b| b.1.clone()).unwrap_or_else(|| tr("Sans bâtiment"));
            let average = match id {
                Some(b) if every => ix.get(b).and_then(|n| n.temperature),
                _ => {
                    let (mut s, mut n) = (0.0, 0i64);
                    for r in &rooms {
                        if let (Some(t), d) = (r.room.temperature, r.room.devices) {
                            if d > 0 {
                                s += t * d as f64;
                                n += d;
                            }
                        }
                    }
                    (n > 0).then(|| s / n as f64)
                }
            };
            let floors = by_floor(&rooms);
            Group {
                key: id.map(|i| format!("b{i}")).unwrap_or_else(|| "none".into()),
                name,
                has_building: id.is_some(),
                average,
                rooms,
                floors,
            }
        })
        .collect();
    let order = app().prefs.borrow().building_order.clone();
    out.sort_by(|a, b| {
        let ia = order.iter().position(|k| *k == a.key);
        let ib = order.iter().position(|k| *k == b.key);
        if ia.is_some() || ib.is_some() {
            return ia.unwrap_or(usize::MAX).cmp(&ib.unwrap_or(usize::MAX));
        }
        (!a.has_building).cmp(&!b.has_building).then(format::cmp_names(&a.name, &b.name))
    });
    out
}

fn by_floor(rooms: &[RoomSummary]) -> Vec<Floor> {
    let mut m: Vec<Floor> = Vec::new();
    for r in rooms {
        let key = r.floor.as_ref().map(|f| format!("e{}", f.0)).unwrap_or_else(|| "none".into());
        match m.iter_mut().find(|f| f.key == key) {
            Some(f) => f.rooms.push(r.clone()),
            None => m.push(Floor { name: r.floor.as_ref().map(|f| f.1.clone()), key, rooms: vec![r.clone()] }),
        }
    }
    m.sort_by(|a, b| {
        a.name.is_some().cmp(&b.name.is_some()).then(format::cmp_names(a.name.as_deref().unwrap_or(""), b.name.as_deref().unwrap_or("")))
    });
    m
}

fn layout_key(panel: bool, favorites: &[RoomSummary], groups: &[Group], empty: bool) -> String {
    let mut k = format!("{panel}|{empty}|f:");
    for r in favorites {
        k.push_str(&format!("{},", r.room.id));
    }
    for g in groups {
        k.push_str(&format!("|{}:", g.key));
        for f in &g.floors {
            k.push_str(&format!("{}[", f.key));
            for r in &f.rooms {
                k.push_str(&format!("{},", r.room.id));
            }
            k.push(']');
        }
    }
    k
}

fn extent() -> f64 {
    (2.5 * app().prefs.borrow().tolerance * 10.0).round() / 10.0
}

fn light_name(s: RoomState) -> String {
    match s {
        RoomState::TooHot => tr("Trop chaudes"),
        RoomState::Heating => tr("En chauffe"),
        RoomState::Stable => tr("Stables"),
        RoomState::Unknown => tr("Sans mesure"),
    }
}

fn last_reading(all: &[RoomSummary]) -> Option<String> {
    all.iter()
        .filter_map(|r| r.room.last_measurement.as_deref().and_then(format::parse_str))
        .max()
        .map(format::hhmm)
}

/// La phrase de la Maison : « Il fait bon partout. »
fn sentence(all: &[RoomSummary]) -> String {
    if all.is_empty() {
        return String::new();
    }
    let by = |s: RoomState| all.iter().filter(|r| r.state == s).map(|r| r.room.name()).collect::<Vec<_>>();
    let hot = by(RoomState::TooHot);
    let heating = by(RoomState::Heating);
    let unknown = by(RoomState::Unknown);
    if hot.is_empty() && heating.is_empty() && unknown.is_empty() {
        return if all.len() > 1 { tr("Il fait bon partout.") } else { tr("Il fait bon.") };
    }
    let names = |l: &[String]| -> String {
        if l.len() > 3 {
            return tr1("{0} pièces", l.len());
        }
        let mut s = String::new();
        for (i, n) in l.iter().enumerate() {
            if i > 0 {
                s.push_str(&if i == l.len() - 1 { tr(" et ") } else { ", ".into() });
            }
            s.push('\u{1}');
            s.push_str(n);
            s.push('\u{2}');
        }
        s
    };
    let stable = all.len() - hot.len() - heating.len() - unknown.len();
    let mut out = String::new();
    if stable as f64 >= all.len() as f64 / 2.0 {
        out.push_str(&tr("Il fait bon presque partout. "));
    }
    let mut parts: Vec<String> = Vec::new();
    if !heating.is_empty() {
        parts.push(format!("{}{}", names(&heating), if heating.len() > 1 { tr(" chauffent") } else { tr(" chauffe") }));
    }
    if !hot.is_empty() {
        parts.push(format!("{}{}", tr("il fait un peu chaud dans "), names(&hot)));
    }
    if !unknown.is_empty() {
        parts.push(format!("{}{}", tr("pas de mesure pour "), names(&unknown)));
    }
    let mut body = String::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            body.push_str(&if i == parts.len() - 1 { tr(" et ") } else { ", ".into() });
        }
        body.push_str(p);
    }
    body.push('.');
    let mut c = body.chars();
    let body = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => body,
    };
    out.push_str(&body);
    out
}

fn card_width(panel: bool) -> i32 {
    let z = app().prefs.borrow().card_size;
    ((if panel { 150.0 } else { 250.0 }) * z) as i32
}

fn card_height(panel: bool) -> i32 {
    let z = app().prefs.borrow().card_size;
    ((if panel { 116.0 } else { 180.0 }) * z) as i32
}

// ── Carte d'une salle ───────────────────────────────────────────────────

struct CardData {
    r: RoomSummary,
    /// `None` : en cours ; `Some(None)` : pas de courbe.
    trend: Option<Option<Vec<Pt>>>,
    panel: bool,
    hover: bool,
    pressed: Option<(f64, f64)>,
    long_fired: bool,
    photo: bool,
    generation: u32,
}

pub struct RoomCard {
    root: Overlay,
    canvas: Canvas,
    data: Rc<RefCell<CardData>>,
}

impl RoomCard {
    fn new(r: RoomSummary, trend: Option<Option<Vec<Pt>>>, panel: bool) -> Self {
        let root = Overlay::new();
        let w = card_width(panel);
        let h = card_height(panel);
        root.set_minimum_size(w, h);
        // Photo de la salle derrière toute la carte, sous la couleur (client
        // Tauri : `object-fit: cover`, voile de la couleur de la pièce ; en
        // noir et blanc sur les cases du panneau).
        let photo = r.room.image.map(|v| {
            let img = ImageView::new();
            img.set_minimum_size(w, h);
            img.set_hexpand(true);
            img.set_vexpand(true);
            img.set_corner_radius(8);
            root.add_widget(&img);
            let iv = img.clone();
            ui::room_photo_styled(r.room.id, v, (w * 2) as u32, (h * 2) as u32, panel, move |p| iv.set_rgba(p.0, p.1, p.2.clone()));
            img
        });
        let canvas = Canvas::new();
        canvas.set_cursor(CursorShape::Pointer);
        canvas.set_minimum_size(w, h);
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        root.add_widget(&canvas);
        let data = Rc::new(RefCell::new(CardData {
            r: r.clone(),
            trend,
            panel,
            hover: false,
            pressed: None,
            long_fired: false,
            photo: photo.is_some(),
            generation: 0,
        }));
        let d = data.clone();
        canvas.on_draw(move |w, h| draw_card(&d.borrow(), w, h));
        let name = r.room.name();
        canvas.set_tool_tip(&tr1("Ouvrir {0}", &name));


        // Clic, appui long (aperçu rapide), survol
        let (d, cv) = (data.clone(), canvas.clone());
        let id = r.room.id;
        canvas.pointer().connect(move |e| {
            let mut s = d.borrow_mut();
            match e.phase {
                PointerPhase::Enter => {
                    s.hover = true;
                    drop(s);
                    cv.update();
                }
                PointerPhase::Leave | PointerPhase::Cancel => {
                    s.hover = false;
                    let was = s.pressed.take().is_some();
                    drop(s);
                    if was {
                        press_anim(&cv, false);
                    }
                    cv.update();
                }
                PointerPhase::Down if e.button == MouseButton::Primary || e.button == MouseButton::None => {
                    s.pressed = Some(((e.x as f64), (e.y as f64)));
                    s.long_fired = false;
                    s.generation += 1;
                    let gen = s.generation;
                    drop(s);
                    press_anim(&cv, true);
                    let (d2, cv2) = (d.clone(), cv.clone());
                    Timer::single_shot(480, move || {
                        let mut s = d2.borrow_mut();
                        if s.pressed.is_some() && s.generation == gen {
                            s.long_fired = true;
                            s.pressed = None;
                            drop(s);
                            press_anim(&cv2, false);
                            open_overview(id);
                        }
                    });
                }
                PointerPhase::Move => {
                    if let Some((x0, y0)) = s.pressed {
                        if ((e.x as f64) - x0).hypot((e.y as f64) - y0) > 8.0 {
                            s.pressed = None;
                            drop(s);
                            press_anim(&cv, false);
                        }
                    }
                }
                PointerPhase::Down => {}
                PointerPhase::Up => {
                    let pressed = s.pressed.take();
                    let fired = s.long_fired;
                    let panel = s.panel;
                    let top = 0.0;
                    drop(s);
                    press_anim(&cv, false);
                    if pressed.is_some() && !fired {
                        let w = cv.size().0 as f64;
                        // L'étoile des tuiles (coin haut droit)
                        if !panel && (e.x as f64) > w - 44.0 && (e.y as f64) >= top && (e.y as f64) < top + 44.0 {
                            app().toggle_favorite(id);
                        } else {
                            app().open_room(id);
                        }
                    }
                }
            }
        });

        let fav = r.room.favorite;
        canvas.set_context_menu(Some(card_menu(fav)));
        canvas.on_menu(move |m| match m {
            "open" => app().open_room(id),
            "overview" => open_overview(id),
            "favorite" => app().toggle_favorite(id),
            "copy" => {
                if let Some(t) = app().tree() {
                    if let Some(n) = t.nodes.iter().find(|n| n.id == id) {
                        app().app.set_clipboard_text(&n.name()).or_toast();
                        app().toast(&tr("Nom copié"), Tone::Neutral);
                    }
                }
            }
            _ => {}
        });
        Self { root, canvas, data }
    }

    fn set_summary(&self, r: RoomSummary) {
        let changed = self.data.borrow().r != r;
        if changed {
            let fav_changed = self.data.borrow().r.room.favorite != r.room.favorite;
            let t_changed = self.data.borrow().r.room.temperature != r.room.temperature;
            self.data.borrow_mut().r = r.clone();
            if fav_changed {
                self.canvas.set_context_menu(Some(card_menu(r.room.favorite)));
            }
            self.canvas.update();
            if t_changed {
                // Un chiffre qui change pulse légèrement (tbWatch).
                Animation::new(&self.canvas)
                    .duration(durations::SLOW)
                    .easing(Easing::Standard)
                    .scale((1.03, 1.03), (1.0, 1.0))
                    .start();
            }
        }
    }

    fn set_trend(&self, t: Option<Vec<Pt>>) {
        let first = self.data.borrow().trend.is_none();
        self.data.borrow_mut().trend = Some(t);
        if first {
            // La courbe arrive en fondu.
            let cv = self.canvas.clone();
            Animation::value(0.0, 1.0, move |_| cv.update()).duration(durations::FAST).start();
        }
        self.canvas.update();
    }
}

fn card_menu(fav: bool) -> MenuModel {
    ui::menu(vec![
        ui::item("open", &tr("Ouvrir")).with_icon(StandardIcon::External),
        ui::item("overview", &tr("Aperçu rapide")).with_icon(StandardIcon::Eye),
        ui::sep(),
        ui::item("favorite", &if fav { tr("Retirer des favoris") } else { tr("Ajouter aux favoris") })
            .with_icon(if fav { StandardIcon::Star } else { StandardIcon::StarFilled }),
        ui::sep(),
        ui::item("copy", &tr("Copier le nom")).with_icon(StandardIcon::Copy),
    ])
}

fn press_anim(cv: &Canvas, down: bool) {
    let (from, to) = if down { (1.0, 0.97) } else { (0.97, 1.0) };
    cv.set_transform_origin(0.5, 0.5);
    Animation::new(cv).duration(if down { 120 } else { durations::FAST }).easing(Easing::Standard).scale((from, from), (to, to)).start();
}

fn base(dark: bool) -> Color {
    if dark {
        Color::hex("#2a2d2c")
    } else {
        Color::hex("#ffffff")
    }
}

fn draw_card(s: &CardData, w: f64, h: f64) -> Drawing {
    let dark = theme::dark();
    let a = app();
    let tol = a.prefs.borrow().tolerance;
    let by_delta = a.prefs.borrow().home_colors == "delta";
    let z = a.prefs.borrow().card_size;
    let r = &s.r;
    let mut d = Drawing::new();
    let rect = Rect::new(0.5, 0.5, w - 1.0, h - 1.0);
    let radius = 12.0;
    let photo_h = 0.0;
    let name = r.room.name();
    let temp = format::t(r.room.temperature);
    if s.panel {
        let c = delta_color(r.delta, dark, tol);
        let mut bg = c.background;
        if s.hover {
            bg = bg.mix(if dark { Color::hex("#ffffff") } else { Color::hex("#000000") }, 0.05);
        }
        if s.photo {
            d.fill(Path::rounded_rect(rect, radius), bg.with_alpha(204));
        } else {
            d.fill(Path::rounded_rect(rect, radius), bg);
        }
        let pad = 10.0 * z;
        let top = photo_h + pad;
        d.text_weighted(pad, top, name.as_str(), 13.0 * z, FontWeight::Semibold, c.text, TextAlign::Start, TextBaseline::Top);
        if r.room.favorite {
            d.text(w - pad, top, "★", 12.0 * z, c.text, TextAlign::End, TextBaseline::Top);
        }
        // Courbe
        let curve = Rect::new(pad, top + 20.0 * z, w - 2.0 * pad, (h - top - 20.0 * z - 34.0 * z).max(8.0));
        match &s.trend {
            Some(Some(pts)) => chart::sparkline(&mut d, curve, &chart::thin(pts, 48), c.soft, false, 1.6),
            Some(None) => {}
            None => waiting_curve(&mut d, curve, c.soft),
        }
        // Bas : température et écart
        let delta_text = match r.delta {
            None if r.room.temperature.is_none() => tr("pas de mesure"),
            None => tr("sans consigne"),
            Some(e) if e.abs() < 0.05 => tr("à la consigne"),
            Some(e) => format::delta(Some(e)),
        };
        d.text_weighted(pad, h - pad, format!("{temp}°"), 24.0 * z, FontWeight::Semibold, c.text, TextAlign::Start, TextBaseline::Bottom);
        d.text(w - pad, h - pad - 3.0, delta_text, 11.0 * z, c.text, TextAlign::End, TextBaseline::Bottom);
    } else {
        // Tuile du client Tauri : fond pastel de la couleur de la pièce,
        // nom, grand chiffre fin, état en bas et courbe des 24 h en fond.
        let col = room_color(r.room.temperature, r.room.setpoint_value(), by_delta, tol);
        let mut bg = tint_soft(col, base(dark), dark);
        if s.hover {
            bg = bg.mix(col, 0.08);
        }
        let strong = tint_strong(col, dark);
        let ink = if dark { Color::hex("#eef2f0") } else { Color::hex("#1b1b1b") };
        let radius = 8.0;
        if s.photo {
            // Voile : 38 % en haut, 80 % au milieu, 94 % en bas.
            let paint = Paint::Linear {
                from: nativeui::Point::new(0.0, 0.0),
                to: nativeui::Point::new(0.0, h),
                stops: vec![(0.0, bg.with_alpha(97)), (0.5, bg.with_alpha(204)), (1.0, bg.with_alpha(240))],
            };
            d.fill_paint(Path::rounded_rect(rect, radius), paint);
        } else {
            d.fill(Path::rounded_rect(rect, radius), bg);
        }
        let pad = 18.0 * z;
        let top = photo_h + 30.0 * z;
        // Courbe d'abord : le texte passe dessus.
        let curve_h = 46.0 * z;
        let curve = Rect::new(0.0, h - curve_h, w, curve_h - 1.0);
        d.push_clip(Rect::new(0.0, 0.0, w, h));
        match &s.trend {
            Some(Some(pts)) => chart::sparkline(&mut d, curve, &chart::thin(pts, 48), strong.with_alpha(150), true, 1.4),
            Some(None) => {}
            None => waiting_curve(&mut d, Rect::new(pad, curve.y, w - 2.0 * pad, curve.height), strong.with_alpha(70)),
        }
        d.pop_clip();
        // Étoile
        let star = if r.room.favorite { "★" } else { "☆" };
        let gold = if dark { Color::hex("#e0a93a") } else { Color::hex("#b57a14") };
        d.text(w - pad, photo_h + 16.0 * z, star, 15.0 * z, if r.room.favorite { gold } else { ink.with_alpha(110) }, TextAlign::End, TextBaseline::Top);
        d.text(pad, top, name.as_str(), 16.0 * z, ink, TextAlign::Start, TextBaseline::Top);
        let fig = 52.0 * z;
        let fy = top + 28.0 * z;
        d.text(pad, fy, temp.as_str(), fig, ink, TextAlign::Start, TextBaseline::Top);
        // Le degré, petit et haut, après le chiffre.
        let tw = digits_width(&temp, fig);
        d.text(pad + tw + 2.0 * z, fy + 6.0 * z, "°", 20.0 * z, ink, TextAlign::Start, TextBaseline::Top);
        let state = match r.state {
            RoomState::Stable => tr("Confortable"),
            RoomState::Heating => tr("Chauffe"),
            RoomState::TooHot => tr("Un peu chaud"),
            RoomState::Unknown => tr("Pas de mesure"),
        };
        let mut line = state;
        if let Some(sp) = r.room.setpoint_value() {
            line.push_str(&format!(" · {}°", format::t(Some(sp))));
        }
        let (weight, tone) = if r.state == RoomState::Stable { (FontWeight::Regular, ink.with_alpha(170)) } else { (FontWeight::Semibold, strong) };
        d.text_weighted(pad, h - 16.0 * z, line, 13.0 * z, weight, tone, TextAlign::Start, TextBaseline::Bottom);
    }
    d
}

/// Phrase de la Maison : les noms (entre \u{1} et \u{2}) en gras.
fn spans_of(text: &str) -> Vec<TextSpan> {
    let mut out = Vec::new();
    let mut bold = false;
    let mut cur = String::new();
    for c in text.chars() {
        if c == '\u{1}' || c == '\u{2}' {
            if !cur.is_empty() {
                out.push(TextSpan { text: std::mem::take(&mut cur), bold, ..TextSpan::default() });
            }
            bold = c == '\u{1}';
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(TextSpan { text: cur, bold, ..TextSpan::default() });
    }
    out
}

/// Largeur approchée d'un nombre (chiffres tabulaires de Segoe UI, SF,
/// Cantarell : environ 0,55 em ; virgule, point et signe plus étroits).
fn digits_width(t: &str, size: f64) -> f64 {
    // Sous Linux, les chiffres d'Inter et d'Adwaita Sans sont plus larges
    let wide = if cfg!(target_os = "linux") { 1.26 } else { 1.0 };
    t.chars()
        .map(|c| match c {
            '0'..='9' => 0.5,
            ',' | '.' => 0.2,
            '-' | '\u{2212}' => 0.4,
            _ => 0.5,
        })
        .sum::<f64>()
        * wide
        * size
}

/// La courbe arrive : une ligne pâle en attendant.
fn waiting_curve(d: &mut Drawing, r: Rect, c: Color) {
    let pts: Vec<nativeui::Point> = [0.0, 0.34, 0.68, 1.0]
        .iter()
        .zip([0.65, 0.55, 0.7, 0.45])
        .map(|(x, y)| nativeui::Point::new(r.x + x * r.width, r.y + y * r.height))
        .collect();
    d.stroke(Path::smooth(&pts), Stroke::new(1.5, c.with_alpha(60)));
}

// ── Aperçu rapide ───────────────────────────────────────────────────────

pub fn open_overview(id: i64) {
    let a = app();
    let Some(tree) = a.tree() else { return };
    let Some(r) = model::summaries(&tree).into_iter().find(|r| r.room.id == id) else { return };
    let dark = theme::dark();
    let d = Dialog::new(&a.win, &r.room.name());
    d.set_width(720);
    let v = VBoxLayout::with_spacing(14);

    let head = HBoxLayout::with_spacing(10);
    let state = Badge::new(&r.state.label(), r.state.tone());
    head.add_widget(&state);
    if !r.path.is_empty() {
        head.add_widget(&ui::dim(&r.path));
    }
    head.add_stretch();
    v.add_widget(&head);

    let figures = GridLayout::new();
    figures.set_homogeneous(true);
    figures.set_horizontal_spacing(12);
    let fig = |col: i32, title: &str, value: String| {
        let b = VBoxLayout::with_spacing(2);
        b.add_widget(&ui::dim(title));
        b.add_widget(&Label::styled(&value, TextStyle::Title));
        figures.add_widget(&b, 0, col);
    };
    fig(0, &tr("Maintenant"), format::with_symbol(r.room.temperature));
    fig(1, &tr("Objectif"), r.room.setpoint_value().map(|s| format::with_symbol(Some(s))).unwrap_or_else(|| "—".into()));
    fig(2, &tr("Écart"), r.delta.map(|x| format::delta(Some(x))).unwrap_or_else(|| "—".into()));
    let hour = Label::styled("—", TextStyle::Title);
    let hb = VBoxLayout::with_spacing(2);
    hb.add_widget(&ui::dim(&tr("Sur une heure")));
    hb.add_widget(&hour);
    figures.add_widget(&hb, 0, 3);
    v.add_widget(&figures);

    let chart = chart::LineChart::new(220);
    chart.set_empty_text(&tr("Chargement des 24 dernières heures…"));
    v.add_widget(&chart);

    let day = GridLayout::new();
    day.set_homogeneous(true);
    day.set_horizontal_spacing(12);
    let mk = |col: i32, title: &str| {
        let b = VBoxLayout::with_spacing(2);
        b.add_widget(&ui::dim(title));
        let l = Label::styled("—", TextStyle::Strong);
        b.add_widget(&l);
        day.add_widget(&b, 0, col);
        l
    };
    let lo = mk(0, &tr("Plus bas (24 h)"));
    let hi = mk(1, &tr("Plus haut (24 h)"));
    let avg = mk(2, &tr("Moyenne (24 h)"));
    let target = mk(3, &tr("À l'objectif"));
    v.add_widget(&day);

    let mut foot = format!("{} {}", r.room.devices, if r.room.devices > 1 { tr("boîtiers") } else { tr("boîtier") });
    if let Some(lm) = r.room.last_measurement.as_deref().and_then(format::parse_str) {
        foot.push_str(&tr1(" · dernière mesure {0}", format::ddmm_at_hhmm(Some(lm))));
    }
    v.add_widget(&ui::dim(&foot));

    d.set_content(&v);
    d.add_button("open", &tr("Ouvrir"), ButtonRole::Default);
    d.add_button(
        "favorite",
        &if r.room.favorite { tr("Retirer des favoris") } else { tr("Ajouter aux favoris") },
        ButtonRole::Normal,
    );
    d.add_button("close", &tr("Fermer"), ButtonRole::Cancel);
    let dd = d.clone();
    d.response().connect(move |b| {
        dd.close();
        match b.as_str() {
            "open" => app().open_room(id),
            "favorite" => app().toggle_favorite(id),
            _ => {}
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();

    let end = chrono::Local::now();
    let start = end - chrono::Duration::hours(24);
    let sp = r.room.setpoint_value();
    let (s0, s1) = (start.timestamp_millis(), end.timestamp_millis());
    call(
        move |a| {
            a.get::<HashMap<String, Vec<ApiPoint>>>(
                "/climate/averages",
                &[
                    ("ids", id.to_string()),
                    ("start", format::instant(start)),
                    ("end", format::instant(end)),
                    ("points", "400".into()),
                ],
            )
        },
        move |m| {
            let pts = m.get(&id.to_string()).map(|l| chart::points_of(l)).unwrap_or_default();
            chart.set_empty_text(&tr("Pas de mesure ces dernières 24 heures."));
            let mut series = vec![chart::Series { area: true, ..chart::Series::line(&tr("Température"), theme::accent_shown(), pts.clone()) }];
            if let Some(sp) = sp {
                series.push(chart::setpoint_series(vec![(s0, sp)], dark).with_name(&tr("Objectif")));
            }
            chart.set_range(Some((s0, s1)));
            chart.set_series(if pts.is_empty() { Vec::new() } else { series });
            if let Some(st) = chart::stats(&pts) {
                lo.set_text(format::with_symbol(Some(st.min)));
                hi.set_text(format::with_symbol(Some(st.max)));
                avg.set_text(format::with_symbol(Some(st.average)));
            }
            if let Some(t) = chart::in_target(&pts, sp) {
                target.set_text(tr1("{0} du temps", format!("{} %", (t * 100.0).round())));
            }
            if let Some(v) = chart::variation(&pts) {
                hour.set_text(format::delta(Some(v)));
            }
        },
    );
}

// ── Barre des écarts ────────────────────────────────────────────────────

struct ScaleState {
    extent: f64,
    bottom: Option<f64>,
    top: Option<f64>,
    marks: Vec<(f64, bool)>,
    drag: Option<bool>,
}

pub struct Scale {
    root: Any,
    canvas: Canvas,
    text: Label,
    pub show_all: PushButton,
    pub tolerance: Slider,
    tol_text: Label,
    state: Rc<RefCell<ScaleState>>,
    pub changed: Signal<()>,
}

const SCALE_PAD: f64 = 12.0;

impl Scale {
    fn new() -> Self {
        let (card, v) = ui::panel("");
        let canvas = Canvas::new();
        canvas.set_cursor(CursorShape::Default);
        canvas.set_minimum_size(300, 64);
        canvas.set_hexpand(true);
        v.add_widget(&canvas);
        let tools = HBoxLayout::with_spacing(12);
        let text = ui::dim(&tr("Glisse les poignées de la barre pour ne garder que certains écarts."));
        text.set_hexpand(true);
        tools.add_widget(&text);
        let show_all = PushButton::new(&tr("Tout afficher"));
        show_all.set_style(ButtonStyle::Flat);
        show_all.set_visible(false);
        tools.add_widget(&show_all);
        tools.add_widget(&Label::new(&tr("Tolérance")));
        let tolerance = Slider::new(0.5, 3.0, 0.5);
        tolerance.set_fixed_width(140);
        tolerance.set_tool_tip(&tr("Tolérance : écart qui colore une salle à moitié"));
        tools.add_widget(&tolerance);
        let tol_text = Label::styled("", TextStyle::Body);
        tools.add_widget(&tol_text);
        v.add_widget(&tools);
        let state = Rc::new(RefCell::new(ScaleState { extent: 2.5, bottom: None, top: None, marks: Vec::new(), drag: None }));
        let st = state.clone();
        canvas.on_draw(move |w, h| draw_scale(&st.borrow(), w, h));
        let changed = Signal::new();
        let (st, cv, ch) = (state.clone(), canvas.clone(), changed.clone());
        canvas.pointer().connect(move |e| {
            let w = cv.size().0 as f64;
            let mut s = st.borrow_mut();
            let e_ext = s.extent;
            let value = |x: f64| -> f64 {
                let t = ((x - SCALE_PAD) / (w - 2.0 * SCALE_PAD).max(1.0)).clamp(0.0, 1.0);
                ((-e_ext + t * 2.0 * e_ext) * 10.0).round() / 10.0
            };
            match e.phase {
                PointerPhase::Down if e.button == MouseButton::Primary || e.button == MouseButton::None => {
                    let v = value(e.x as f64);
                    let lo = s.bottom.unwrap_or(-e_ext);
                    let hi = s.top.unwrap_or(e_ext);
                    s.drag = Some((v - lo).abs() <= (v - hi).abs());
                }
                PointerPhase::Move if s.drag.is_some() => {}
                PointerPhase::Up | PointerPhase::Cancel => {
                    s.drag = None;
                    return;
                }
                _ => return,
            }
            let v = value(e.x as f64);
            let lower = s.drag == Some(true);
            if lower {
                s.bottom = if v <= -e_ext { None } else { Some(v.min(s.top.unwrap_or(e_ext))) };
            } else {
                s.top = if v >= e_ext { None } else { Some(v.max(s.bottom.unwrap_or(-e_ext))) };
            }
            drop(s);
            cv.update();
            ch.emit(&());
        });
        Self { root: card, canvas, text, show_all, tolerance, tol_text, state, changed }
    }

    fn bounds(&self) -> (Option<f64>, Option<f64>) {
        let s = self.state.borrow();
        (s.bottom, s.top)
    }

    fn reset(&self) {
        let mut s = self.state.borrow_mut();
        s.bottom = None;
        s.top = None;
        drop(s);
        self.canvas.update();
    }

    fn set_extent(&self, e: f64) {
        let mut s = self.state.borrow_mut();
        s.extent = e;
        if s.bottom.map(|b| b <= -e).unwrap_or(false) {
            s.bottom = None;
        }
        if s.top.map(|t| t >= e).unwrap_or(false) {
            s.top = None;
        }
        drop(s);
        let tol = app().prefs.borrow().tolerance;
        self.tolerance.set_value(tol);
        self.tol_text.set_text(format!("±{}", format::delta(Some(tol)).trim_start_matches(['+', '-', '−'])));
        self.canvas.update();
    }

    fn set_marks(&self, marks: Vec<(f64, bool)>, visible: usize, all: usize) {
        let (b, t) = self.bounds();
        self.state.borrow_mut().marks = marks;
        let active = b.is_some() || t.is_some();
        self.show_all.set_visible(active);
        if active {
            let range = match (b, t) {
                (None, Some(h)) => tr1("{0} et moins", format::delta(Some(h))),
                (Some(l), None) => tr1("{0} et plus", format::delta(Some(l))),
                (Some(l), Some(h)) => tr2("De {0} à {1}", format::delta(Some(l)), format::delta(Some(h))),
                _ => String::new(),
            };
            let word = if visible > 1 { tr("salles") } else { tr("salle") };
            self.text.set_text(format!("{range} · {visible} {word} {}", tr1("sur {0}", all)));
        } else {
            self.text.set_text(tr("Glisse les poignées de la barre pour ne garder que certains écarts."));
        }
        self.canvas.update();
    }
}

fn draw_scale(s: &ScaleState, w: f64, h: f64) -> Drawing {
    let dark = theme::dark();
    let tol = app().prefs.borrow().tolerance;
    let mut d = Drawing::new();
    let bar = Rect::new(SCALE_PAD, 10.0, w - 2.0 * SCALE_PAD, 14.0);
    let x_of = |v: f64| bar.x + (v + s.extent) / (2.0 * s.extent) * bar.width;
    // Dégradé : trop froid → consigne → trop chaud
    let stops: Vec<(f32, Color)> = (0..=8)
        .map(|i| {
            let t = i as f64 / 8.0;
            let v = -s.extent + t * 2.0 * s.extent;
            (t as f32, delta_color(Some(v), dark, tol).background)
        })
        .collect();
    d.fill_paint(
        Path::rounded_rect(bar, 7.0),
        Paint::Linear { from: nativeui::Point::new(bar.x, 0.0), to: nativeui::Point::new(bar.x + bar.width, 0.0), stops },
    );
    let veil = if dark { Color::hex("#1c1c1c").with_alpha(190) } else { Color::hex("#ffffff").with_alpha(190) };
    let lo = s.bottom.unwrap_or(-s.extent);
    let hi = s.top.unwrap_or(s.extent);
    if s.bottom.is_some() {
        d.fill(Path::rect(Rect::new(bar.x, bar.y, x_of(lo) - bar.x, bar.height)), veil);
    }
    if s.top.is_some() {
        d.fill(Path::rect(Rect::new(x_of(hi), bar.y, bar.x + bar.width - x_of(hi), bar.height)), veil);
    }
    let ink = chart::ink(dark);
    for (v, inside) in &s.marks {
        let x = x_of(v.clamp(-s.extent, s.extent));
        let mut p = Path::new();
        p.move_to(x, bar.y - 3.0).line_to(x, bar.y + bar.height + 3.0);
        d.stroke(p, Stroke::new(2.0, ink.with_alpha(if *inside { 170 } else { 50 })));
    }
    for v in [lo, hi] {
        let x = x_of(v);
        d.fill_and_stroke(
            Path::circle(x, bar.y + bar.height / 2.0, 9.0),
            if dark { Color::hex("#f2f2f2") } else { Color::hex("#ffffff") },
            Stroke::new(1.5, ink.with_alpha(120)),
        );
    }
    let sub = chart::subtle(dark);
    let y = bar.y + bar.height + 12.0;
    d.text(bar.x, y, format!("{} {}", tr("Trop froid"), format::delta(Some(-s.extent))), 11.0, sub, TextAlign::Start, TextBaseline::Top);
    d.text(bar.x + bar.width / 2.0, y, tr("À la consigne"), 11.0, sub, TextAlign::Center, TextBaseline::Top);
    d.text(bar.x + bar.width, y, format!("{} {}", format::delta(Some(s.extent)), tr("Trop chaud")), 11.0, sub, TextAlign::End, TextBaseline::Top);
    let _ = h;
    let _ = STATE_ORDER;
    d
}

/// Bandeau de la nouvelle version du client (comme l'aperçu du client Tauri).
fn client_banner(b: &ui::Banner) {
    use crate::update::Phase;
    let Some(f) = crate::update::banner() else {
        b.set_visible(false);
        return;
    };
    b.set_title(&tr1("ThermoBox {0} est disponible", &f.version.tag));
    let busy = crate::update::busy();
    match crate::update::phase() {
        Phase::Downloading(Some(p)) => b.set_text(&tr1("Téléchargement… {0} %", (p * 100.0).round() as i32)),
        Phase::Downloading(None) => b.set_text(&tr("Téléchargement…")),
        Phase::Installing => b.set_text(&tr("Installation : ThermoBox va redémarrer.")),
        _ => b.set_text(&crate::update::error().unwrap_or_else(|| tr("Elle s'installe en quelques secondes, puis l'application redémarre."))),
    }
    b.set_action(&if busy { String::new() } else { tr("Installer et redémarrer") });
    b.set_dismiss(&if busy { String::new() } else { tr("Plus tard") });
    b.set_visible(true);
}
