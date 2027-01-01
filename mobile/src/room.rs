//! Une salle, un étage, un bâtiment ou un boîtier : température et consigne
//! sur un cadran, courbe, boîtiers, ce qu'il contient, photo, qui le voit.
//! `room/<id>`, dans la pile de chaque onglet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};

use crate::api::models::{Access, DetailElement, EffectiveSetpoint, Group as AccessGroup, History, RoomKind, SetpointSending, User, UserRole};
use crate::app::{act, app, call, more, own, request, Act, OrToast, IOS};
use crate::chart::{self, LineChart};
use crate::colors::RoomState;
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, Group, Headline};
use crate::{format, glass, look, theme, ui};

pub fn register(nav: &Navigator) {
    let n = nav.clone();
    nav.register("room", move |id| {
        let id = id.parse().unwrap_or(0);
        let name = app().tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).map(|n| n.name())).unwrap_or_default();
        Screen::new(&name, &RoomPage::build(&n, id, &name))
    });
    crate::manage::register_forms(nav);
}

struct RoomPage {
    nav: Navigator,
    id: i64,
    head: Headline,
    photo: VBoxLayout,
    top: VBoxLayout,
    /// Sous le cadran. iOS : hors de la photo, où `top` est posé.
    below: VBoxLayout,
    state: Cell<RoomState>,
    /// Photo et état affichés : la page n'est refaite que s'ils changent.
    shown: Cell<Option<(Option<i64>, RoomState)>>,
    inside: VBoxLayout,
    log: VBoxLayout,
    chart: LineChart,
    days: Cell<i64>,
    /// La consigne choisie, pas encore envoyée.
    chosen: Cell<Option<f64>>,
    force: Cell<bool>,
    detail: RefCell<Option<DetailElement>>,
}

impl RoomPage {
    fn build(nav: &Navigator, id: i64, name: &str) -> ui::Any {
        let path = app().tree().map(|t| crate::model::Index::new(&t).path_text(id)).unwrap_or_default();
        let (root, body, head, photo, top) = if IOS {
            let l = glass::room_layout();
            l.front.add_widget(&glass::title(name, &path));
            (ui::any(&l.root), l.body, Headline::new(name, &path), l.back, l.front)
        } else {
            let (root, body, head) = kit::titled(name, &path);
            let (photo, top) = (VBoxLayout::new(), VBoxLayout::with_spacing(12));
            body.add_widget(&photo);
            top.add_widget(&ui::loading(&tr("Chargement…")));
            body.add_widget(&top);
            (ui::any(&root), body, head, photo, top)
        };
        let below = VBoxLayout::with_spacing(12);
        body.add_widget(&below);
        // Sans titre dans la page : gardé pour `set`, et détruit avec elle
        if IOS {
            head.root.set_visible(false);
            body.add_widget(&head.root);
        }
        let (card, v) = kit::block();
        let me = Rc::new(RoomPage {
            nav: nav.clone(),
            id,
            head,
            photo,
            top,
            below,
            state: Cell::new(RoomState::Unknown),
            shown: Cell::new(None),
            inside: VBoxLayout::with_spacing(8),
            log: VBoxLayout::with_spacing(8),
            chart: LineChart::new(210),
            days: Cell::new(1),
            chosen: Cell::new(None),
            force: Cell::new(false),
            detail: RefCell::default(),
        });
        let m = me.clone();
        v.add_widget(&kit::choice(&[(1, tr("24 h")), (7, tr("7 j")), (30, tr("30 j")), (365, tr("1 an"))], &1, move |d| {
            m.days.set(d);
            m.load_history();
        }));
        me.chart.set_empty_text(&tr("Chargement…"));
        v.add_widget(&me.chart);
        body.add_widget(&card);
        body.add_widget(&me.inside);
        body.add_widget(&me.log);
        let m = me.clone();
        own(&root, app().tree_changed.connect(move |_| {
            // Page ouverte avant que l'arbre soit là : ses actions et sa photo
            m.actions();
            m.load()
        }));
        me.actions();
        me.load();
        me.load_history();
        root
    }

    fn actions(self: &Rc<Self>) {
        let a = app();
        let id = self.id;
        let Some(node) = a.tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).cloned()) else { return };
        let s = a.session();
        let (admin, manager) = (s.as_ref().is_some_and(|s| s.admin()), s.as_ref().is_some_and(|s| s.manager()));
        let mut l: Vec<Act> = Vec::new();
        if node.kind == RoomKind::Room {
            let (icon, t) = if node.favorite { (StandardIcon::StarFilled, tr("Retirer des favoris")) } else { (StandardIcon::Star, tr("Ajouter aux favoris")) };
            l.push(act(icon, &t, move || app().toggle_favorite(id)));
        }
        if manager {
            let n = self.nav.clone();
            l.push(more(StandardIcon::Edit, &tr("Modifier ou déplacer"), move || {
                let _ = n.push(&format!("element/{id}"));
            }));
        }
        if manager && node.kind != RoomKind::Device {
            let m = self.clone();
            l.push(more(StandardIcon::Photo, &if node.image.is_some() { tr("Changer la photo") } else { tr("Ajouter une photo") }, move || m.upload()));
            if node.image.is_some() {
                l.push(more(StandardIcon::Delete, &tr("Retirer la photo"), move || remove_photo(id)));
            }
        }
        if admin && node.kind != RoomKind::Device {
            let name = node.name();
            l.push(more(StandardIcon::Users, &tr("Qui le voit"), move || viewers(id, &name)));
        }
        a.set_actions(&format!("room/{id}"), l);
        self.show_photo(node.image);
    }

    fn show_photo(&self, version: Option<i64>) {
        let shown = Some((version, self.state.get()));
        if self.shown.replace(shown) == shown {
            return;
        }
        if IOS {
            return glass::backdrop(&self.photo, self.id, version, self.state.get());
        }
        self.photo.clear();
        let Some(v) = version else { return };
        let holder = self.photo.clone();
        ui::room_photo(self.id, v, 720, 320, move |img| {
            let i = ui::image_view(&img, 0, 150);
            i.set_corner_radius(28);
            i.set_accessible_hidden(true);
            holder.clear();
            holder.add_widget(&i);
        });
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
                        me.actions();
                    }
                }
                Err(e) => {
                    me.top.clear();
                    me.below.clear();
                    me.below.add_widget(&ui::message(&tr("Salle indisponible"), &e.message, Tone::Warning));
                }
            },
        );
    }

    fn render(self: &Rc<Self>) {
        let Some(d) = self.detail.borrow().clone() else { return };
        let e = &d.element;
        let path = d.ancestors.iter().filter_map(|a| a.name.clone()).collect::<Vec<_>>().join(" › ");
        let path = if path.is_empty() { e.kind.label() } else { path };
        self.head.set(&e.name(), &path);
        self.top.clear();
        self.below.clear();
        if IOS {
            self.top.add_widget(&glass::title(&e.name(), &path));
        }
        let state = RoomState::of(e.temperature, e.setpoint_value());
        self.state.set(state);
        let manager = app().session().is_some_and(|s| s.manager()) && e.kind != RoomKind::Device && e.accessible;
        self.dial(&d, state, manager);
        if e.kind == RoomKind::Device && e.parent_id.is_none() {
            self.below.add_widget(&ui::message(&tr("Non rattaché"), &tr("Ses mesures compteront dans la salle choisie et il recevra sa consigne."), Tone::Warning));
        }

        self.inside.clear();
        if !d.measurements.is_empty() && e.kind != RoomKind::Device {
            self.inside.add_widget(&kit::section(&tr("Boîtiers")));
            let mut g = Group::new();
            for m in &d.measurements {
                let when = m.date.as_deref().and_then(format::parse_str);
                let (nav, id) = (self.nav.clone(), m.id);
                g.go(StandardIcon::Wifi, &m.name.clone().unwrap_or_default(), &format!("{}, {}", format::with_symbol(m.value), format::ago(when)), move || {
                    let _ = nav.push(&format!("room/{id}"));
                });
            }
            self.inside.add_widget(&g.build());
        }
        let children: Vec<_> = d.children.iter().filter(|c| c.kind != RoomKind::Device).collect();
        if !children.is_empty() {
            self.inside.add_widget(&kit::section(&tr("Contient")));
            let mut g = Group::new();
            for c in children {
                let (nav, id) = (self.nav.clone(), c.id);
                let temp = d.rooms.iter().find(|r| r.id == id).and_then(|r| r.temperature);
                let detail = if temp.is_some() { format::with_symbol(temp) } else { c.kind.label() };
                g.go(c.kind.icon(), &c.name.clone().unwrap_or_default(), &detail, move || {
                    let _ = nav.push(&format!("room/{id}"));
                });
            }
            self.inside.add_widget(&g.build());
        }
    }

    /// Cadran : la mesure au milieu, la consigne sur l'arc ; − et + dessous.
    fn dial(self: &Rc<Self>, d: &DetailElement, state: RoomState, manager: bool) {
        let e = &d.element;
        let now = e.setpoint_value();
        let (lo, hi) = app().limits.borrow().as_ref().map(|l| (l.setpoint.min, l.setpoint.max)).unwrap_or((5.0, 30.0));
        let value = Rc::new(Cell::new(self.chosen.get().or(now)));
        let c = Canvas::new();
        c.set_cursor(CursorShape::Default);
        c.set_minimum_size(260, 236);
        c.set_hexpand(true);
        c.set_accessible_name(&format!("{}, {}", format::with_symbol(e.temperature), look::label(state)));
        let (v, temp) = (value.clone(), e.temperature);
        c.on_draw(move |w, h| {
            let f = if IOS { glass::draw_dial } else { draw_dial };
            f(w, h, temp, v.get(), state, lo, hi)
        });
        if IOS {
            self.top.add_widget(&glass::disc(&c));
        } else {
            self.top.add_widget(&c);
        }
        let mut about = Vec::new();
        if let Some(at) = e.last_measurement.as_deref().and_then(format::parse_str) {
            about.push(tr1("Mesuré {0}", format::ago(Some(at))));
        }
        if let Some((n, true)) = e.setpoint.as_ref().map(|s| (s.source_name.clone().unwrap_or_default(), s.inherited)) {
            about.push(tr1("consigne de {0}", n));
        }
        if !about.is_empty() {
            let l = Label::styled(&about.join(", "), TextStyle::Body);
            l.set_tone(Tone::Dim);
            l.set_halign(Align::Center);
            if IOS { &self.below } else { &self.top }.add_widget(&l);
        }
        if !manager {
            return;
        }
        let line = HBoxLayout::with_spacing(8);
        let less = ui::icon_button(StandardIcon::Remove, &tr("Baisser la consigne"));
        let plus = ui::icon_button(StandardIcon::Add, &tr("Augmenter la consigne"));
        for b in [&less, &plus] {
            b.set_style(ButtonStyle::Tonal);
            b.add_native_class("medium");
            if IOS {
                glass::round_button(b);
            } else {
                b.set_corner_radius(18);
            }
        }
        let text = |v: Option<f64>| match v {
            Some(v) => tr1("Régler sur {0}", format::with_symbol(Some(v))),
            None => tr("Régler la consigne"),
        };
        let send = kit::main_button(&text(value.get()));
        send.set_enabled(self.chosen.get().is_some());
        line.add_widget(&less);
        if IOS {
            line.add_widget(&glass::send_button(&send));
        } else {
            line.add_widget(&send);
        }
        line.add_widget(&plus);
        self.top.add_widget(&line);
        for (b, sign) in [(less, -1.0), (plus, 1.0)] {
            let (value, send, me, c) = (value.clone(), send.clone(), self.clone(), c.clone());
            b.clicked().connect(move |_| {
                // Un demi-degré de l'unité affichée (°C ou °F)
                let step = format::setpoint_step();
                let x = (format::from_celsius(value.get().unwrap_or(20.0)) / step).round() * step + sign * step;
                let t = format::to_celsius(x).clamp(lo, hi);
                value.set(Some(t));
                me.chosen.set(Some(t));
                send.set_text(text(Some(t)));
                send.set_enabled(true);
                c.update();
            });
        }
        if e.kind != RoomKind::Room {
            let me = self.clone();
            let mut g = Group::new();
            g.switch(None, &tr("Forcer la consigne pour toutes les salles"), &tr("Remplace aussi celles des étages et des salles qu'il contient."), self.force.get(), move |on| me.force.set(on));
            self.below.add_widget(&g.build());
        }
        let me = self.clone();
        send.clicked().connect(move |_| {
            if let Some(v) = value.get() {
                me.send((v * 10.0).round() / 10.0);
            }
        });
    }

    fn send(self: &Rc<Self>, celsius: f64) {
        let (me, id, force) = (self.clone(), self.id, self.force.get());
        call(
            move |a| a.put::<_, SetpointSending>(&format!("/climate/{id}/setpoint"), &serde_json::json!({ "value": celsius, "force": force })),
            move |r| {
                let a = app();
                let names = |l: Vec<Option<String>>| l.into_iter().flatten().collect::<Vec<_>>().join(", ");
                let mut text = vec![tr2("Consigne de {0} {1} enregistrée", format::t(Some(celsius)), format::symbol())];
                if !r.replaced.is_empty() {
                    text.push(tr1("remplace celle de {0}", names(r.replaced.iter().map(|x| x.name.clone()).collect())));
                }
                if !r.kept.is_empty() {
                    text.push(tr1("{0} garde(nt) sa consigne", names(r.kept.iter().map(|x| x.source_name.clone()).collect())));
                }
                if !r.failures.is_empty() {
                    text.push(tr1("Non transmise à : {0}", names(r.failures.iter().map(|x| x.name.clone()).collect())));
                }
                a.toast(&text.join(", "), if r.failures.is_empty() { Tone::Success } else { Tone::Warning });
                me.chosen.set(None);
                me.force.set(false);
                a.patch_node(id, |n| n.setpoint = Some(EffectiveSetpoint { value: Some(celsius), ..Default::default() }));
                a.reload_tree();
                me.load_history();
            },
        );
    }

    fn upload(self: &Rc<Self>) {
        let (a, id) = (app(), self.id);
        a.app
            .pick_file(&a.win, &tr("Choisir une photo"), &[FileFilter::new(&tr("Images"), &["jpg", "jpeg", "png", "gif", "bmp"])], move |path| {
                let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else { return };
                if bytes.len() > 10 * 1024 * 1024 {
                    return app().toast(&tr("L'image ne doit pas dépasser 10 Mo."), Tone::Error);
                }
                let kind = match &bytes[..bytes.len().min(4)] {
                    [0x89, b'P', ..] => "image/png",
                    [b'G', b'I', ..] => "image/gif",
                    [b'B', b'M', ..] => "image/bmp",
                    _ => "image/jpeg",
                };
                app().toast(&tr("Envoi de la photo…"), Tone::Neutral);
                call(
                    move |a| a.send_bytes::<serde_json::Value>("PUT", &format!("/rooms/{id}/image"), &[], &bytes, kind),
                    move |r| {
                        let v = r.get("image").and_then(|x| x.as_i64());
                        app().patch_node(id, |n| n.image = v);
                        app().toast(&tr("Photo enregistrée"), Tone::Success);
                    },
                );
            })
            .or_toast();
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
                me.log.clear();
                let Ok(h) = r else { return me.chart.set_series(Vec::new()) };
                let dark = theme::dark();
                let points = chart::points_of(&h.average);
                let stats = chart::stats(&points);
                let mut series = vec![chart::Series { width: 3.0, area: true, ..chart::Series::line(&tr("Température"), theme::accent_shown(), points) }];
                let setpoints = chart::points_of(&h.setpoints);
                if !setpoints.is_empty() {
                    series.push(chart::setpoint_series(setpoints.clone(), dark));
                }
                me.chart.set_range(Some((start.timestamp_millis(), end.timestamp_millis())));
                me.chart.set_series(series);
                if let Some(s) = stats {
                    let mut g = Group::new();
                    let l = |x: f64| Label::styled(&format::with_symbol(Some(x)), TextStyle::Heading);
                    g.with(None, &tr("Moyenne"), "", &l(s.average));
                    g.with(None, &tr("Minimum"), "", &l(s.min));
                    g.with(None, &tr("Maximum"), "", &l(s.max));
                    me.log.add_widget(&kit::section(&tr("En chiffres")));
                    me.log.add_widget(&g.build());
                }
                // Les consignes de la période, la plus récente d'abord
                let mut changes: Vec<(i64, f64)> = Vec::new();
                for (t, v) in setpoints {
                    if changes.last().is_none_or(|c| (c.1 - v).abs() > 0.04) {
                        changes.push((t, v));
                    }
                }
                if changes.len() > 1 {
                    let mut g = Group::new();
                    for (t, v) in changes.iter().rev().take(8) {
                        let d = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, *t).single();
                        g.with(None, &format::with_symbol(Some(*v)), "", &ui::dim(&format::ddmm_at_hhmm(d)));
                    }
                    me.log.add_widget(&kit::section(&tr("Consignes de la période")));
                    me.log.add_widget(&g.build());
                }
            },
        );
    }
}

fn remove_photo(id: i64) {
    ui::confirm(&tr("Retirer la photo ?"), &tr("La photo de la salle est supprimée du serveur."), &tr("Retirer"), true, move || {
        call(
            move |a| a.delete::<serde_json::Value>(&format!("/rooms/{id}/image")),
            move |_| {
                app().patch_node(id, |n| n.image = None);
                app().toast(&tr("Photo retirée"), Tone::Neutral);
            },
        );
    });
}

/// Qui voit un élément : sans restriction, par un groupe, ou par un accès donné.
fn viewers(id: i64, name: &str) {
    let title = tr1("Qui voit {0}", name);
    let above: Vec<i64> = app().tree().map(|t| crate::model::Index::new(&t).ancestors(id).iter().map(|n| n.id).chain([id]).collect()).unwrap_or_default();
    call(
        |a| {
            let users: Vec<User> = a.get("/users", &[])?;
            let groups: Vec<AccessGroup> = a.get("/groups", &[])?;
            let access = users.iter().map(|u| a.get::<Access>(&format!("/users/{}/access", u.id.unwrap_or(0)), &[]).unwrap_or_default()).collect::<Vec<_>>();
            Ok((users, groups, access))
        },
        move |(users, groups, access)| {
            let v = VBoxLayout::with_spacing(8);
            let all: Vec<String> = users.iter().zip(&access).filter(|(u, a)| u.role == Some(UserRole::Admin) || !a.restricted).map(|(u, _)| u.username.clone()).collect();
            let given: Vec<String> = users
                .iter()
                .zip(&access)
                .filter(|(u, a)| u.role != Some(UserRole::Admin) && a.restricted && a.elements.iter().any(|e| above.contains(&e.id)))
                .map(|(u, _)| u.username.clone())
                .collect();
            let by: Vec<String> = groups.iter().filter(|g| g.elements.iter().any(|e| above.contains(&e.id))).map(|g| format!("{} ({})", g.name, g.members.len())).collect();
            for (t, l) in [(tr("Voient tout"), all), (tr("Par un groupe"), by), (tr("Accès donné à l'utilisateur"), given)] {
                v.add_widget(&kit::section(&t));
                v.add_widget(&ui::wrap(&if l.is_empty() { tr("Aucun") } else { l.join(", ") }));
            }
            let d = Dialog::new(&app().win, &title);
            d.set_content(&kit::scrolled(&v));
            d.add_button("ok", &tr("Fermer"), ButtonRole::Default);
            let dd = d.clone();
            d.response().connect(move |_| dd.close());
            let dd = d.clone();
            d.rejected().connect(move |_| dd.close());
            d.show();
        },
    );
}

/// Arc de 270° : la partie faite ondule, le reste est lisse.
fn draw_dial(w: f64, h: f64, temp: Option<f64>, setpoint: Option<f64>, state: RoomState, lo: f64, hi: f64) -> Drawing {
    use std::f64::consts::PI;
    let dark = theme::dark();
    let accent = theme::accent_shown();
    let (cx, r) = (w / 2.0, (h / 2.0 - 12.0).min(w / 2.0 - 16.0).max(40.0));
    let cy = r + 12.0;
    let (from, sweep) = (0.75 * PI, 1.5 * PI);
    let part = |v: f64| ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
    let mut d = Drawing::new();
    let track = (if dark { Color::hex("#262B27") } else { Color::hex("#E4EAE4") }).mix(accent, 0.14);
    let at = setpoint.map(part);
    // Un vide sépare les deux parties, comme les barres de Material.
    let gap = 0.13;
    let start = from + sweep * at.unwrap_or(0.0) + if at.is_some() { gap } else { 0.0 };
    if start < from + sweep {
        let mut p = Path::new();
        p.arc(cx, cy, r, start, from + sweep - start);
        d.stroke(p, Stroke::new(10.0, track));
    }
    if let Some(a) = at.filter(|a| *a > 0.01) {
        let end = sweep * a;
        let n = ((end * r / 3.0) as usize).max(8);
        let points: Vec<Point> = (0..=n)
            .map(|i| {
                let t = end * i as f64 / n as f64;
                // L'onde s'éteint aux deux bouts
                let k = (t * r / 14.0).min((end - t) * r / 14.0).clamp(0.0, 1.0);
                let q = r + 4.0 * k * (t * r / 30.0 * 2.0 * PI).sin();
                Point::new(cx + q * (from + t).cos(), cy + q * (from + t).sin())
            })
            .collect();
        d.stroke(Path::smooth(&points), Stroke::new(10.0, accent));
    }
    let l = look::state(state);
    if let Some(t) = temp {
        // La mesure, sur l'arc
        let a = from + sweep * part(t);
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        d.fill(Path::circle(x, y, 9.0), if dark { Color::hex("#0F1511") } else { Color::hex("#FFFFFF") });
        d.fill(Path::circle(x, y, 6.0), l.detail);
    }
    let ink = chart::ink(dark);
    let dim = if dark { Color::hex("#BFC9C1") } else { Color::hex("#404943") };
    d.text_weighted(cx, cy - r * 0.40, format!("{}{}", look::sign(state), look::label(state)), 14.0, FontWeight::Semibold, l.detail, TextAlign::Center, TextBaseline::Middle);
    d.text_weighted(cx, cy, format!("{}°", format::t(temp)), r * 0.56, FontWeight::Bold, ink, TextAlign::Center, TextBaseline::Middle);
    let under = match setpoint {
        Some(s) => tr1("consigne {0}°", format::t(Some(s))),
        None => tr("sans consigne"),
    };
    d.text(cx, cy + r * 0.42, under, 15.0, dim, TextAlign::Center, TextBaseline::Middle);
    d
}
