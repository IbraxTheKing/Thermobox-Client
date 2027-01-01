//! Aperçu : ce qui sort de l'ordinaire en grand, puis les favoris et chaque
//! bâtiment, en tuiles de la couleur de leur état.
//!
//! Une tuile est **un** widget qui se dessine (nom, température, état), pas
//! une dizaine : c'est ce qui tient en mémoire des centaines de salles.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::api::models::Point as ApiPoint;
use crate::app::{act, app, more, own, request, OrToast, IOS};
use crate::chart::{self, Pt};
use crate::colors::{RoomState, STATE_ORDER};
use crate::i18n::{tr, tr1};
use crate::kit::{self, Headline};
use crate::model::{summaries, Index, RoomSummary};
use crate::{format, glass, look, theme, ui};

/// Tuiles construites d'office ; les suivantes à la demande.
const FIRST: usize = 60;
const SPACING: i32 = 8;

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("overview", move |_| {
        let o = Overview::build(&n);
        Screen::new(tr("Aperçu"), &o)
    });
    crate::room::register(&nav);
    let _ = nav.push("overview");
    if let Some(r) = std::env::args().skip_while(|a| a != "--room").nth(1) {
        let _ = nav.push(&format!("room/{r}"));
    }
    nav
}

type Trend = Option<Vec<Pt>>;

struct Tile {
    canvas: Canvas,
    data: Rc<RefCell<RoomSummary>>,
    trend: Rc<RefCell<Trend>>,
    /// Avec sa courbe des dernières 24 heures.
    wide: bool,
    /// Dessinée sur la photo de la salle (iOS).
    photo: bool,
}

/// Salle, favorite, photo.
type Shape = Vec<(i64, bool, Option<i64>)>;

struct Overview {
    nav: Navigator,
    head: Headline,
    note: VBoxLayout,
    list: VBoxLayout,
    limit: Cell<usize>,
    search: RefCell<String>,
    state: Cell<Option<RoomState>>,
    building: Cell<Option<i64>>,
    /// Ce qui est construit : reconstruit seulement si les salles changent.
    shape: RefCell<Shape>,
    tiles: RefCell<HashMap<i64, Vec<Tile>>>,
    trends: RefCell<HashMap<i64, Trend>>,
    asked: RefCell<HashSet<i64>>,
}

impl Overview {
    fn build(nav: &Navigator) -> ScrollArea {
        let a = app();
        let (root, body, head) = kit::titled(&tr("Aperçu"), &tr("Chargement…"));
        if IOS {
            body.set_maximum_width(MOST);
        }
        let note = VBoxLayout::with_spacing(8);
        body.add_widget(&note);
        let list = VBoxLayout::with_spacing(SPACING);
        body.add_widget(&list);
        let me = Rc::new(Overview {
            nav: nav.clone(),
            head,
            note,
            list,
            limit: Cell::new(FIRST),
            search: RefCell::default(),
            state: Cell::new(None),
            building: Cell::new(None),
            shape: RefCell::default(),
            tiles: RefCell::default(),
            trends: RefCell::default(),
            asked: RefCell::default(),
        });
        let (m, m2) = (me.clone(), me.clone());
        let mut actions = vec![
            act(StandardIcon::Search, &tr("Rechercher une salle"), move || m.ask_search()),
            act(StandardIcon::Filter, &tr("Trier et filtrer"), move || m2.filters()),
            more(StandardIcon::Refresh, &tr("Actualiser"), || app().reload_tree()),
        ];
        if IOS {
            // La recherche a son bouton à côté des onglets.
            actions.remove(0);
            let m = me.clone();
            glass::on_search(move || {
                app().show_tab(0);
                m.nav.pop_to_root();
                m.ask_search();
            });
        }
        a.set_actions("overview", actions);
        let m = me.clone();
        own(&root, a.tree_changed.connect(move |_| m.render()));
        let m = me.clone();
        own(&root, a.prefs_changed.connect(move |_| m.rebuild()));
        let m = me.clone();
        // Rotation, écran partagé : la largeur des tuiles suit.
        let width = Cell::new(available());
        own(
            &root,
            a.info.changed().connect(move |_| {
                if width.replace(available()) != available() {
                    m.rebuild();
                }
            }),
        );
        me.render();
        root
    }

    fn rebuild(self: &Rc<Self>) {
        self.shape.borrow_mut().clear();
        self.render();
    }

    fn filtered(&self) -> bool {
        self.state.get().is_some() || self.building.get().is_some() || !self.search.borrow().trim().is_empty()
    }

    fn render(self: &Rc<Self>) {
        let a = app();
        let Some(tree) = a.tree() else { return };
        let mut rooms = summaries(&tree);
        let panel = *a.style.borrow() == "panel";
        let (title, mut sub) = headline(&rooms, panel);
        // Un mot de saison, pas en mode Pro
        if let Some(s) = crate::theme::season().filter(|_| !panel && !rooms.is_empty()) {
            sub = format!("{}\n{sub}", tr(s.greeting));
        }
        self.head.set(&title, &sub);
        let words = self.search.borrow().clone();
        rooms.retain(|r| {
            self.state.get().is_none_or(|s| s == r.state)
                && self.building.get().is_none_or(|b| r.building.as_ref().is_some_and(|x| x.0 == b))
                && (words.trim().is_empty() || format::matches(&format!("{} {}", r.room.name(), r.path), &words))
        });
        let (sort, size) = {
            let p = a.prefs.borrow();
            (p.sort.clone(), p.card_size)
        };
        let far = |r: &RoomSummary| r.delta.map(f64::abs).unwrap_or(-1.0);
        rooms.sort_by(|x, y| {
            let names = || format::cmp_names(&x.room.name(), &y.room.name());
            match sort.as_str() {
                "name" => names(),
                "delta" => far(y).total_cmp(&far(x)).then_with(names),
                "temperature" => y.room.temperature.unwrap_or(-99.0).total_cmp(&x.room.temperature.unwrap_or(-99.0)).then_with(names),
                _ => {
                    let k = |r: &RoomSummary| (r.building.clone().map(|b| b.1).unwrap_or_default(), r.floor.clone().map(|f| f.1).unwrap_or_default());
                    let ((ab, af), (bb, bf)) = (k(x), k(y));
                    format::cmp_names(&ab, &bb).then(format::cmp_names(&af, &bf)).then_with(names)
                }
            }
        });

        // En grand : la salle la plus loin de sa consigne
        let first = (!self.filtered() && rooms.len() > 2)
            .then(|| rooms.iter().filter(|r| r.state.off_setpoint()).max_by(|x, y| far(x).total_cmp(&far(y))).map(|r| r.room.id))
            .flatten();
        let mut sections: Vec<(String, Vec<RoomSummary>)> = Vec::new();
        if let Some(r) = first.and_then(|id| rooms.iter().find(|r| r.room.id == id)) {
            sections.push((String::new(), vec![r.clone()]));
        }
        let by_place = sort == "place";
        let fav: Vec<_> = rooms.iter().filter(|r| r.room.favorite && Some(r.room.id) != first).cloned().collect();
        if !fav.is_empty() && by_place {
            sections.push((tr("Favoris"), fav));
        }
        for r in rooms.into_iter().filter(|r| Some(r.room.id) != first && !(by_place && r.room.favorite)) {
            let name = if by_place { r.building.clone().map(|b| b.1).unwrap_or_else(|| tr("Sans bâtiment")) } else { tr("Toutes les salles") };
            match sections.last_mut() {
                Some((n, l)) if *n == name => l.push(r),
                _ => sections.push((name, vec![r])),
            }
        }

        let shape: Shape = sections.iter().flat_map(|(_, l)| l.iter().map(|r| (r.room.id, r.room.favorite, r.room.image.filter(|_| IOS)))).collect();
        self.unattached();
        if shape == *self.shape.borrow() && !shape.is_empty() {
            let tiles = self.tiles.borrow();
            for r in sections.iter().flat_map(|s| &s.1) {
                for t in tiles.get(&r.room.id).into_iter().flatten().filter(|t| *t.data.borrow() != *r) {
                    *t.data.borrow_mut() = r.clone();
                    paint(t);
                }
            }
            return;
        }
        self.list.clear();
        self.tiles.borrow_mut().clear();
        *self.shape.borrow_mut() = shape.clone();
        if shape.is_empty() {
            return self.empty();
        }
        let columns = columns(size);
        let width = (available() - SPACING * (columns - 1)) / columns;
        let mut left = self.limit.get();
        let mut at = 0;
        for (name, rooms) in sections {
            if left == 0 {
                break;
            }
            if name.is_empty() {
                self.list.add_widget(&self.tile(rooms[0].clone(), available(), true, 0));
                left -= 1;
                continue;
            }
            self.list.add_widget(&kit::section(&name));
            let flow = FlowLayout::new();
            flow.set_spacing(SPACING);
            flow.set_item_width(width);
            // iOS étire une rangée incomplète : des places vides gardent la taille.
            let empty = if IOS { (columns - rooms.len().min(left) as i32).max(0) } else { 0 };
            for r in rooms.into_iter().take(left) {
                left -= 1;
                at += 1;
                flow.add_widget(&self.tile(r, width, columns == 1, at));
            }
            for _ in 0..empty {
                let v = VBoxLayout::new();
                v.set_minimum_size(width, 1);
                flow.add_widget(&v);
            }
            self.list.add_widget(&flow);
        }
        let rest = shape.len().saturating_sub(self.limit.get());
        if rest > 0 {
            let b = PushButton::new(&tr1("Afficher la suite ({0} salles)", rest));
            b.set_style(ButtonStyle::Tonal);
            kit::action(&b, true);
            let me = self.clone();
            b.clicked().connect(move |_| {
                me.limit.set(me.limit.get() + FIRST);
                // Après le clic : le bouton lui-même va disparaître.
                let me = me.clone();
                Timer::single_shot(0, move || me.rebuild());
            });
            self.list.add_widget(&b);
        }
        self.load_trends();
    }

    fn empty(self: &Rc<Self>) {
        if !self.filtered() {
            self.list.add_widget(&ui::empty_state(StandardIcon::Home, &tr("Aucune salle"), &tr("Aucune salle ne t'est ouverte sur ce serveur.")));
            return;
        }
        self.list.add_widget(&ui::empty_state(StandardIcon::Search, &tr("Rien ne correspond à ta recherche"), ""));
        let b = PushButton::new(&tr("Effacer les filtres"));
        b.set_style(ButtonStyle::Tonal);
        b.set_halign(Align::Center);
        let me = self.clone();
        b.clicked().connect(move |_| {
            me.state.set(None);
            me.building.set(None);
            me.search.borrow_mut().clear();
            let me = me.clone();
            Timer::single_shot(0, move || me.rebuild());
        });
        self.list.add_widget(&b);
    }

    /// Boîtiers qui ne comptent dans aucune salle : à ranger.
    fn unattached(&self) {
        let a = app();
        let n = a.tree().map(|t| Index::new(&t).unattached_devices()).unwrap_or(0);
        self.note.clear();
        if n == 0 || !a.session().is_some_and(|s| s.admin()) {
            return;
        }
        let mut g = kit::Group::new();
        g.info(StandardIcon::Wifi, &tr1("{0} boîtier(s) à ranger", n), &tr("Leurs mesures ne comptent dans aucune salle tant qu'ils ne sont pas rattachés."));
        self.note.add_widget(&g.build());
    }

    // ── Chercher, trier, filtrer ────────────────────────────────────────

    fn ask_search(self: &Rc<Self>) {
        let v = VBoxLayout::with_spacing(8);
        let e = LineEdit::search();
        e.set_placeholder_text(&tr("Rechercher une salle…"));
        e.set_text(self.search.borrow().clone());
        v.add_widget(&e);
        let (me, ee) = (self.clone(), e.clone());
        let d = kit::dialog(&tr("Rechercher une salle"), &v, &tr("Rechercher"), move || {
            *me.search.borrow_mut() = ee.text().trim().to_string();
            me.rebuild();
            true
        });
        let (me, ee) = (self.clone(), e.clone());
        e.return_pressed().connect(move |_| {
            *me.search.borrow_mut() = ee.text().trim().to_string();
            d.close();
            me.rebuild();
        });
        e.set_focus();
    }

    fn filters(self: &Rc<Self>) {
        let a = app();
        let Some(tree) = a.tree() else { return };
        let all = summaries(&tree);
        let v = VBoxLayout::with_spacing(16);
        let mut states: Vec<(Option<RoomState>, String)> = vec![(None, format!("{} ({})", tr("Toutes"), all.len()))];
        for s in STATE_ORDER {
            let n = all.iter().filter(|r| r.state == s).count();
            if n > 0 {
                states.push((Some(s), format!("{} ({n})", look::label(s))));
            }
        }
        let state = Rc::new(Cell::new(self.state.get()));
        let s = state.clone();
        kit::field(&v, &tr("État"), &kit::combo(&states, &self.state.get(), move |x| s.set(x)));
        let mut places: Vec<(Option<i64>, String)> = vec![(None, tr("Tous les bâtiments"))];
        places.extend(Index::new(&tree).buildings().iter().map(|b| (Some(b.id), b.name())));
        let building = Rc::new(Cell::new(self.building.get()));
        let b = building.clone();
        kit::field(&v, &tr("Bâtiment"), &kit::combo(&places, &self.building.get(), move |x| b.set(x)));
        let sorts: Vec<(String, String)> = [("place", tr("Par bâtiment")), ("name", tr("Nom")), ("delta", tr("Écart à la consigne")), ("temperature", tr("Température"))]
            .map(|(k, l)| (k.to_string(), l))
            .to_vec();
        let (now_sort, now_size) = {
            let p = a.prefs.borrow();
            (p.sort.clone(), size_key(p.card_size))
        };
        let sort = Rc::new(RefCell::new(now_sort.clone()));
        let s = sort.clone();
        kit::field(&v, &tr("Trier"), &kit::combo(&sorts, &now_sort, move |x| *s.borrow_mut() = x));
        let size = Rc::new(Cell::new(now_size));
        let s = size.clone();
        kit::field(&v, &tr("Cartes"), &kit::choice(&[(0, tr("Petites")), (1, tr("Moyennes")), (2, tr("Grandes"))], &now_size, move |x| s.set(x)));
        let me = self.clone();
        kit::dialog(&tr("Trier et filtrer"), &v, &tr("Appliquer"), move || {
            me.state.set(state.get());
            me.building.set(building.get());
            {
                let a = app();
                let mut p = a.prefs.borrow_mut();
                p.sort = sort.borrow().clone();
                p.card_size = [0.8, 1.0, 1.4][size.get()];
                p.save();
            }
            me.rebuild();
            true
        });
    }

    // ── Tuiles ──────────────────────────────────────────────────────────

    fn tile(self: &Rc<Self>, r: RoomSummary, width: i32, wide: bool, at: usize) -> VBoxLayout {
        let c = Canvas::new();
        let height = match (IOS, wide) {
            (true, true) => if width > 600 { 280 } else { 200 },
            (true, false) => if width < 140 { 120 } else if width > 260 { 190 } else { 158 },
            (_, true) => 148,
            _ => if width < 140 { 104 } else { 120 },
        };
        c.set_minimum_size(width, height);
        c.set_hexpand(true);
        c.set_vexpand(true);
        c.set_corner_radius(if IOS { glass::RADIUS } else if wide { 32 } else { 28 });
        // Un coin marqué, un sur deux : la rangée n'est pas une grille.
        c.add_native_class(["shape-bl", "shape-tl", "shape-tr", "shape-br"][at % 4]);
        let (id, name, favorite) = (r.room.id, r.room.name(), r.room.favorite);
        c.set_accessible_name(&format!("{name}, {}, {}", format::with_symbol(r.room.temperature), look::label(r.state)));
        let photo = IOS && r.room.image.is_some();
        let under = photo.then(|| glass::tile(&r, &c, width, height, wide));
        let t = Tile { photo, canvas: c.clone(), data: Rc::new(RefCell::new(r)), trend: Rc::new(RefCell::new(self.trends.borrow().get(&id).cloned().flatten())), wide };
        let (d, trend) = (t.data.clone(), t.trend.clone());
        c.on_draw(move |w, h| {
            let f = if photo { glass::draw_tile } else { draw };
            f(&d.borrow(), trend.borrow().as_deref(), w, h, wide)
        });
        paint(&t);
        let nav = self.nav.clone();
        c.on_click(move || {
            let _ = nav.push(&format!("room/{id}"));
        });
        c.set_context_menu(Some(ui::menu(vec![
            ui::item("favorite", &if favorite { tr("Retirer des favoris") } else { tr("Ajouter aux favoris") }).with_icon(StandardIcon::Star),
            ui::item("copy", &tr("Copier le nom")).with_icon(StandardIcon::Copy),
        ])));
        c.on_menu(move |m| match m {
            "favorite" => app().toggle_favorite(id),
            _ => app().app.set_clipboard_text(&name).or_toast(),
        });
        self.tiles.borrow_mut().entry(id).or_default().push(t);
        // La grille impose la largeur de ses éléments et oublie leur hauteur :
        // une boîte garde celle de la tuile.
        let cell = VBoxLayout::new();
        match under {
            Some(o) => cell.add_widget(&o),
            None => cell.add_widget(&c),
        };
        cell
    }

    /// La courbe des dernières 24 heures, pour les tuiles qui la montrent.
    fn load_trends(self: &Rc<Self>) {
        let ids: Vec<i64> = {
            let (tiles, known, mut asked) = (self.tiles.borrow(), self.trends.borrow(), self.asked.borrow_mut());
            tiles.iter().filter(|(id, l)| l.iter().any(|t| t.wide) && !known.contains_key(id) && asked.insert(**id)).map(|(id, _)| *id).take(50).collect()
        };
        if ids.is_empty() {
            return;
        }
        let end = chrono::Local::now();
        let start = end - chrono::Duration::hours(24);
        let (me, list) = (self.clone(), ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
        request(
            move |a| a.get::<HashMap<String, Vec<ApiPoint>>>("/climate/averages", &[("ids", list), ("start", format::instant(start)), ("end", format::instant(end)), ("points", "32".into())]),
            move |r| {
                let Ok(m) = r else { return };
                for id in ids {
                    let points = m.get(&id.to_string()).map(|l| chart::points_of(l)).filter(|p| p.len() > 1);
                    for t in me.tiles.borrow().get(&id).into_iter().flatten() {
                        *t.trend.borrow_mut() = points.clone();
                        t.canvas.update();
                    }
                    me.trends.borrow_mut().insert(id, points);
                }
            },
        );
    }
}

/// La couleur est celle du widget : l'onde et la page qui s'ouvre la suivent.
fn paint(t: &Tile) {
    if !t.photo {
        t.canvas.set_background(Some(look::room(&t.data.borrow()).background));
    }
    t.canvas.update();
}

/// Largeur offerte aux tuiles.
fn available() -> i32 {
    let a = app();
    let w = match a.info.metrics().width as i32 {
        0 => a.win.width(),
        w => w,
    };
    (w - 32).clamp(200, MOST)
}

/// Largeur du contenu : toute celle d'un iPad.
const MOST: i32 = if IOS { 1180 } else { 720 };

fn size_key(size: f64) -> usize {
    if size < 0.95 {
        0
    } else if size < 1.25 {
        1
    } else {
        2
    }
}

/// Deux tuiles de front sur un téléphone en taille moyenne.
fn columns(size: f64) -> i32 {
    let w = if IOS && available() > 600 { [160, 230, 340] } else { [108, 165, 300] }[size_key(size)];
    ((available() + SPACING) / (w + SPACING)).max(1)
}

fn headline(rooms: &[RoomSummary], panel: bool) -> (String, String) {
    if rooms.is_empty() {
        return (tr("Aperçu"), String::new());
    }
    let n = |s: RoomState| rooms.iter().filter(|r| r.state == s).count();
    let (heat, hot, unknown) = (n(RoomState::Heating), n(RoomState::TooHot), n(RoomState::Unknown));
    let mut parts = Vec::new();
    if heat > 0 {
        parts.push(tr1("{0} en chauffe", heat));
    }
    if hot > 0 {
        parts.push(tr1("{0} trop chaude(s)", hot));
    }
    if unknown > 0 {
        parts.push(tr1("{0} sans mesure", unknown));
    }
    let count = format::plural(rooms.len(), &tr("salle"), &tr("salles"));
    let sub = if parts.is_empty() { count } else { format!("{count}{} {}", if crate::i18n::english() { ":" } else { " :" }, parts.join(", ")) };
    let title = if panel {
        tr("Aperçu")
    } else if heat + hot + unknown == 0 {
        if rooms.len() > 1 { tr("Il fait bon partout.") } else { tr("Il fait bon.") }
    } else if (heat + hot) * 2 <= rooms.len() {
        tr("Il fait bon.")
    } else if heat >= hot {
        tr("Ça chauffe.")
    } else {
        tr("Il fait chaud.")
    };
    (title, sub)
}

fn draw(r: &RoomSummary, trend: Option<&[Pt]>, w: f64, h: f64, wide: bool) -> Drawing {
    let l = look::room(r);
    let mut d = Drawing::new();
    // Sur téléphone, le fond et sa forme sont ceux de la vue.
    if !cfg!(any(target_os = "android", target_os = "ios")) {
        d.fill(Path::rounded_rect(Rect::new(0.0, 0.0, w, h), 28.0), l.background);
    }
    let small = w < 140.0;
    let x = if small { 14.0 } else { 20.0 };
    if let (true, Some(t)) = (wide, trend) {
        chart::sparkline(&mut d, Rect::new(w * 0.56, h * 0.24, w * 0.44 - 24.0, h * 0.5), t, l.detail, false, 4.0);
    }
    d.push_clip(Rect::new(0.0, 0.0, w - x * 0.7, h));
    let (name, temp) = if wide { (17.0, 56.0) } else if small { (13.0, 28.0) } else { (14.0, 36.0) };
    d.text_weighted(x, 18.0, r.room.name(), name, FontWeight::Semibold, l.ink, TextAlign::Start, TextBaseline::Top);
    d.text_weighted(x, h / 2.0 + 2.0, format!("{}°", format::t(r.room.temperature)), temp, FontWeight::Bold, l.ink, TextAlign::Start, TextBaseline::Middle);
    let state = format!("{}{}", look::sign(r.state), look::label(r.state));
    let line = match r.room.setpoint_value() {
        Some(sp) if !small => format!("{state}, {}°", format::t(Some(sp))),
        _ => state,
    };
    d.text_weighted(x, h - 16.0, line, if wide { 14.0 } else { 12.0 }, FontWeight::Semibold, l.detail, TextAlign::Start, TextBaseline::Bottom);
    d.pop_clip();
    if r.room.favorite && !small && !wide {
        star(&mut d, w - 24.0, 26.0, 7.0, l.detail);
    }
    let _ = theme::dark;
    d
}

fn star(d: &mut Drawing, cx: f64, cy: f64, r: f64, c: Color) {
    let mut p = Path::new();
    for i in 0..10 {
        let a = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
        let k = if i % 2 == 0 { r } else { r * 0.45 };
        let (x, y) = (cx + k * a.cos(), cy + k * a.sin());
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    d.fill(p, c);
}
