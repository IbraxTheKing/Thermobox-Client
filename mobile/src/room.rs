//! Une salle, un étage ou un bâtiment : température, consigne, courbe, ce
//! qu'il contient. `room/<id>`, dans la pile de chaque onglet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::api::models::{DetailElement, EffectiveSetpoint, History, RoomKind, SetpointSending};
use crate::app::{app, call, own, request};
use crate::chart::{self, LineChart};
use crate::colors::RoomState;
use crate::i18n::{tr, tr1, tr2};
use crate::{format, row, titled, theme, ui};

pub fn register(nav: &Navigator) {
    let n = nav.clone();
    nav.register("room", move |id| {
        let id = id.parse().unwrap_or(0);
        let name = app().tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).map(|n| n.name())).unwrap_or_default();
        Screen::new(&name, &RoomPage::build(&n, id, &name))
    });
}

struct RoomPage {
    nav: Navigator,
    id: i64,
    title: Label,
    top: VBoxLayout,
    inside: VBoxLayout,
    chart: LineChart,
    days: Cell<i64>,
    /// La consigne choisie, pas encore envoyée.
    chosen: Cell<Option<f64>>,
    detail: RefCell<Option<DetailElement>>,
}

const DAYS: [i64; 3] = [1, 7, 30];

impl RoomPage {
    fn build(nav: &Navigator, id: i64, name: &str) -> ScrollArea {
        let path = app().tree().map(|t| crate::model::Index::new(&t).path_text(id)).unwrap_or_default();
        let (root, body, title) = titled(name, &path);
        let top = VBoxLayout::with_spacing(14);
        top.add_widget(&ui::loading(&tr("Chargement…")));
        body.add_widget(&top);
        let (card, v) = ui::panel(&tr("Historique"));
        let seg = SegmentedControl::new(&[&tr("24 h"), &tr("7 j"), &tr("30 j")]);
        seg.set_current_index(Some(0));
        v.add_widget(&seg);
        let chart = LineChart::new(220);
        chart.set_empty_text(&tr("Chargement…"));
        v.add_widget(&chart);
        body.add_widget(&card);
        let inside = VBoxLayout::with_spacing(14);
        body.add_widget(&inside);
        let me = Rc::new(RoomPage { nav: nav.clone(), id, title, top, inside, chart, days: Cell::new(1), chosen: Cell::new(None), detail: RefCell::default() });
        let m = me.clone();
        seg.current_index_changed().connect(move |i| {
            m.days.set(DAYS[i.unwrap_or(0)]);
            m.load_history();
        });
        let m = me.clone();
        own(&root, app().tree_changed.connect(move |_| m.load()));
        me.load();
        me.load_history();
        root
    }

    fn load(self: &Rc<Self>) {
        let (me, id) = (self.clone(), self.id);
        request(
            move |a| a.get::<DetailElement>(&format!("/hierarchy/elements/{id}"), &[]),
            move |r| match r {
                Ok(d) => {
                    if me.detail.borrow().as_ref() != Some(&d) {
                        *me.detail.borrow_mut() = Some(d);
                        me.render();
                    }
                }
                Err(e) => {
                    me.top.clear();
                    me.top.add_widget(&ui::message(&tr("Salle indisponible"), &e.message, Tone::Warning));
                }
            },
        );
    }

    fn render(self: &Rc<Self>) {
        let Some(d) = self.detail.borrow().clone() else { return };
        let e = &d.element;
        self.title.set_text(e.name());
        self.top.clear();
        let (card, v) = ui::panel("");
        let line = HBoxLayout::with_spacing(10);
        let t = Label::styled(&format!("{}°", format::t(e.temperature)), TextStyle::Display);
        t.set_hexpand(true);
        line.add_widget(&t);
        let state = RoomState::of(e.temperature, e.setpoint_value());
        let b = Badge::new(&state.label(), state.tone());
        b.set_valign(Align::Center);
        line.add_widget(&b);
        v.add_widget(&line);
        if let Some(at) = e.last_measurement.as_deref().and_then(format::parse_str) {
            v.add_widget(&ui::dim(&tr1("Mesuré {0}", format::ago(Some(at)))));
        }
        if let Some(sp) = &e.setpoint {
            let from = match (&sp.source_name, sp.inherited) {
                (Some(n), true) => tr2("Consigne {0}, celle de {1}", format::with_symbol(sp.value), n),
                _ => tr1("Consigne {0}", format::with_symbol(sp.value)),
            };
            v.add_widget(&ui::dim(&from));
        }
        self.top.add_widget(&card);
        let manager = app().session().map(|s| s.manager()).unwrap_or(false);
        if manager && e.kind != RoomKind::Device && e.accessible {
            self.top.add_widget(&self.setpoint(e.setpoint_value()));
        }

        self.inside.clear();
        if !d.children.is_empty() {
            let (card, v) = ui::panel(&tr("Contient"));
            for c in &d.children {
                let (nav, id) = (self.nav.clone(), c.id);
                let temp = d.rooms.iter().find(|r| r.id == id).and_then(|r| r.temperature);
                let detail = if temp.is_some() { format::with_symbol(temp) } else { c.kind.label() };
                let go: Option<Box<dyn Fn()>> = (c.kind != RoomKind::Device).then(|| {
                    Box::new(move || {
                        let _ = nav.push(&format!("room/{id}"));
                    }) as Box<dyn Fn()>
                });
                v.add_widget(&row(c.kind.icon(), &c.name.clone().unwrap_or_default(), &detail, go));
            }
            self.inside.add_widget(&card);
        }
        if !d.measurements.is_empty() {
            let (card, v) = ui::panel(&tr("Boîtiers"));
            for m in &d.measurements {
                let when = m.date.as_deref().and_then(format::parse_str);
                v.add_widget(&row(StandardIcon::Wifi, &m.name.clone().unwrap_or_default(), &format!("{} · {}", format::with_symbol(m.value), format::ago(when)), None));
            }
            self.inside.add_widget(&card);
        }
    }

    /// − 21,0° + et « Régler ».
    fn setpoint(self: &Rc<Self>, now: Option<f64>) -> impl Widget {
        let (card, v) = ui::panel(&tr("Régler la consigne"));
        let (lo, hi) = app().limits.borrow().as_ref().map(|l| (l.setpoint.min, l.setpoint.max)).unwrap_or((5.0, 35.0));
        let value = Rc::new(Cell::new(self.chosen.get().or(now).unwrap_or(20.0)));
        let line = HBoxLayout::with_spacing(12);
        let less = ui::icon_button(StandardIcon::Remove, &tr("Moins"));
        let more = ui::icon_button(StandardIcon::Add, &tr("Plus"));
        for b in [&less, &more] {
            b.set_style(ButtonStyle::Tonal);
            b.set_minimum_size(56, 48);
            b.set_valign(Align::Center);
        }
        let shown = Label::styled(&format::with_symbol(Some(value.get())), TextStyle::Title);
        shown.set_hexpand(true);
        shown.set_halign(Align::Center);
        shown.set_valign(Align::Center);
        line.add_widget(&less);
        line.add_widget(&shown);
        line.add_widget(&more);
        v.add_widget(&line);
        let send = PushButton::new(&tr("Régler"));
        send.set_style(ButtonStyle::Accent);
        send.set_enabled(self.chosen.get().is_some());
        v.add_widget(&send);
        for (b, sign) in [(less, -1.0), (more, 1.0)] {
            let (value, shown, send, me) = (value.clone(), shown.clone(), send.clone(), self.clone());
            b.clicked().connect(move |_| {
                // Un demi-degré de l'unité affichée (°C ou °F)
                let step = format::setpoint_step();
                let x = (format::from_celsius(value.get()) / step).round() * step + sign * step;
                let c = format::to_celsius(x).clamp(lo, hi);
                value.set(c);
                me.chosen.set(Some(c));
                shown.set_text(format::with_symbol(Some(c)));
                send.set_enabled(true);
            });
        }
        let me = self.clone();
        send.clicked().connect(move |_| me.send((value.get() * 10.0).round() / 10.0));
        card
    }

    fn send(self: &Rc<Self>, celsius: f64) {
        let (me, id) = (self.clone(), self.id);
        call(
            move |a| a.put::<_, SetpointSending>(&format!("/climate/{id}/setpoint"), &serde_json::json!({ "value": celsius, "force": false })),
            move |r| {
                let a = app();
                let title = tr2("Consigne de {0} {1} enregistrée", format::t(Some(celsius)), format::symbol());
                if r.failures.is_empty() {
                    a.toast(&title, Tone::Success);
                } else {
                    let f = r.failures.iter().map(|x| x.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ");
                    a.toast(&format!("{title}. {}", tr1("Non transmise à : {0}", f)), Tone::Warning);
                }
                me.chosen.set(None);
                a.patch_node(id, |n| n.setpoint = Some(EffectiveSetpoint { value: Some(celsius), ..Default::default() }));
                a.reload_tree();
            },
        );
    }

    fn load_history(self: &Rc<Self>) {
        let (me, id, days) = (self.clone(), self.id, self.days.get());
        let end = chrono::Local::now();
        let start = end - chrono::Duration::days(days);
        request(
            move |a| a.get::<History>(&format!("/climate/{id}/history"), &[("start", format::instant(start)), ("end", format::instant(end)), ("points", "200".into())]),
            move |r| {
                if me.days.get() != days {
                    return;
                }
                me.chart.set_empty_text(&tr("Pas de mesure sur cette période."));
                let Ok(h) = r else { return me.chart.set_series(Vec::new()) };
                let dark = theme::dark();
                let mut series = vec![chart::Series::line(&tr("Température"), chart::average_color(dark), chart::points_of(&h.average))];
                if !h.setpoints.is_empty() {
                    series.push(chart::setpoint_series(chart::points_of(&h.setpoints), dark));
                }
                me.chart.set_range(Some((start.timestamp_millis(), end.timestamp_millis())));
                me.chart.set_series(series);
            },
        );
    }
}
