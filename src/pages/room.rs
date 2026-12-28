//! Une salle, un étage, un bâtiment ou un boîtier — `pages/room/`.
//!
//! Maison : le cadran (thermostat) qu'on tourne pour régler l'objectif.
//! Panneau : la lecture (mesurée / consigne) et un sélecteur à pas.
//! Puis la photo, les boîtiers ou les salles contenues, l'historique sur
//! 24 h / 7 j / 30 j / une période choisie, et les consignes de la période.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::{Local, TimeZone};
use nativeui::prelude::*;

use crate::api::models::{DetailElement, History, Node, RoomKind, SetpointSending};
use crate::app::OrToast;
use crate::app::{app, call, request, Any, Page};
use crate::chart::{self, Pt};
use crate::colors::{room_color, tint_strong, RoomState};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::theme;
use crate::ui;

mod device_view;

const MAX_PHOTO: u64 = 10 * 1024 * 1024;
const PAGE: usize = 10;
/// Courbes dessinées au plus (salles d'un bâtiment, boîtiers d'une salle).
const MAX_CURVES: usize = 12;
/// Tuiles et puces affichées au plus (salles, boîtiers, contenu).
const TILES: usize = 48;

pub struct RoomPage {
    root: ScrollArea,
    _view: View,
    body: VBoxLayout,
    /// Les panneaux des plugins, sous la salle.
    plugins: VBoxLayout,
    plugins_key: RefCell<String>,
    id: Cell<Option<i64>>,
    detail: RefCell<Option<DetailElement>>,
    hours: Cell<i64>,
    range: Cell<Option<(i64, i64)>>,
    setpoints: RefCell<Vec<Pt>>,
    page: Cell<usize>,
    new_setpoint: Cell<Option<f64>>,
    force: Cell<bool>,
    // Parties vivantes de la page
    chart: RefCell<Option<chart::LineChart>>,
    table: RefCell<Option<(GridLayout, Label, PushButton, PushButton)>>,
    dial: RefCell<Option<Dial>>,
    apply: RefCell<Option<PushButton>>,
    apply_shown: Cell<bool>,
    generation: Cell<u32>,
    /// Page d'un boîtier : chiffres de la période (valeur, note, carte).
    device_cells: RefCell<Vec<(Label, Label, Any)>>,
}

thread_local! {
    static PAGE_REF: RefCell<Option<Rc<RoomPage>>> = const { RefCell::new(None) };
}

fn page() -> Rc<RoomPage> {
    PAGE_REF.with(|p| p.borrow().clone().unwrap())
}

pub fn build() {
    let view = crate::views::view(nativeui::include_ui!("ui/views/room.nuiv"));
    let root: ScrollArea = view.get("root");
    let body: VBoxLayout = view.get("body");
    let plugins: VBoxLayout = view.get("plugins");
    let me = Rc::new(RoomPage {
        root,
        plugins,
        plugins_key: RefCell::new(String::new()),
        _view: view,
        body,
        id: Cell::new(None),
        detail: RefCell::new(None),
        hours: Cell::new(24),
        range: Cell::new(None),
        setpoints: RefCell::new(Vec::new()),
        page: Cell::new(0),
        new_setpoint: Cell::new(None),
        force: Cell::new(false),
        chart: RefCell::new(None),
        table: RefCell::new(None),
        dial: RefCell::new(None),
        apply: RefCell::new(None),
        apply_shown: Cell::new(false),
        generation: Cell::new(0),
        device_cells: RefCell::new(Vec::new()),
    });
    PAGE_REF.with(|p| *p.borrow_mut() = Some(me.clone()));
    app().register("room", &tr("Salle"), &me.root, me.clone());
}

impl Page for RoomPage {
    fn show(&self, arg: Option<i64>) {
        let Some(id) = arg else { return };
        let same = self.id.get() == Some(id);
        self.id.set(Some(id));
        if !same {
            *self.detail.borrow_mut() = None;
            self.new_setpoint.set(None);
            self.force.set(false);
            self.hours.set(24);
            self.range.set(None);
            self.page.set(0);
            self.body.clear();
            // En attendant : le nom connu par l'arbre, puis le détail.
            let name = app().tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).map(|n| n.name())).unwrap_or_default();
            self.body.add_widget(&Label::styled(&name, TextStyle::LargeTitle));
            self.body.add_widget(&ui::loading(&tr("Chargement…")));
        }
        self.load(id, !same);
        if !same {
            self.fill_plugins(true);
        }
    }
    fn refresh(&self) {
        // L'arbre a été rechargé (30 s) : les valeurs de la salle aussi.
        if let Some(id) = self.id.get() {
            self.load(id, false);
        }
        self.fill_plugins(false);
    }
    fn title(&self, arg: Option<i64>) -> Option<String> {
        let t = app().tree()?;
        t.nodes.iter().find(|n| Some(n.id) == arg).map(|n| n.name())
    }
}

impl RoomPage {
    /// Les panneaux des plugins (`ui.panel`, slot « room ») avec la salle : quand
    /// elle change, ou quand leur liste change.
    fn fill_plugins(&self, always: bool) {
        let key = crate::plugins::panels_key("room");
        if !always && *self.plugins_key.borrow() == key {
            return;
        }
        *self.plugins_key.borrow_mut() = key;
        let Some(id) = self.id.get() else { return };
        let node = app().tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).cloned());
        let (name, kind) = node.map(|n| (n.name(), format!("{:?}", n.kind).to_lowercase())).unwrap_or_default();
        crate::plugins::fill_panels(2, "room", serde_json::json!({ "id": id, "name": name, "kind": kind }), &self.plugins);
    }

    fn load(&self, id: i64, full: bool) {
        let gen = self.generation.get() + 1;
        self.generation.set(gen);
        request(
            move |a| a.get::<DetailElement>(&format!("/hierarchy/elements/{id}"), &[]),
            move |r| {
                let p = page();
                if p.generation.get() != gen || p.id.get() != Some(id) {
                    return;
                }
                match r {
                    Ok(d) => {
                        let changed = p.detail.borrow().as_ref() != Some(&d);
                        *p.detail.borrow_mut() = Some(d);
                        if full || changed {
                            p.render();
                            p.load_history();
                        }
                    }
                    Err(e) if e.is(404) || e.is(403) => p.render_missing(),
                    Err(e) => app().error(&e),
                }
            },
        );
    }

    fn render_missing(&self) {
        self.body.clear();
        let e = ui::empty_state(StandardIcon::Help, &tr("Élément introuvable"), &tr("Cet élément n'existe pas ou a été supprimé."));
        let b = ui::button(StandardIcon::Back, &tr("Retour aux bâtiments et salles"), ButtonStyle::Tonal);
        b.set_halign(Align::Center);
        b.clicked().connect(|_| app().goto_top("rooms"));
        e.add_widget(&b);
        self.body.add_widget(&e);
    }

    fn render(&self) {
        let a = app();
        let Some(d) = self.detail.borrow().clone() else { return };
        let e = d.element.clone();
        let s = a.session();
        let admin = s.as_ref().map(|s| s.admin()).unwrap_or(false);
        let can_set = s.as_ref().map(|s| s.manager()).unwrap_or(false);
        let sees_devices = a.tree().map(|t| t.devices_visible).unwrap_or(admin);
        let device = e.kind == RoomKind::Device;
        if device {
            self.render_device(&d);
            return;
        }
        let container = matches!(e.kind, RoomKind::Building | RoomKind::Floor);
        let panel = !a.home();
        let dark = theme::dark();
        a.set_page_name(&e.name());
        self.body.clear();
        *self.chart.borrow_mut() = None;
        *self.dial.borrow_mut() = None;
        *self.apply.borrow_mut() = None;
        self.apply_shown.set(false);

        // En-tête : chemin, nom, favori, lien vers l'arbre
        let head = HBoxLayout::with_spacing(12);
        // Retour dans la page, à gauche du titre (client Tauri).
        if a.can_go_back() {
            let back = ui::icon_button(StandardIcon::Back, &tr("Retour"));
            back.set_style(ButtonStyle::Flat);
            back.set_valign(Align::Center);
            back.clicked().connect(|_| app().back());
            head.add_widget(&back);
        }
        let titles = VBoxLayout::with_spacing(2);
        let crumbs = HBoxLayout::with_spacing(6);
        let kind = Badge::new(&e.kind.label(), Tone::Neutral);
        kind.set_valign(Align::Center);
        crumbs.add_widget(&kind);
        for anc in &d.ancestors {
            let sep = Icon::sized(StandardIcon::ChevronRight, 12);
            sep.set_tone(Tone::Dim);
            crumbs.add_widget(&sep);
            let name = anc.name.clone().unwrap_or_default();
            if anc.accessible {
                let b = PushButton::new(&name);
                b.set_style(ButtonStyle::Flat);
                b.set_foreground(Some(if dark { Color::hex("#c5c5c5") } else { Color::hex("#5d5d5d") }));
                let id = anc.id;
                b.clicked().connect(move |_| app().open_room(id));
                crumbs.add_widget(&b);
            } else {
                crumbs.add_widget(&ui::dim(&name));
            }
        }
        titles.add_widget(&crumbs);
        titles.add_widget(&Label::styled(&e.name(), TextStyle::LargeTitle));
        titles.set_hexpand(true);
        head.add_widget(&titles);
        if e.kind == RoomKind::Room {
            let fav = ui::icon_button(
                if e.favorite { StandardIcon::StarFilled } else { StandardIcon::Star },
                &if e.favorite { tr("Retirer des favoris") } else { tr("Ajouter aux favoris") },
            );
            fav.set_valign(Align::Center);
            if e.favorite {
                fav.set_foreground(Some(theme::accent_shown()));
            }
            let id = e.id;
            fav.clicked().connect(move |_| {
                app().toggle_favorite(id);
                let p = page();
                if let Some(d) = p.detail.borrow_mut().as_mut() {
                    d.element.favorite = !d.element.favorite;
                }
                p.render();
                p.load_history();
            });
            head.add_widget(&fav);
        }
        let tree = ui::button(StandardIcon::Building, &if panel { tr("Bâtiments et salles") } else { tr("Toutes les pièces") }, ButtonStyle::Standard);
        tree.set_valign(Align::Center);
        tree.clicked().connect(|_| app().goto_top("rooms"));
        head.add_widget(&tree);
        self.body.add_widget(&head);

        // Contient
        if !d.children.is_empty() {
            let chips = FlowLayout::new();
            chips.set_spacing(6);
            chips.add_widget(&ui::dim(&tr("Contient")));
            for c in d.children.iter().take(TILES) {
                let b = PushButton::with_icon(c.kind.icon(), &c.name.clone().unwrap_or_default());
                b.set_style(ButtonStyle::Tonal);
                b.set_enabled(c.accessible);
                let id = c.id;
                b.clicked().connect(move |_| app().open_room(id));
                chips.add_widget(&b);
            }
            if d.children.len() > TILES {
                chips.add_widget(&ui::dim(&tr1("et {0} de plus", d.children.len() - TILES)));
            }
            self.body.add_widget(&chips);
        }

        // Lecture et réglage
        let state = RoomState::of(e.temperature, e.setpoint_value());
        let delta = match (e.temperature, e.setpoint_value()) {
            (Some(t), Some(s)) => Some(t - s),
            _ => None,
        };
        let hero = HBoxLayout::with_spacing(16);
        let reading = Card::new();
        reading.set_hexpand(true);
        if !panel {
            // Maison : le cadran à même la page, sans carte (client Tauri).
            reading.set_tint(Some(Color::rgb(0, 0, 0).with_alpha(0)));
            reading.set_border(Some((Color::rgb(0, 0, 0).with_alpha(0), 0)));
        }
        let rv = VBoxLayout::with_spacing(12);
        reading.set_layout(&rv);
        if panel {
            let st = HBoxLayout::with_spacing(8);
            st.add_widget(&Badge::new(&state.label(), state.tone()));
            if let (Some(dl), true) = (delta, state != RoomState::Stable && state != RoomState::Unknown) {
                let side = if dl > 0.0 { tr("au-dessus") } else { tr("en dessous") };
                st.add_widget(&ui::dim(&tr2("{0} {1} de la consigne", format::delta(Some(dl)), side)));
            }
            rv.add_widget(&st);
            let figs = HBoxLayout::with_spacing(40);
            let m = VBoxLayout::with_spacing(0);
            m.add_widget(&ui::dim(&if device || !sees_devices { tr("Mesurée") } else { tr("Moyenne des boîtiers") }));
            let tl = Label::styled(&format::with_symbol(e.temperature), TextStyle::Display);
            m.add_widget(&tl);
            figs.add_widget(&m);
            if !device {
                let c = VBoxLayout::with_spacing(0);
                c.add_widget(&ui::dim(&tr("Consigne")));
                c.add_widget(&Label::styled(&format::with_symbol(e.setpoint_value()), TextStyle::Display));
                if let Some(sp) = e.setpoint.as_ref().filter(|s| s.inherited) {
                    let src = PushButton::new(&tr1("héritée de {0}", sp.source_name.clone().unwrap_or_default()));
                    src.set_style(ButtonStyle::Link);
                    if let Some(sid) = sp.source_id {
                        src.clicked().connect(move |_| app().open_room(sid));
                    }
                    c.add_widget(&src);
                }
                figs.add_widget(&c);
            }
            rv.add_widget(&figs);
            rv.add_widget(&ui::dim(&self.foot(&e, device, sees_devices)));
            if can_set && !device {
                rv.add_widget(&Separator::new());
                let row = HBoxLayout::with_spacing(10);
                let t = Label::styled(&tr("Nouvelle consigne"), TextStyle::Strong);
                t.set_hexpand(true);
                t.set_tool_tip(&if container {
                    tr("Les salles sans consigne propre la suivent, et leurs boîtiers la reçoivent.")
                } else {
                    tr("Enregistrée sur la salle et envoyée à chacun de ses boîtiers.")
                });
                row.add_widget(&t);
                let (lo, hi) = setpoint_bounds();
                let step = format::setpoint_step();
                let nf = NumberField::new(lo, hi, step);
                nf.set_digits(1);
                nf.set_value(self.new_setpoint.get().unwrap_or_else(|| e.setpoint_value().map(format::for_input).unwrap_or(format::for_input(20.0))));
                nf.value_changed().connect(|v| page().new_setpoint.set(Some(*v)));
                row.add_widget(&nf);
                let send = ui::button(StandardIcon::Upload, &tr("Envoyer"), ButtonStyle::Accent);
                let nf2 = nf.clone();
                send.clicked().connect(move |_| {
                    page().new_setpoint.set(Some(nf2.value()));
                    page().send_setpoint();
                });
                row.add_widget(&send);
                rv.add_widget(&row);
                self.setpoint_options(&rv, &d, container);
            }
        } else {
            // Maison : la phrase, le cadran, « Régler sur … »
            let sentence = home_sentence(&e, state, delta, device);
            if !sentence.is_empty() {
                let l = Label::styled(&sentence, TextStyle::Heading);
                l.set_halign(Align::Center);
                rv.add_widget(&l);
            }
            if device {
                let t = Label::styled(&format!("{}°", format::t(e.temperature)), TextStyle::Display);
                t.set_halign(Align::Center);
                rv.add_widget(&t);
            } else {
                let by_delta = a.prefs.borrow().home_colors == "delta";
                let tol = a.prefs.borrow().tolerance;
                let color = tint_strong(room_color(e.temperature, e.setpoint_value(), by_delta, tol), dark);
                let dial = Dial::new(e.temperature, e.setpoint_value(), can_set, color);
                if let Some(v) = self.new_setpoint.get() {
                    dial.set_value(Some(v));
                }
                dial.canvas.set_halign(Align::Center);
                rv.add_widget(&dial.canvas);
                if can_set {
                    let step = HBoxLayout::with_spacing(16);
                    step.set_halign(Align::Center);
                    // Boutons ronds de part et d'autre (client Tauri).
                    let round = |icon, tip: &str| {
                        let b = ui::icon_button(icon, tip);
                        b.set_style(ButtonStyle::Standard);
                        b.set_minimum_size(52, 52);
                        b.set_corner_radius(26);
                        b
                    };
                    let minus = round(StandardIcon::Remove, &tr("Baisser la consigne"));
                    let plus = round(StandardIcon::Add, &tr("Monter la consigne"));
                    let dl = dial.clone();
                    minus.clicked().connect(move |_| dl.step(-1.0));
                    let dl = dial.clone();
                    plus.clicked().connect(move |_| dl.step(1.0));
                    step.add_widget(&minus);
                    step.add_widget(&plus);
                    rv.add_widget(&step);
                    let apply = ui::button(StandardIcon::Check, "", ButtonStyle::Accent);
                    apply.set_halign(Align::Center);
                    apply.set_visible(false);
                    apply.clicked().connect(|_| page().send_setpoint());
                    rv.add_widget(&apply);
                    *self.apply.borrow_mut() = Some(apply.clone());
                    let sp = e.setpoint_value();
                    dial.changed.connect(move |v| {
                        let p = page();
                        p.new_setpoint.set(*v);
                        let modified = v.map(|v| sp.map(|c| (format::input_to_celsius(v) - c).abs() >= 0.05).unwrap_or(true)).unwrap_or(false);
                        let b = p.apply.borrow().clone();
                        if let Some(b) = b.as_ref() {
                            if modified {
                                b.set_text(tr1("Régler sur {0}°", format::t(v.map(format::input_to_celsius))));
                                if !p.apply_shown.get() {
                                    Animation::new(b).duration(durations::FAST).opacity(0.0, 1.0).scale((0.9, 0.9), (1.0, 1.0)).start();
                                }
                            }
                            b.set_visible(modified);
                            p.apply_shown.set(modified);
                        }
                    });
                }
                *self.dial.borrow_mut() = Some(dial);
            }
            let mut meta = self.foot(&e, device, sees_devices);
            if let Some(sp) = e.setpoint.as_ref().filter(|s| s.inherited) {
                meta.push_str(&tr1(" · objectif de {0}", sp.source_name.clone().unwrap_or_default()));
            }
            let m = ui::dim(&meta);
            m.set_halign(Align::Center);
            rv.add_widget(&m);
        }
        hero.add_widget(&reading);

        // Photo à côté de la lecture (client Tauri : grande, coins très
        // arrondis, recadrée ; « Changer » et la corbeille posés dessus).
        if e.kind == RoomKind::Room || device {
            if let Some(v) = e.image {
                let ov = Overlay::new();
                ov.set_hexpand(true);
                ov.set_valign(if panel { Align::Fill } else { Align::Center });
                let img = ImageView::new();
                img.set_minimum_size(240, 340);
                img.set_hexpand(true);
                img.set_corner_radius(28);
                ov.add_widget(&img);
                let iv = img.clone();
                ui::room_photo(e.id, v, 1040, 680, move |p| {
                    iv.set_rgba(p.0, p.1, p.2.clone());
                    Animation::new(&iv).duration(durations::NORMAL).opacity(0.0, 1.0).start();
                });
                if admin {
                    let row = HBoxLayout::with_spacing(8);
                    row.set_halign(Align::End);
                    row.set_valign(Align::End);
                    row.set_margins(Margins { left: 0, top: 0, right: 14, bottom: 14 });
                    let change = ui::button(StandardIcon::Photo, &tr("Changer"), ButtonStyle::Standard);
                    change.clicked().connect(|_| page().upload());
                    let remove = ui::icon_button(StandardIcon::Delete, &tr("Retirer la photo"));
                    remove.set_style(ButtonStyle::Standard);
                    remove.clicked().connect(|_| page().remove_photo());
                    row.add_widget(&change);
                    row.add_widget(&remove);
                    ov.add_widget(&row);
                }
                hero.add_widget(&ov);
                // Maison : deux colonnes égales ; panneau : la lecture un
                // peu plus large.
                hero.set_homogeneous(true);
            } else if admin {
                let add = ui::button(StandardIcon::Photo, &tr("Ajouter une photo"), ButtonStyle::Tonal);
                add.set_halign(Align::Center);
                add.clicked().connect(|_| page().upload());
                rv.add_widget(&add);
            }
        }
        self.body.add_widget(&hero);
        Animation::new(&reading).duration(durations::NORMAL).easing(Easing::Decelerate).opacity(0.0, 1.0).scale((0.98, 0.98), (1.0, 1.0)).start();

        // Maison : options de la consigne sous le cadran
        if can_set && !device && !panel && (container || !d.own_setpoints.is_empty()) {
            let (card, v) = ui::panel(&tr("Ce qui est dedans"));
            v.add_widget(&ui::dim(&if container {
                tr("Les salles sans consigne propre la suivent, et leurs boîtiers la reçoivent.")
            } else {
                tr("Enregistrée sur la salle et envoyée à chacun de ses boîtiers.")
            }));
            self.setpoint_options(&v, &d, container);
            self.body.add_widget(&card);
        }

        // Boîtiers
        if sees_devices && !device && !container {
            self.body.add_widget(&ui::section_title(&format!("{}  {}", tr("Boîtiers"), d.measurements.len())));
            if d.measurements.is_empty() {
                self.body.add_widget(&ui::dim(&tr("Aucun boîtier rattaché. Rattache-les depuis « Bâtiments et salles ».")));
            }
            let flow = FlowLayout::new();
            flow.set_item_width(200);
            flow.set_spacing(10);
            for (i, m) in d.measurements.iter().take(TILES).enumerate() {
                let c = Card::new();
                let v = VBoxLayout::with_spacing(4);
                let n = HBoxLayout::with_spacing(6);
                n.add_widget(&Icon::sized(StandardIcon::Wifi, 14));
                n.add_widget(&Label::styled(&m.name.clone().unwrap_or_default(), TextStyle::Strong));
                v.add_widget(&n);
                v.add_widget(&Label::styled(&format!("{}°", format::t(m.value)), TextStyle::Title));
                let mut meta = String::new();
                if let (Some(val), Some(t)) = (m.value, e.temperature) {
                    let dd = val - t;
                    if dd.abs() >= 0.05 {
                        meta.push_str(&format!("{} · ", format::delta(Some(dd))));
                    }
                }
                meta.push_str(&m.date.as_deref().and_then(format::parse_str).map(|x| format::ddmm_hhmm(Some(x))).unwrap_or_else(|| tr("Pas encore de mesure")));
                v.add_widget(&ui::dim(&meta));
                c.set_layout(&v);
                let id = m.id;
                c.on_click(move || app().open_room(id));
                flow.add_widget(&c);
                Animation::new(&c).delay(i as u64 * 40).duration(durations::NORMAL).opacity(0.0, 1.0).translate((0.0, 8.0), (0.0, 0.0)).start();
            }
            self.body.add_widget(&flow);
        }

        // Salles contenues
        if container {
            self.body.add_widget(&ui::section_title(&format!("{}  {}", tr("Salles"), d.rooms.len())));
            if d.rooms.is_empty() {
                self.body.add_widget(&ui::dim(&tr("Aucune salle ici pour le moment.")));
            }
            let flow = FlowLayout::new();
            flow.set_item_width(200);
            flow.set_spacing(10);
            for r in d.rooms.iter().take(TILES) {
                flow.add_widget(&mini_room(r));
            }
            self.body.add_widget(&flow);
        }

        // Historique
        let (hcard, hv) = ui::panel("");
        let hh = HBoxLayout::with_spacing(10);
        let ht = Label::styled(&tr("Historique"), TextStyle::Heading);
        ht.set_hexpand(true);
        hh.add_widget(&ht);
        let periods = SegmentedControl::new(&["24 h", &tr("7 j"), &tr("30 j"), &tr("Autre période")]);
        periods.set_current_index(Some(match (self.range.get(), self.hours.get()) {
            (Some(_), _) => 3,
            (None, 168) => 1,
            (None, 720) => 2,
            _ => 0,
        }));
        hh.add_widget(&periods);
        hv.add_widget(&hh);
        let custom = HBoxLayout::with_spacing(10);
        let from = DatePicker::new();
        let to = DatePicker::new();
        let (s0, s1) = self.period();
        from.set_date(Some(date_of(s0)));
        to.set_date(Some(date_of(s1)));
        custom.add_widget(&Label::new(&tr("Du")));
        custom.add_widget(&from);
        custom.add_widget(&Label::new(&tr("Au")));
        custom.add_widget(&to);
        let showb = ui::button(StandardIcon::Search, &tr("Afficher"), ButtonStyle::Tonal);
        custom.add_widget(&showb);
        custom.set_visible(self.range.get().is_some());
        hv.add_widget(&custom);
        let cv = Any(custom.widget_id());
        periods.current_index_changed().connect(move |i| {
            let p = page();
            match i {
                Some(3) => {
                    cv.set_visible(true);
                    Animation::new(&cv).duration(durations::FAST).opacity(0.0, 1.0).translate((0.0, -6.0), (0.0, 0.0)).start();
                }
                Some(i) => {
                    cv.set_visible(false);
                    p.range.set(None);
                    p.hours.set([24, 168, 720][*i]);
                    p.page.set(0);
                    p.load_history();
                }
                None => {}
            }
        });
        let (f2, t2) = (from.clone(), to.clone());
        showb.clicked().connect(move |_| {
            let (Some(a), Some(b)) = (f2.date(), t2.date()) else { return };
            let start = Local.with_ymd_and_hms(a.0, a.1, a.2, 0, 0, 0).single();
            let end = Local.with_ymd_and_hms(b.0, b.1, b.2, 23, 59, 59).single();
            if let (Some(s), Some(e)) = (start, end) {
                if e <= s {
                    app().toast(&tr("La fin doit suivre le début"), Tone::Warning);
                    return;
                }
                let p = page();
                p.range.set(Some((s.timestamp_millis(), e.timestamp_millis())));
                p.page.set(0);
                p.load_history();
            }
        });
        let chart = chart::LineChart::new(300);
        chart.set_empty_text(&tr("Chargement…"));
        hv.add_widget(&chart);
        *self.chart.borrow_mut() = Some(chart);

        hv.add_widget(&Label::styled(&tr("Consignes de la période"), TextStyle::Strong));
        let grid = GridLayout::new();
        grid.set_horizontal_spacing(24);
        grid.set_vertical_spacing(6);
        hv.add_widget(&grid);
        let pager = HBoxLayout::with_spacing(8);
        pager.set_halign(Align::Center);
        let prev = ui::icon_button(StandardIcon::ChevronLeft, &tr("Page précédente"));
        let pl = Label::new("");
        let next = ui::icon_button(StandardIcon::ChevronRight, &tr("Page suivante"));
        pager.add_widget(&prev);
        pager.add_widget(&pl);
        pager.add_widget(&next);
        hv.add_widget(&pager);
        prev.clicked().connect(|_| {
            let p = page();
            p.page.set(p.page.get().saturating_sub(1));
            p.render_table();
        });
        next.clicked().connect(|_| {
            let p = page();
            p.page.set(p.page.get() + 1);
            p.render_table();
        });
        *self.table.borrow_mut() = Some((grid, pl, prev, next));
        self.body.add_widget(&hcard);
    }

    fn foot(&self, e: &Node, device: bool, sees_devices: bool) -> String {
        let mut s = match e.last_measurement.as_deref().and_then(format::parse_str) {
            Some(d) => tr1("Mesuré le {0}", format::ddmm_at_hhmm(Some(d))),
            None if !device && e.devices == 0 && sees_devices => tr("Aucun boîtier rattaché"),
            None => tr("Pas encore de mesure"),
        };
        if !device {
            if let Some(d) = e.setpoint.as_ref().and_then(|s| s.date.as_deref()).and_then(format::parse_str) {
                if !app().home() {
                    s.push_str(" · ");
                    s.push_str(&tr1("Consigne depuis le {0}", format::ddmm_at_hhmm(Some(d))));
                }
            }
        }
        s
    }

    fn setpoint_options(&self, v: &VBoxLayout, d: &DetailElement, container: bool) {
        if !(container || !d.own_setpoints.is_empty()) {
            return;
        }
        let title;
        let text;
        if !d.own_setpoints.is_empty() {
            title = tr1("{0} élément(s) ont leur propre consigne", d.own_setpoints.len());
            text = d
                .own_setpoints
                .iter()
                .map(|c| format!("{} ({})", c.source_name.clone().unwrap_or_default(), format::with_symbol(c.value)))
                .collect::<Vec<_>>()
                .join(", ");
        } else {
            title = tr("Toutes les salles suivent cette consigne");
            text = tr("Aucun étage ni aucune salle n'a de consigne propre ici.");
        }
        let m = ui::message(&title, &text, Tone::Neutral);
        v.add_widget(&m);
        let sw = Switch::new(self.force.get());
        sw.toggled().connect(|on| page().force.set(*on));
        v.add_widget(&ui::setting_row(&tr("Forcer la consigne pour toutes les salles"), "", &sw));
    }

    fn period(&self) -> (i64, i64) {
        match self.range.get() {
            Some(r) => r,
            None => {
                let end = chrono::Utc::now().timestamp_millis();
                (end - self.hours.get() * 3_600_000, end)
            }
        }
    }

    fn load_history(&self) {
        let Some(id) = self.id.get() else { return };
        if self.detail.borrow().as_ref().map(|d| d.element.kind == RoomKind::Device).unwrap_or(false) {
            self.load_device_history();
            return;
        }
        let (s0, s1) = self.period();
        let start = Local.timestamp_millis_opt(s0).single().unwrap();
        let end = Local.timestamp_millis_opt(s1).single().unwrap();
        let gen = self.generation.get();
        request(
            move |a| {
                a.get::<History>(
                    &format!("/climate/{id}/history"),
                    &[("start", format::instant(start)), ("end", format::instant(end)), ("points", "400".into())],
                )
            },
            move |r| {
                let p = page();
                if p.generation.get() != gen || p.id.get() != Some(id) {
                    return;
                }
                let Some(chart) = p.chart.borrow().clone() else { return };
                match r {
                    Ok(h) => {
                        let d = p.detail.borrow().clone();
                        let Some(d) = d else { return };
                        let dark = theme::dark();
                        let mut series = Vec::new();
                        let container = matches!(d.element.kind, RoomKind::Building | RoomKind::Floor);
                        if container {
                            // Au plus MAX_CURVES courbes (client Tauri) : un bâtiment
                            // de centaines de salles ne dessine que la moyenne en plus.
                            for (i, s) in h.rooms.iter().take(MAX_CURVES).enumerate() {
                                series.push(chart::Series::line(&s.name.clone().unwrap_or_default(), chart::series_color(i, dark), chart::points_of(&s.points)));
                            }
                            if h.rooms.len() > 1 {
                                let name = if d.element.kind == RoomKind::Floor { tr("Moyenne de l'étage") } else { tr("Moyenne du bâtiment") };
                                series.push(chart::Series { width: 2.5, ..chart::Series::line(&name, chart::average_color(dark), chart::points_of(&h.average)) });
                            }
                        } else if h.devices.is_empty() {
                            if !h.average.is_empty() {
                                series.push(chart::Series {
                                    area: true,
                                    ..chart::Series::line(&tr("Température"), theme::accent_shown(), chart::points_of(&h.average))
                                });
                            }
                        } else {
                            for (i, s) in h.devices.iter().take(MAX_CURVES).enumerate() {
                                series.push(chart::Series::line(&s.name.clone().unwrap_or_default(), chart::series_color(i, dark), chart::points_of(&s.points)));
                            }
                            if h.devices.len() > 1 {
                                series.push(chart::Series { width: 2.5, ..chart::Series::line(&tr("Moyenne de la salle"), chart::average_color(dark), chart::points_of(&h.average)) });
                            }
                        }
                        let sps = chart::points_of(&h.setpoints);
                        *p.setpoints.borrow_mut() = sps.clone();
                        if !sps.is_empty() {
                            series.push(chart::setpoint_series(sps, dark));
                        }
                        let any_points = series.iter().any(|s| !s.points.is_empty());
                        chart.set_empty_text(&tr("Aucune mesure sur la période"));
                        chart.set_range(Some((s0, s1)));
                        chart.set_series(if any_points { series } else { Vec::new() });
                        p.render_table();
                    }
                    Err(e) => {
                        chart.set_empty_text(&e.message);
                        chart.set_series(Vec::new());
                    }
                }
            },
        );
    }

    fn render_table(&self) {
        let Some((grid, label, prev, next)) = self.table.borrow().clone() else { return };
        let list: Vec<Pt> = self.setpoints.borrow().iter().rev().copied().collect();
        let pages = list.len().div_ceil(PAGE).max(1);
        let pg = self.page.get().min(pages - 1);
        self.page.set(pg);
        grid.clear();
        grid.add_widget(&Label::styled(&tr("Date"), TextStyle::Strong), 0, 0);
        grid.add_widget(&Label::styled(&tr("Consigne"), TextStyle::Strong), 0, 1);
        if list.is_empty() {
            grid.add_widget(&ui::dim(&tr("Aucune consigne sur la période")), 1, 0);
        }
        for (i, (t, v)) in list.iter().skip(pg * PAGE).take(PAGE).enumerate() {
            let d = Local.timestamp_millis_opt(*t).single();
            grid.add_widget(&Label::new(&format::full(d)), i as i32 + 1, 0);
            grid.add_widget(&Label::styled(&format::with_symbol(Some(*v)), TextStyle::Body), i as i32 + 1, 1);
        }
        label.set_text(format!("{} / {}", pg + 1, pages));
        prev.set_enabled(pg > 0);
        next.set_enabled(pg + 1 < pages);
        label.set_visible(pages > 1);
        prev.set_visible(pages > 1);
        next.set_visible(pages > 1);
    }

    fn send_setpoint(&self) {
        let Some(id) = self.id.get() else { return };
        let Some(input) = self.new_setpoint.get().or_else(|| self.dial.borrow().as_ref().and_then(|d| d.value())) else {
            app().toast(&tr("Indique une température"), Tone::Warning);
            return;
        };
        let celsius = (format::input_to_celsius(input) * 10.0).round() / 10.0;
        let force = self.force.get();
        call(
            move |a| a.put::<_, SetpointSending>(&format!("/climate/{id}/setpoint"), &serde_json::json!({ "value": celsius, "force": force })),
            move |r| {
                let a = app();
                let title = tr2("Consigne de {0} {1} enregistrée", format::t(Some(celsius)), format::symbol());
                let mut details: Vec<String> = Vec::new();
                details.push(if r.devices.is_empty() { tr("aucun boîtier à prévenir") } else { tr1("envoyée à {0} boîtier(s)", r.devices.len()) });
                if !r.replaced.is_empty() {
                    details.push(tr1("remplace celle de {0}", r.replaced.iter().map(|x| x.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ")));
                }
                if !r.kept.is_empty() {
                    details.push(tr1("{0} garde(nt) sa consigne", r.kept.iter().map(|x| x.source_name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ")));
                }
                let text = details.join(" ; ");
                if !r.failures.is_empty() {
                    let f = r.failures.iter().map(|x| x.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ");
                    a.toast(&format!("{title} — {text}. {}", tr1("Non transmise à : {0}", f)), Tone::Warning);
                } else {
                    a.toast(&format!("{title} — {text}"), Tone::Success);
                }
                let p = page();
                p.new_setpoint.set(None);
                p.force.set(false);
                a.patch_node(id, |n| {
                    n.setpoint = Some(crate::api::models::EffectiveSetpoint {
                        value: Some(celsius),
                        date: Some(chrono::Utc::now().to_rfc3339()),
                        inherited: false,
                        source_id: Some(id),
                        source_name: n.name.clone(),
                    })
                });
                a.reload_tree();
                p.load(id, true);
            },
        );
    }

    fn upload(&self) {
        let Some(id) = self.id.get() else { return };
        let a = app();
        a.app.pick_file(
            &a.win,
            &tr("Choisir une photo"),
            &[FileFilter::new(&tr("Images"), &["jpg", "jpeg", "png", "gif", "bmp"])],
            move |path| {
                let Some(path) = path else { return };
                let Ok(meta) = std::fs::metadata(&path) else { return };
                if meta.len() > MAX_PHOTO {
                    app().toast(&tr("L'image ne doit pas dépasser 10 Mo."), Tone::Error);
                    return;
                }
                let Ok(bytes) = std::fs::read(&path) else { return };
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                let ctype = match ext.as_str() {
                    "png" => "image/png",
                    "gif" => "image/gif",
                    "bmp" => "image/bmp",
                    _ => "image/jpeg",
                };
                app().toast(&tr("Envoi de la photo…"), Tone::Neutral);
                call(
                    move |a| a.send_bytes::<serde_json::Value>("PUT", &format!("/rooms/{id}/image"), &[], &bytes, ctype),
                    move |r| {
                        let v = r.get("image").and_then(|x| x.as_i64());
                        app().patch_node(id, |n| n.image = v);
                        app().toast(&tr("Photo enregistrée"), Tone::Success);
                        page().load(id, true);
                    },
                );
            },
        ).or_toast();
    }

    fn remove_photo(&self) {
        let Some(id) = self.id.get() else { return };
        ui::confirm(&tr("Retirer la photo ?"), &tr("La photo de la salle est supprimée du serveur."), &tr("Retirer"), true, move || {
            call(
                move |a| a.delete::<serde_json::Value>(&format!("/rooms/{id}/image")),
                move |_| {
                    app().patch_node(id, |n| n.image = None);
                    app().toast(&tr("Photo retirée"), Tone::Neutral);
                    page().load(id, true);
                },
            );
        });
    }
}

fn mini_room(r: &Node) -> Card {
    let c = Card::new();
    let v = VBoxLayout::with_spacing(4);
    let n = HBoxLayout::with_spacing(6);
    n.add_widget(&Icon::sized(StandardIcon::Home, 14));
    n.add_widget(&Label::styled(&r.name(), TextStyle::Strong));
    v.add_widget(&n);
    v.add_widget(&Label::styled(&format!("{}°", format::t(r.temperature)), TextStyle::Title));
    let st = RoomState::of(r.temperature, r.setpoint_value());
    let meta = HBoxLayout::with_spacing(6);
    meta.add_widget(&Badge::new(&st.label(), st.tone()));
    let sp = ui::dim(&format::with_symbol(r.setpoint_value()));
    if let Some(s) = r.setpoint.as_ref() {
        sp.set_tool_tip(&if s.inherited { tr1("Consigne héritée de « {0} »", s.source_name.clone().unwrap_or_default()) } else { tr("Consigne de la salle") });
    }
    meta.add_widget(&sp);
    v.add_widget(&meta);
    c.set_layout(&v);
    let id = r.id;
    c.on_click(move || app().open_room(id));
    c
}

fn home_sentence(e: &Node, state: RoomState, delta: Option<f64>, device: bool) -> String {
    if device {
        return String::new();
    }
    match state {
        RoomState::Stable => tr("Il fait bon."),
        RoomState::Heating => tr2("Chauffe pour atteindre {0} {1}.", format::t(e.setpoint_value()), format::symbol()),
        RoomState::TooHot => tr1("Un peu chaud : {0} au-dessus de l'objectif.", format::delta(delta).replace('+', "")),
        RoomState::Unknown => {
            if e.temperature.is_none() {
                tr("Pas encore de mesure.")
            } else {
                tr("Pas d'objectif réglé.")
            }
        }
    }
}

fn date_of(ms: i64) -> Date {
    use chrono::Datelike;
    let d = Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now);
    (d.year(), d.month(), d.day())
}

/// Bornes de la consigne dans l'unité affichée.
pub fn setpoint_bounds() -> (f64, f64) {
    let l = app().limits.borrow().clone();
    let (lo, hi) = l.map(|l| (l.setpoint.min, l.setpoint.max)).unwrap_or((5.0, 30.0));
    (format::for_input(lo), format::for_input(hi))
}

// ── Cadran (Maison) ─────────────────────────────────────────────────────

const OPENING: f64 = 270.0;

struct DialState {
    temperature: Option<f64>,
    setpoint: Option<f64>,
    value: Option<f64>,
    editable: bool,
    color: Color,
    dragging: bool,
    shown: f64,
}

/// Le thermostat : un arc de 270° ; la poignée règle l'objectif, le trait
/// marque la température actuelle.
#[derive(Clone)]
pub struct Dial {
    canvas: Canvas,
    state: Rc<RefCell<DialState>>,
    pub changed: Signal<Option<f64>>,
    anim: Rc<RefCell<Option<AnimationHandle>>>,
}

impl Dial {
    fn new(temperature: Option<f64>, setpoint: Option<f64>, editable: bool, color: Color) -> Self {
        let canvas = Canvas::new();
        canvas.set_cursor(CursorShape::Default);
        canvas.set_minimum_size(300, 300);
        let start = setpoint.map(format::for_input);
        let state = Rc::new(RefCell::new(DialState {
            temperature,
            setpoint,
            value: None,
            editable,
            color,
            dragging: false,
            shown: dial_bounds().0,
        }));
        let st = state.clone();
        canvas.on_draw(move |w, h| draw_dial(&st.borrow(), w, h));
        let me = Self { canvas: canvas.clone(), state: state.clone(), changed: Signal::new(), anim: Rc::new(RefCell::new(None)) };
        // L'arc se remplit jusqu'à la consigne à l'ouverture.
        if let Some(target) = start {
            let (st, cv) = (state.clone(), canvas.clone());
            let from = dial_bounds().0;
            let h = Animation::value(from, target, move |v| {
                st.borrow_mut().shown = v;
                cv.update();
            })
            .duration(durations::SLOW + 200)
            .easing(Easing::Decelerate)
            .start();
            *me.anim.borrow_mut() = Some(h);
        }
        if editable {
            let m = me.clone();
            canvas.pointer().connect(move |e| m.pointer(e));
        }
        me
    }

    fn value(&self) -> Option<f64> {
        let s = self.state.borrow();
        s.value.or(s.setpoint.map(format::for_input))
    }

    fn set_value(&self, v: Option<f64>) {
        let (lo, hi) = dial_bounds();
        let v = v.map(|v| v.clamp(lo, hi));
        if let Some(a) = self.anim.borrow_mut().take() {
            a.cancel();
        }
        {
            let mut s = self.state.borrow_mut();
            s.value = v;
            if let Some(v) = v {
                s.shown = v;
            }
        }
        self.canvas.update();
        self.changed.emit(&v);
    }

    fn step(&self, dir: f64) {
        let step = format::setpoint_step();
        let cur = self.value().unwrap_or(format::for_input(20.0));
        let v = ((cur + dir * step) / step).round() * step;
        self.set_value(Some(v));
        let st = self.state.clone();
        let cv = self.canvas.clone();
        // Le chiffre « rebondit » à chaque pas.
        Animation::new(&cv).duration(durations::FAST).scale((1.015, 1.015), (1.0, 1.0)).start();
        let _ = st;
    }

    fn pointer(&self, e: &PointerEvent) {
        let (w, h) = (self.canvas.size().0 as f64, self.canvas.size().1 as f64);
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r = w.min(h) / 2.0 * 0.8;
        let dist = ((e.x as f64) - cx).hypot((e.y as f64) - cy);
        match e.phase {
            PointerPhase::Down if e.button == MouseButton::Primary || e.button == MouseButton::None => {
                if (dist - r).abs() > 40.0 {
                    return;
                }
                self.state.borrow_mut().dragging = true;
            }
            PointerPhase::Move if self.state.borrow().dragging => {}
            PointerPhase::Up | PointerPhase::Cancel | PointerPhase::Leave => {
                let was = std::mem::replace(&mut self.state.borrow_mut().dragging, false);
                if was {
                    self.canvas.update();
                }
                return;
            }
            _ => return,
        }
        // Angle depuis le début de l'arc (en bas à gauche, -225°)
        let mut ang = ((e.y as f64) - cy).atan2((e.x as f64) - cx).to_degrees(); // -180..180, 0 = droite
        ang -= 135.0; // début de l'arc
        while ang < 0.0 {
            ang += 360.0;
        }
        if ang > OPENING {
            ang = if ang - OPENING < (360.0 - ang) { OPENING } else { 0.0 };
        }
        let (lo, hi) = dial_bounds();
        let step = format::setpoint_step();
        let v = ((lo + ang / OPENING * (hi - lo)) / step).round() * step;
        if self.value().map(|x| (x - v).abs() > 1e-9).unwrap_or(true) {
            self.set_value(Some(v));
        }
    }
}

fn dial_bounds() -> (f64, f64) {
    let (smin, smax) = setpoint_bounds();
    let f = format::fahrenheit();
    let hi = (if f { 86.0_f64 } else { 30.0 }).min(smax);
    let lo = (if f { 50.0_f64 } else { 10.0 }).max(smin);
    if lo < hi {
        (lo, hi)
    } else {
        (smin, smax)
    }
}

fn draw_dial(s: &DialState, w: f64, h: f64) -> Drawing {
    let dark = theme::dark();
    let mut d = Drawing::new();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let r = w.min(h) / 2.0 * 0.8;
    let (lo, hi) = dial_bounds();
    let angle_of = |v: f64| ((v.clamp(lo, hi) - lo) / (hi - lo)) * OPENING;
    let rad = |a: f64| (135.0 + a).to_radians();
    let pt = |a: f64, rr: f64| (cx + rr * rad(a).cos(), cy + rr * rad(a).sin());
    let track = if dark { Color::hex("#ffffff").with_alpha(30) } else { Color::hex("#000000").with_alpha(22) };
    let mut p = Path::new();
    p.arc(cx, cy, r, rad(0.0), OPENING.to_radians());
    d.stroke(p, Stroke::new(18.0, track));
    let value = s.value.or(s.setpoint.map(format::for_input));
    if value.is_some() {
        let a = angle_of(if s.value.is_some() { s.value.unwrap() } else { s.shown });
        if a > 0.5 {
            let mut p = Path::new();
            p.arc(cx, cy, r, rad(0.0), a.to_radians());
            d.stroke(p, Stroke::new(18.0, s.color));
        }
    }
    // La température actuelle : un trait en travers de l'arc
    if let Some(t) = s.temperature {
        let a = angle_of(format::from_celsius(t));
        let (x1, y1) = pt(a, r - 17.0);
        let (x2, y2) = pt(a, r + 17.0);
        let mut p = Path::new();
        p.move_to(x1, y1).line_to(x2, y2);
        d.stroke(p, Stroke::new(3.0, chart::ink(dark)));
    }
    // La poignée
    if s.editable {
        if let Some(v) = value {
            let a = if s.value.is_some() { angle_of(v) } else { angle_of(s.shown) };
            let (x, y) = pt(a, r);
            let knob = if s.dragging { 19.0 } else { 16.0 };
            d.fill_and_stroke(Path::circle(x, y, knob), if dark { Color::hex("#f4f4f4") } else { Color::hex("#ffffff") }, Stroke::new(2.0, s.color));
        }
    }
    // Centre
    let ink = chart::ink(dark);
    let sub = chart::subtle(dark);
    let adjusting = s.value.is_some()
        && (s.dragging || s.setpoint.map(|c| (format::input_to_celsius(s.value.unwrap()) - c).abs() >= 0.05).unwrap_or(true));
    if adjusting {
        d.text(cx, cy - 46.0, tr("Objectif"), 13.0, sub, TextAlign::Center, TextBaseline::Middle);
        d.text_weighted(cx, cy, format!("{}°", format::one(s.value.unwrap())), 58.0, FontWeight::Semibold, s.color, TextAlign::Center, TextBaseline::Middle);
        d.text(cx, cy + 46.0, tr1("Il fait {0}°", format::t(s.temperature)), 13.0, sub, TextAlign::Center, TextBaseline::Middle);
    } else {
        d.text(cx, cy - 46.0, tr("Il fait"), 13.0, sub, TextAlign::Center, TextBaseline::Middle);
        d.text_weighted(cx, cy, format!("{}°", format::t(s.temperature)), 58.0, FontWeight::Semibold, ink, TextAlign::Center, TextBaseline::Middle);
        let t = match s.setpoint {
            Some(c) => tr1("Objectif {0}°", format::t(Some(c))),
            None => tr("Pas d'objectif"),
        };
        d.text(cx, cy + 46.0, t, 13.0, sub, TextAlign::Center, TextBaseline::Middle);
    }
    d
}
