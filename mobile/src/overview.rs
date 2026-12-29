//! Aperçu : les salles en tuiles, par bâtiment, les favoris d'abord.
//!
//! Une tuile est **un** widget qui se dessine (nom, température, état), pas
//! une dizaine : c'est ce qui tient en mémoire des centaines de salles.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::app::{app, own};
use crate::colors::{delta_color, room_color, tint_soft, tint_strong, RoomState};
use crate::i18n::{tr, tr1};
use crate::model::{summaries, RoomSummary};
use crate::{format, page, theme, ui};

/// Tuiles construites d'office ; les suivantes à la demande.
const FIRST: usize = 60;

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("overview", move |_| {
        let a = app();
        let name = a.session().map(|s| a.server_label(&s.api.base)).unwrap_or_else(|| tr("Aperçu"));
        Screen::new(name, &Overview::build(&n))
    });
    crate::room::register(&nav);
    let _ = nav.push("overview");
    if let Some(r) = std::env::args().skip_while(|a| a != "--room").nth(1) {
        let _ = nav.push(&format!("room/{r}"));
    }
    nav
}

type Tile = (Canvas, Rc<RefCell<RoomSummary>>);

struct Overview {
    nav: Navigator,
    list: VBoxLayout,
    state: Label,
    search: LineEdit,
    limit: Cell<usize>,
    /// Ce qui est construit : reconstruit seulement si les salles changent.
    shape: RefCell<Vec<(i64, bool)>>,
    tiles: RefCell<HashMap<i64, Vec<Tile>>>,
}

impl Overview {
    fn build(nav: &Navigator) -> ScrollArea {
        let a = app();
        let (root, body) = page("");
        let state = ui::dim(&tr("Chargement…"));
        body.add_widget(&state);
        let search = LineEdit::search();
        search.set_placeholder_text(&tr("Rechercher une salle…"));
        body.add_widget(&search);
        let list = VBoxLayout::with_spacing(10);
        body.add_widget(&list);
        let me = Rc::new(Overview {
            nav: nav.clone(),
            list,
            state,
            search: search.clone(),
            limit: Cell::new(FIRST),
            shape: RefCell::default(),
            tiles: RefCell::default(),
        });
        let m = me.clone();
        own(&root, a.tree_changed.connect(move |_| m.render()));
        let m = me.clone();
        own(&root, a.prefs_changed.connect(move |_| m.rebuild()));
        let m = me.clone();
        // Rotation, écran partagé : la largeur des tuiles suit.
        let width = Cell::new(tile_width());
        own(
            &root,
            a.info.changed().connect(move |_| {
                if width.replace(tile_width()) != tile_width() {
                    m.rebuild();
                }
            }),
        );
        let m = me.clone();
        search.text_changed().connect(move |_| m.render());
        me.render();
        root
    }

    fn rebuild(self: &Rc<Self>) {
        self.shape.borrow_mut().clear();
        self.render();
    }

    fn render(self: &Rc<Self>) {
        let Some(tree) = app().tree() else { return };
        let mut rooms = summaries(&tree);
        self.state.set_text(headline(&rooms));
        let words = self.search.text();
        if !words.trim().is_empty() {
            rooms.retain(|r| format::matches(&format!("{} {}", r.room.name(), r.path), &words));
        }
        // Favoris, puis chaque bâtiment
        let mut sections: Vec<(String, Vec<RoomSummary>)> = Vec::new();
        let fav: Vec<_> = rooms.iter().filter(|r| r.room.favorite).cloned().collect();
        if !fav.is_empty() {
            sections.push((tr("Favoris"), fav));
        }
        rooms.sort_by(|a, b| {
            let k = |r: &RoomSummary| (r.building.clone().map(|b| b.1).unwrap_or_default(), r.floor.clone().map(|f| f.1).unwrap_or_default());
            let ((ab, af), (bb, bf)) = (k(a), k(b));
            format::cmp_names(&ab, &bb).then(format::cmp_names(&af, &bf)).then(format::cmp_names(&a.room.name(), &b.room.name()))
        });
        for r in rooms.into_iter().filter(|r| !r.room.favorite) {
            let name = r.building.clone().map(|b| b.1).unwrap_or_else(|| tr("Sans bâtiment"));
            match sections.last_mut() {
                Some((n, l)) if *n == name => l.push(r),
                _ => sections.push((name, vec![r])),
            }
        }
        let shape: Vec<(i64, bool)> = sections.iter().flat_map(|(_, l)| l.iter().map(|r| (r.room.id, r.room.favorite))).collect();
        if shape == *self.shape.borrow() && !shape.is_empty() {
            let tiles = self.tiles.borrow();
            for (c, data) in sections.iter().flat_map(|s| &s.1).filter_map(|r| tiles.get(&r.room.id).map(|t| (t, r))).flat_map(|(t, r)| t.iter().map(move |t| (t, r))) {
                if *c.1.borrow() != *data {
                    *c.1.borrow_mut() = data.clone();
                    c.0.update();
                }
            }
            return;
        }
        self.list.clear();
        self.tiles.borrow_mut().clear();
        *self.shape.borrow_mut() = shape.clone();
        if shape.is_empty() {
            self.list.add_widget(&ui::empty_state(StandardIcon::Home, &tr("Aucune salle"), &if words.trim().is_empty() { tr("Aucune salle ne t'est ouverte sur ce serveur.") } else { String::new() }));
            return;
        }
        let mut left = self.limit.get();
        for (name, rooms) in sections {
            if left == 0 {
                break;
            }
            self.list.add_widget(&Label::styled(&name, TextStyle::Title));
            let flow = FlowLayout::new();
            flow.set_spacing(10);
            flow.set_item_width(tile_width());
            for r in rooms.into_iter().take(left) {
                left -= 1;
                flow.add_widget(&self.tile(r));
            }
            self.list.add_widget(&flow);
        }
        let rest = shape.len().saturating_sub(self.limit.get());
        if rest > 0 {
            let more = PushButton::new(&tr1("Afficher la suite ({0} salles)", rest));
            let me = self.clone();
            more.clicked().connect(move |_| {
                me.limit.set(me.limit.get() + FIRST);
                // Après le clic : le bouton lui-même va disparaître.
                let me = me.clone();
                Timer::single_shot(0, move || me.rebuild());
            });
            self.list.add_widget(&more);
        }
    }

    fn tile(&self, r: RoomSummary) -> VBoxLayout {
        let c = Canvas::new();
        c.set_minimum_size(tile_width(), 112);
        c.set_hexpand(true);
        c.set_vexpand(true);
        c.set_corner_radius(12);
        let id = r.room.id;
        c.set_accessible_name(&format!("{}, {}", r.room.name(), format::with_symbol(r.room.temperature)));
        let data = Rc::new(RefCell::new(r));
        let d = data.clone();
        c.on_draw(move |w, h| draw(&d.borrow(), w, h));
        let nav = self.nav.clone();
        c.on_click(move || {
            let _ = nav.push(&format!("room/{id}"));
        });
        self.tiles.borrow_mut().entry(id).or_default().push((c.clone(), data));
        // La grille impose la largeur de ses éléments et oublie leur hauteur :
        // une boîte garde celle de la tuile.
        let cell = VBoxLayout::new();
        cell.add_widget(&c);
        cell
    }
}

/// Deux colonnes sur un téléphone, davantage sur une tablette.
fn tile_width() -> i32 {
    let a = app();
    let w = match a.info.metrics().width as i32 {
        0 => a.win.width(),
        w => w,
    };
    let w = (w - 32).max(200);
    let n = (w / 170).max(2);
    (w - 10 * (n - 1)) / n
}

fn headline(rooms: &[RoomSummary]) -> String {
    let heat = rooms.iter().filter(|r| r.state == RoomState::Heating).count();
    let hot = rooms.iter().filter(|r| r.state == RoomState::TooHot).count();
    let mut t = format::plural(rooms.len(), &tr("salle"), &tr("salles"));
    if heat > 0 {
        t += &format!(" · {}", tr1("{0} en chauffe", heat));
    }
    if hot > 0 {
        t += &format!(" · {}", tr1("{0} trop chaude(s)", hot));
    }
    t
}

fn draw(r: &RoomSummary, w: f64, h: f64) -> Drawing {
    let dark = theme::dark();
    let a = app();
    let p = a.prefs.borrow();
    let panel = *a.style.borrow() == "panel";
    let base = if dark { Color::hex("#1f1f1f") } else { Color::hex("#ffffff") };
    let col = room_color(r.room.temperature, r.room.setpoint_value(), panel || p.home_colors == "delta", p.tolerance);
    let (bg, ink, strong) = if panel {
        let c = delta_color(r.delta, dark, p.tolerance);
        (c.background, c.text, c.text)
    } else {
        (tint_soft(col, base, dark), if dark { Color::hex("#eef2f0") } else { Color::hex("#1b1b1b") }, tint_strong(col, dark))
    };
    let mut d = Drawing::new();
    d.fill(Path::rounded_rect(Rect::new(0.0, 0.0, w, h), 12.0), bg);
    d.push_clip(Rect::new(0.0, 0.0, w - 10.0, h));
    d.text_weighted(14.0, 13.0, r.room.name(), 14.0, FontWeight::Semibold, ink, TextAlign::Start, TextBaseline::Top);
    d.text(14.0, 34.0, format!("{}°", format::t(r.room.temperature)), 34.0, ink, TextAlign::Start, TextBaseline::Top);
    let state = match r.state {
        RoomState::Stable => tr("Confortable"),
        RoomState::Heating => tr("Chauffe"),
        RoomState::TooHot => tr("Un peu chaud"),
        RoomState::Unknown => tr("Pas de mesure"),
    };
    let line = match r.room.setpoint_value() {
        Some(sp) => format!("{state} · {}°", format::t(Some(sp))),
        None => state,
    };
    d.text_weighted(14.0, h - 13.0, line, 12.0, FontWeight::Semibold, strong, TextAlign::Start, TextBaseline::Bottom);
    d.pop_clip();
    d
}
