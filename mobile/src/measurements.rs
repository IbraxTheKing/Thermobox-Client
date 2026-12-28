//! Mesures : la courbe et les chiffres d'un élément, sur une période.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::api::models::{History, RoomKind};
use crate::app::{app, own, request};
use crate::chart::{self, LineChart};
use crate::i18n::tr;
use crate::model::Index;
use crate::{format, page, theme, ui};

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    nav.register("measurements", |_| {
        // Rien n'est demandé au serveur avant que l'onglet soit ouvert.
        let me = Measurements::build();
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

const DAYS: [i64; 4] = [1, 7, 30, 365];

struct Measurements {
    root: ScrollArea,
    choice: ComboBox,
    ids: RefCell<Vec<i64>>,
    days: Cell<i64>,
    chart: LineChart,
    figures: VBoxLayout,
    asked: Cell<u32>,
    shown: Cell<bool>,
}

impl Measurements {
    fn build() -> Rc<Self> {
        let (root, body) = page(&tr("Mesures"), "");
        let choice = ComboBox::new(&[]);
        choice.set_accessible_name(&tr("Salle"));
        body.add_widget(&choice);
        let seg = SegmentedControl::new(&[&tr("24 h"), &tr("7 j"), &tr("30 j"), &tr("1 an")]);
        seg.set_current_index(Some(1));
        body.add_widget(&seg);
        let (card, v) = ui::panel("");
        let chart = LineChart::new(280);
        v.add_widget(&chart);
        body.add_widget(&card);
        let figures = VBoxLayout::with_spacing(14);
        body.add_widget(&figures);
        let me = Rc::new(Measurements { root, choice, ids: RefCell::default(), days: Cell::new(7), chart, figures, asked: Cell::new(0), shown: Cell::new(false) });
        me.fill();
        let m = me.clone();
        own(&me.root, app().tree_changed.connect(move |_| m.fill()));
        let m = me.clone();
        me.choice.current_index_changed().connect(move |_| m.load());
        let m = me.clone();
        seg.current_index_changed().connect(move |i| {
            m.days.set(DAYS[i.unwrap_or(1)]);
            m.load();
        });
        me
    }

    /// Les éléments, avec leur chemin ; reconstruits seulement s'ils changent.
    fn fill(self: &Rc<Self>) {
        let Some(tree) = app().tree() else { return };
        let ix = Index::new(&tree);
        let mut list: Vec<(String, i64)> = tree
            .nodes
            .iter()
            .filter(|n| n.kind != RoomKind::Device)
            .map(|n| (n.id, ix.path_text(n.id), n.name()))
            .map(|(id, p, n)| (if p.is_empty() { n } else { format!("{p} › {n}") }, id))
            .collect();
        list.sort_by(|a, b| format::cmp_names(&a.0, &b.0));
        let ids: Vec<i64> = list.iter().map(|x| x.1).collect();
        if *self.ids.borrow() == ids {
            return;
        }
        let before = self.choice.current_index().and_then(|i| self.ids.borrow().get(i).copied());
        *self.ids.borrow_mut() = ids.clone();
        self.choice.set_items(&list.iter().map(|x| x.0.as_str()).collect::<Vec<_>>());
        let at = before.and_then(|b| ids.iter().position(|x| *x == b)).unwrap_or(0);
        if !ids.is_empty() {
            self.choice.set_current_index(Some(at));
            if before.is_none() && self.shown.get() {
                self.load();
            }
        }
    }

    fn load(self: &Rc<Self>) {
        let Some(id) = self.choice.current_index().and_then(|i| self.ids.borrow().get(i).copied()) else { return };
        let (me, turn) = (self.clone(), self.asked.get() + 1);
        self.asked.set(turn);
        self.chart.set_empty_text(&tr("Chargement…"));
        let end = chrono::Local::now();
        let start = end - chrono::Duration::days(self.days.get());
        request(
            move |a| a.get::<History>(&format!("/climate/{id}/history"), &[("start", format::instant(start)), ("end", format::instant(end)), ("points", "300".into())]),
            move |r| {
                if me.asked.get() != turn {
                    return;
                }
                me.chart.set_empty_text(&tr("Pas de mesure sur cette période."));
                me.figures.clear();
                let h = match r {
                    Ok(h) => h,
                    Err(e) => return app().error(&e),
                };
                let dark = theme::dark();
                let points = chart::points_of(&h.average);
                me.chart.set_range(Some((start.timestamp_millis(), end.timestamp_millis())));
                let mut series: Vec<chart::Series> = Vec::new();
                if h.rooms.len() > 1 {
                    // Au-delà, un écran de téléphone ne se lit plus
                    for (i, s) in h.rooms.iter().take(4).enumerate() {
                        series.push(chart::Series::line(&s.name.clone().unwrap_or_default(), chart::series_color(i, dark), chart::points_of(&s.points)));
                    }
                }
                series.push(chart::Series { width: 2.5, ..chart::Series::line(&tr("Moyenne"), chart::average_color(dark), points.clone()) });
                if !h.setpoints.is_empty() {
                    series.push(chart::setpoint_series(chart::points_of(&h.setpoints), dark));
                }
                me.chart.set_series(series);
                if let Some(s) = chart::stats(&points) {
                    let (card, v) = ui::panel(&tr("En chiffres"));
                    for (l, x) in [(tr("Moyenne"), s.average), (tr("Minimum"), s.min), (tr("Maximum"), s.max)] {
                        let r = HBoxLayout::with_spacing(8);
                        let t = Label::new(&l);
                        t.set_hexpand(true);
                        r.add_widget(&t);
                        r.add_widget(&Label::styled(&format::with_symbol(Some(x)), TextStyle::Strong));
                        v.add_widget(&r);
                    }
                    me.figures.add_widget(&card);
                }
            },
        );
    }
}
