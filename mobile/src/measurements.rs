//! Mesures : les courbes de plusieurs salles, comparées sur une période.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::api::models::Point as ApiPoint;
use crate::app::{act, app, own, request, IOS};
use crate::chart::{self, LineChart};
use crate::colors::RoomState;
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, Group, Headline};
use crate::model::{summaries, Index};
use crate::{format, glass, look, theme, ui};

/// Au-delà, les courbes ne se distinguent plus sur un téléphone.
const MOST: usize = 6;

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("measurements", move |_| {
        // Rien n'est demandé au serveur avant que l'onglet soit ouvert.
        let me = Measurements::build(&n);
        let m = me.clone();
        Screen::new(tr("Mesures"), &me.root).on_appear(move || {
            m.shown.set(true);
            m.load()
        })
    });
    crate::room::register(&nav);
    let _ = nav.push("measurements");
    nav
}

struct Measurements {
    nav: Navigator,
    root: ScrollArea,
    head: Headline,
    rooms: RefCell<Vec<i64>>,
    days: Cell<i64>,
    chart: LineChart,
    figures: VBoxLayout,
    asked: Cell<u32>,
    shown: Cell<bool>,
}

impl Measurements {
    fn build(nav: &Navigator) -> Rc<Self> {
        let (root, body, head) = kit::titled(&tr("Mesures"), "");
        let me = Rc::new(Measurements {
            nav: nav.clone(),
            root,
            head,
            rooms: RefCell::default(),
            days: Cell::new(7),
            chart: LineChart::new(260),
            figures: VBoxLayout::with_spacing(8),
            asked: Cell::new(0),
            shown: Cell::new(false),
        });
        let m = me.clone();
        body.add_widget(&kit::choice(&[(1, tr("24 h")), (7, tr("7 j")), (30, tr("30 j")), (365, tr("1 an"))], &7, move |d| {
            m.days.set(d);
            m.load();
        }));
        let (card, v) = kit::block();
        v.add_widget(&me.chart);
        body.add_widget(&card);
        body.add_widget(&me.figures);
        let m = me.clone();
        app().set_actions("measurements", vec![act(StandardIcon::Filter, &tr("Choisir les salles"), move || m.choose())]);
        let m = me.clone();
        own(
            &me.root,
            app().tree_changed.connect(move |_| {
                if m.rooms.borrow().is_empty() && m.shown.get() {
                    m.load();
                }
            }),
        );
        let m = me.clone();
        own(&me.root, app().prefs_changed.connect(move |_| {
            if m.shown.get() {
                m.load();
            }
        }));
        me
    }

    /// Au départ : les favoris, sinon les premières salles.
    fn defaults(&self) {
        let Some(tree) = app().tree() else { return };
        let mut l = summaries(&tree);
        l.sort_by(|a, b| b.room.favorite.cmp(&a.room.favorite).then(format::cmp_names(&a.path, &b.path)).then(format::cmp_names(&a.room.name(), &b.room.name())));
        *self.rooms.borrow_mut() = l.iter().take(3).map(|r| r.room.id).collect();
    }

    fn choose(self: &Rc<Self>) {
        let Some(tree) = app().tree() else { return };
        let ix = Index::new(&tree);
        let picked = kit::chosen(self.rooms.borrow().iter().copied());
        let v = VBoxLayout::with_spacing(8);
        v.add_widget(&ui::dim(&tr1("Jusqu'à {0} salles.", MOST)));
        let mut places: Vec<_> = ix.rooms().into_iter().map(|r| (ix.path_text(r.id), r.name(), r.id)).collect();
        places.sort_by(|a, b| format::cmp_names(&a.0, &b.0).then(format::cmp_names(&a.1, &b.1)));
        let mut g = Group::new();
        for (path, name, id) in places {
            let (c, on) = (picked.clone(), picked.borrow().contains(&id));
            g.check(&name, &path, 0, on, move |on| kit::toggle(&c, id, on));
        }
        v.add_widget(&g.build());
        let me = self.clone();
        kit::dialog(&tr("Choisir les salles"), &v, &tr("Comparer"), move || {
            let n = picked.borrow().len();
            if n == 0 || n > MOST {
                app().toast(&tr1("Choisis entre 1 et {0} salles", MOST), Tone::Warning);
                return false;
            }
            *me.rooms.borrow_mut() = picked.borrow().iter().copied().collect();
            me.load();
            true
        });
    }

    fn load(self: &Rc<Self>) {
        if self.rooms.borrow().is_empty() {
            self.defaults();
        }
        let ids = self.rooms.borrow().clone();
        let Some(tree) = app().tree() else { return };
        let all = summaries(&tree);
        let rooms: Vec<_> = ids.iter().filter_map(|id| all.iter().find(|r| r.room.id == *id).cloned()).collect();
        self.head.set(&tr("Mesures"), &rooms.iter().map(|r| r.room.name()).collect::<Vec<_>>().join(", "));
        if rooms.is_empty() {
            return self.chart.set_empty_text(&tr("Aucune salle"));
        }
        let (me, turn) = (self.clone(), self.asked.get() + 1);
        self.asked.set(turn);
        self.chart.set_empty_text(&tr("Chargement…"));
        let end = chrono::Local::now();
        let start = end - chrono::Duration::days(self.days.get());
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        request(
            move |a| a.get::<HashMap<String, Vec<ApiPoint>>>("/climate/averages", &[("ids", list), ("start", format::instant(start)), ("end", format::instant(end)), ("points", "300".into())]),
            move |r| {
                if me.asked.get() != turn {
                    return;
                }
                me.chart.set_empty_text(&tr("Pas de mesure sur cette période."));
                me.figures.clear();
                let m = match r {
                    Ok(m) => m,
                    Err(e) => return app().error(&e),
                };
                let dark = theme::dark();
                me.chart.set_range(Some((start.timestamp_millis(), end.timestamp_millis())));
                let (mut series, mut lines) = (Vec::new(), Vec::new());
                for (i, room) in rooms.iter().enumerate() {
                    let points = m.get(&room.room.id.to_string()).map(|l| chart::points_of(l)).unwrap_or_default();
                    let color = chart::series_color(i, dark);
                    if let Some(s) = chart::stats(&points) {
                        lines.push((room.clone(), color, s, chart::in_target(&points, room.room.setpoint_value())));
                    }
                    series.push(chart::Series { width: 3.0, ..chart::Series::line(&room.room.name(), color, points) });
                }
                me.chart.set_series(series);
                me.figure(lines);
            },
        );
    }

    fn figure(&self, lines: Vec<(crate::model::RoomSummary, Color, chart::Stats, Option<f64>)>) {
        let mut g = Group::new();
        for (i, (room, color, s, target)) in lines.iter().enumerate() {
            let r = HBoxLayout::with_spacing(16);
            r.set_minimum_size(0, 56);
            if IOS {
                r.add_widget(&glass::swatch(room, *color));
            } else {
                r.add_widget(&swatch(i, *color));
            }
            let t = VBoxLayout::with_spacing(0);
            t.set_hexpand(true);
            t.set_valign(Align::Center);
            t.add_widget(&Label::styled(&room.room.name(), TextStyle::Heading));
            let mut detail = tr2("de {0}° à {1}°", format::t(Some(s.min)), format::t(Some(s.max)));
            if let Some(x) = target {
                detail += &format!(", {}", tr1("à la consigne {0} % du temps", format::num(x * 100.0, 0)));
            }
            let l = ui::dim(&detail);
            t.add_widget(&l);
            r.add_widget(&t);
            let a = Label::styled(&format!("{}°", format::t(Some(s.average))), TextStyle::Numeric);
            a.set_valign(Align::Center);
            r.add_widget(&a);
            let card = g.push(&r);
            let (nav, id) = (self.nav.clone(), room.room.id);
            card.on_click(move || {
                let _ = nav.push(&format!("room/{id}"));
            });
        }
        if !g.is_empty() {
            self.figures.add_widget(&kit::section(&tr("Moyennes de la période")));
            self.figures.add_widget(&g.build());
        }
        // La plus chaude et la plus froide
        if lines.len() > 1 {
            let by = |f: fn(f64, f64) -> bool| lines.iter().fold(None::<&(crate::model::RoomSummary, Color, chart::Stats, Option<f64>)>, |b, x| if b.is_none_or(|b| f(x.2.average, b.2.average)) { Some(x) } else { b });
            let row = HBoxLayout::with_spacing(8);
            row.set_homogeneous(true);
            for (title, best, state) in [(tr("La plus chaude"), by(|a, b| a > b), RoomState::TooHot), (tr("La plus froide"), by(|a, b| a < b), RoomState::Heating)] {
                let Some(b) = best else { continue };
                let l = look::state(state);
                let c = Card::new();
                c.set_background(Some(l.background));
                c.set_corner_radius(28);
                c.set_padding_margins(Margins { left: 20, top: 16, right: 16, bottom: 16 });
                let v = VBoxLayout::with_spacing(2);
                let t = Label::styled(&title, TextStyle::Caption);
                t.set_foreground(Some(l.detail));
                let n = Label::styled(&b.0.room.name(), TextStyle::Heading);
                n.set_foreground(Some(l.ink));
                n.set_word_wrap(true);
                v.add_widget(&t);
                v.add_widget(&n);
                c.set_layout(&v);
                c.set_hexpand(true);
                row.add_widget(&c);
            }
            self.figures.add_widget(&row);
        }
    }
}

/// Repère de couleur d'une courbe ; sa forme la distingue aussi.
fn swatch(i: usize, color: Color) -> Canvas {
    let c = Canvas::new();
    c.set_cursor(CursorShape::Default);
    c.set_minimum_size(36, 36);
    c.set_hexpand(false);
    c.set_valign(Align::Center);
    c.set_accessible_hidden(true);
    c.on_draw(move |w, h| {
        let (r, mut d) = (w.min(h) / 2.0, Drawing::new());
        let (cx, cy) = (w / 2.0, h / 2.0);
        let p = match i % 3 {
            0 => Path::circle(cx, cy, r),
            1 => Path::rounded_rect(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), 10.0),
            // Fleur à huit lobes, une des formes de Material 3 Expressive
            _ => {
                let n = 96;
                let pts: Vec<Point> = (0..=n)
                    .map(|k| {
                        let a = k as f64 / n as f64 * std::f64::consts::TAU;
                        let q = r * (0.92 + 0.08 * (a * 8.0).cos());
                        Point::new(cx + q * a.cos(), cy + q * a.sin())
                    })
                    .collect();
                Path::smooth(&pts)
            }
        };
        d.fill(p, color);
        d
    });
    c
}
