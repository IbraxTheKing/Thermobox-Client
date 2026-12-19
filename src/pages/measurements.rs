//! Températures / Historique — `pages/measurements/` : chiffres du moment,
//! courbes de toutes les salles (ou des bâtiments) sur 24 h, 7 j ou 30 j,
//! tableau comparatif triable, export CSV, et l'historique brut des mesures
//! et consignes (modifiable par un administrateur).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::{Local, TimeZone};
use nativeui::prelude::*;

use crate::api::models::{Node, Point as ApiPoint, RoomKind, Temperature};
use crate::app::{app, call, request, Any, Page};
use crate::chart::{self, Pt};
use crate::colors::{RoomState, TARGET_THRESHOLD};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::{self, Index};
use crate::theme;
use crate::ui;

const BATCH: usize = 50;
const RAW_PAGE: usize = 20;
const NO_BUILDING: i64 = -1;

#[derive(Clone)]
struct Row {
    node: Node,
    curve: Option<Vec<Pt>>,
}

pub struct Measurements {
    root: ui::PageRoot,
    title: Label,
    stats: GridLayout,
    periods: SegmentedControl,
    by: SegmentedControl,
    building: ComboBox,
    building_ids: RefCell<Vec<Option<i64>>>,
    chart: chart::LineChart,
    table: GridLayout,
    raw_types: SegmentedControl,
    raw: GridLayout,
    raw_pager: Label,
    raw_prev: PushButton,
    raw_next: PushButton,
    raw_add: PushButton,
    hours: Cell<i64>,
    by_building: Cell<bool>,
    building_id: Cell<Option<i64>>,
    curves: RefCell<HashMap<i64, Vec<Pt>>>,
    curves_key: RefCell<String>,
    hidden: RefCell<HashSet<i64>>,
    sort: Cell<(u8, bool)>,
    raw_page: Cell<usize>,
    raw_type: Cell<u8>,
    loading: Cell<u32>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Measurements>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Measurements> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

pub fn build() {
    let root = ui::page_root(-1);
    let b = &root.body;
    let head = HBoxLayout::with_spacing(10);
    let title = Label::styled(&tr("Températures"), TextStyle::LargeTitle);
    title.set_hexpand(true);
    head.add_widget(&title);
    let refresh = ui::icon_button(StandardIcon::Refresh, &tr("Actualiser"));
    refresh.set_style(ButtonStyle::Tonal);
    head.add_widget(&refresh);
    b.add_widget(&head);

    let stats = GridLayout::new();
    stats.set_homogeneous(true);
    stats.set_horizontal_spacing(12);
    b.add_widget(&stats);

    // Courbes
    let (card, v) = ui::panel("");
    let bar = HBoxLayout::with_spacing(10);
    let ct = Label::styled(&tr("Courbes"), TextStyle::Heading);
    ct.set_hexpand(true);
    bar.add_widget(&ct);
    let periods = SegmentedControl::new(&["24 h", &tr("7 j"), &tr("30 j")]);
    periods.set_current_index(Some(0));
    bar.add_widget(&periods);
    let by = SegmentedControl::new(&[&tr("Salles"), &tr("Bâtiments")]);
    by.set_current_index(Some(0));
    bar.add_widget(&by);
    let building = ComboBox::new(&[]);
    bar.add_widget(&building);
    let csv = ui::button(StandardIcon::Download, &tr("Exporter (CSV)"), ButtonStyle::Flat);
    csv.set_tool_tip(&tr("Les points de la période, une colonne par courbe"));
    bar.add_widget(&csv);
    v.add_widget(&bar);
    let chart = chart::LineChart::new(340);
    chart.set_empty_text(&tr("Chargement…"));
    v.add_widget(&chart);
    v.add_widget(&ui::dim(&tr("Coche ou décoche une ligne du tableau pour afficher ou masquer sa courbe.")));
    let table = GridLayout::new();
    table.set_horizontal_spacing(18);
    table.set_vertical_spacing(6);
    v.add_widget(&table);
    b.add_widget(&card);

    // Historique brut
    let (raw_card, rv) = ui::panel("");
    let rh = HBoxLayout::with_spacing(10);
    let rt = VBoxLayout::with_spacing(2);
    rt.add_widget(&Label::styled(&tr("Historique brut"), TextStyle::Heading));
    rt.add_widget(&ui::dim(&tr("Chaque mesure et chaque consigne enregistrée")));
    rt.set_hexpand(true);
    rh.add_widget(&rt);
    let raw_types = SegmentedControl::new(&[&tr("Mesures"), &tr("Consignes")]);
    raw_types.set_current_index(Some(0));
    rh.add_widget(&raw_types);
    let raw_add = ui::button(StandardIcon::Add, &tr("Ajouter"), ButtonStyle::Tonal);
    rh.add_widget(&raw_add);
    rv.add_widget(&rh);
    let raw = GridLayout::new();
    raw.set_horizontal_spacing(24);
    raw.set_vertical_spacing(4);
    rv.add_widget(&raw);
    let pager = HBoxLayout::with_spacing(8);
    pager.set_halign(Align::Center);
    let raw_prev = ui::icon_button(StandardIcon::ChevronLeft, &tr("Page précédente"));
    let raw_pager = Label::new("");
    let raw_next = ui::icon_button(StandardIcon::ChevronRight, &tr("Page suivante"));
    pager.add_widget(&raw_prev);
    pager.add_widget(&raw_pager);
    pager.add_widget(&raw_next);
    rv.add_widget(&pager);
    b.add_widget(&raw_card);

    let me = Rc::new(Measurements {
        root,
        title,
        stats,
        periods,
        by,
        building,
        building_ids: RefCell::new(Vec::new()),
        chart,
        table,
        raw_types,
        raw,
        raw_pager,
        raw_prev,
        raw_next,
        raw_add,
        hours: Cell::new(24),
        by_building: Cell::new(false),
        building_id: Cell::new(None),
        curves: RefCell::new(HashMap::new()),
        curves_key: RefCell::new(String::new()),
        hidden: RefCell::new(HashSet::new()),
        sort: Cell::new((0, true)),
        raw_page: Cell::new(0),
        raw_type: Cell::new(0),
        loading: Cell::new(0),
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    refresh.clicked().connect(|_| {
        page().curves_key.borrow_mut().clear();
        app().reload_tree();
        page().load_raw();
    });
    me.periods.current_index_changed().connect(|i| {
        let p = page();
        p.hours.set([24, 168, 720][i.unwrap_or(0)]);
        p.render();
    });
    me.by.current_index_changed().connect(|i| {
        let p = page();
        p.by_building.set(*i == Some(1));
        p.hidden.borrow_mut().clear();
        p.render();
    });
    me.building.current_index_changed().connect(|i| {
        let p = page();
        let id = i.and_then(|i| p.building_ids.borrow().get(i).copied().flatten());
        p.building_id.set(id);
        p.render();
    });
    csv.clicked().connect(|_| page().export_csv());
    me.raw_types.current_index_changed().connect(|i| {
        let p = page();
        p.raw_type.set(i.unwrap_or(0) as u8);
        p.raw_page.set(0);
        p.load_raw();
    });
    me.raw_prev.clicked().connect(|_| {
        let p = page();
        p.raw_page.set(p.raw_page.get().saturating_sub(1));
        p.load_raw();
    });
    me.raw_next.clicked().connect(|_| {
        let p = page();
        p.raw_page.set(p.raw_page.get() + 1);
        p.load_raw();
    });
    me.raw_add.clicked().connect(|_| raw_dialog(None));
    let _ = Any(raw_card.widget_id());
    app().register("measurements", &tr("Températures"), &me.root.scroll, me.clone());
}

impl Page for Measurements {
    fn show(&self, _arg: Option<i64>) {
        self.curves_key.borrow_mut().clear();
        self.render();
        self.load_raw();
    }
    fn refresh(&self) {
        self.render();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(if app().home() { tr("Historique") } else { tr("Températures") })
    }
}

impl Measurements {
    /// Salles (ou bâtiments) comparées.
    fn rows(&self) -> Vec<Row> {
        let Some(tree) = app().tree() else { return Vec::new() };
        let ix = Index::new(&tree);
        let b = self.building_id.get();
        let curves = self.curves.borrow();
        let mut v: Vec<Node> = if self.by_building.get() {
            ix.buildings().into_iter().cloned().collect()
        } else {
            ix.rooms()
                .into_iter()
                .filter(|r| match b {
                    None => true,
                    Some(NO_BUILDING) => ix.building_of(r.id).is_none(),
                    Some(b) => ix.building_of(r.id).map(|x| x.id) == Some(b),
                })
                .cloned()
                .collect()
        };
        v.sort_by(|a, b| format::cmp_names(&a.name(), &b.name()));
        v.into_iter().map(|n| Row { curve: curves.get(&n.id).cloned(), node: n }).collect()
    }

    fn render(&self) {
        let a = app();
        self.title.set_text(if a.home() { tr("Historique") } else { tr("Températures") });
        let Some(tree) = a.tree() else { return };
        let ix = Index::new(&tree);

        // Filtre par bâtiment
        let buildings = ix.buildings();
        let several = buildings.len() > 1 && !self.by_building.get();
        self.building.set_visible(several);
        let mut ids: Vec<Option<i64>> = vec![None];
        let mut names = vec![tr("Tous les bâtiments")];
        for b in &buildings {
            ids.push(Some(b.id));
            names.push(b.name());
        }
        ids.push(Some(NO_BUILDING));
        names.push(tr("Sans bâtiment"));
        if *self.building_ids.borrow() != ids {
            *self.building_ids.borrow_mut() = ids.clone();
            self.building.set_items(&names.iter().map(String::as_str).collect::<Vec<_>>());
            self.building.set_current_index(ids.iter().position(|i| *i == self.building_id.get()).or(Some(0)));
        }

        self.render_stats(&ix);
        let rows = self.rows();
        let key = format!("{}|{}|{:?}", self.hours.get(), self.by_building.get(), rows.iter().map(|r| r.node.id).collect::<Vec<_>>());
        if *self.curves_key.borrow() != key {
            *self.curves_key.borrow_mut() = key.clone();
            self.curves.borrow_mut().clear();
            self.load_curves(rows.iter().map(|r| r.node.id).collect(), key);
        }
        self.render_chart();
        self.render_table();
    }

    fn render_stats(&self, ix: &Index) {
        self.stats.clear();
        let rooms = ix.rooms();
        let with: Vec<&Node> = rooms.iter().copied().filter(|r| r.temperature.is_some()).collect();
        let avg = if with.is_empty() { None } else { Some(with.iter().map(|r| r.temperature.unwrap()).sum::<f64>() / with.len() as f64) };
        let hottest = with.iter().max_by(|a, b| a.temperature.partial_cmp(&b.temperature).unwrap());
        let coldest = with.iter().min_by(|a, b| a.temperature.partial_cmp(&b.temperature).unwrap());
        let off = rooms.iter().filter(|r| RoomState::of(r.temperature, r.setpoint_value()).off_setpoint()).count();
        let tile = |col: i32, icon: StandardIcon, title: &str, value: String, note: String| {
            let c = Card::new();
            let v = VBoxLayout::with_spacing(4);
            let h = HBoxLayout::with_spacing(6);
            let i = Icon::sized(icon, 14);
            i.set_tone(Tone::Dim);
            h.add_widget(&i);
            h.add_widget(&ui::dim(title));
            v.add_widget(&h);
            v.add_widget(&Label::styled(&value, TextStyle::Title));
            v.add_widget(&ui::dim(&note));
            c.set_layout(&v);
            self.stats.add_widget(&c, 0, col);
        };
        tile(0, StandardIcon::Chart, &tr("Moyenne actuelle"), format::with_symbol(avg), tr2("{0} sur {1} avec des mesures", with.len(), rooms.len()));
        tile(
            1,
            StandardIcon::ArrowUp,
            &tr("La plus chaude"),
            hottest.map(|r| format::with_symbol(r.temperature)).unwrap_or_else(|| "—".into()),
            hottest.map(|r| r.name()).unwrap_or_default(),
        );
        tile(
            2,
            StandardIcon::ArrowDown,
            &tr("La plus froide"),
            coldest.map(|r| format::with_symbol(r.temperature)).unwrap_or_else(|| "—".into()),
            coldest.map(|r| r.name()).unwrap_or_default(),
        );
        tile(3, StandardIcon::Sliders, &tr("Loin de la consigne"), off.to_string(), tr("à plus d'un demi-degré, en chauffe ou trop chaudes"));
    }

    fn period(&self) -> (i64, i64) {
        let end = chrono::Utc::now().timestamp_millis();
        (end - self.hours.get() * 3_600_000, end)
    }

    fn load_curves(&self, ids: Vec<i64>, key: String) {
        if ids.is_empty() {
            return;
        }
        let (s0, s1) = self.period();
        let start = Local.timestamp_millis_opt(s0).single().unwrap();
        let end = Local.timestamp_millis_opt(s1).single().unwrap();
        let n = self.loading.get() + 1;
        self.loading.set(n);
        for batch in ids.chunks(BATCH) {
            let batch = batch.to_vec();
            let key = key.clone();
            request(
                move |a| {
                    a.get::<HashMap<String, Vec<ApiPoint>>>(
                        "/climate/averages",
                        &[
                            ("ids", batch.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")),
                            ("start", format::instant(start)),
                            ("end", format::instant(end)),
                            ("points", "300".into()),
                        ],
                    )
                },
                move |r| {
                    let p = page();
                    if *p.curves_key.borrow() != key {
                        return;
                    }
                    match r {
                        Ok(m) => {
                            for (k, v) in m {
                                if let Ok(id) = k.parse::<i64>() {
                                    p.curves.borrow_mut().insert(id, chart::points_of(&v));
                                }
                            }
                            p.render_chart();
                            p.render_table();
                        }
                        Err(e) => app().error(&e),
                    }
                },
            );
        }
    }

    fn render_chart(&self) {
        let dark = theme::dark();
        let rows = self.rows();
        let hidden = self.hidden.borrow();
        let series: Vec<chart::Series> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !hidden.contains(&r.node.id))
            .filter_map(|(i, r)| r.curve.as_ref().map(|c| chart::Series::line(&r.node.name(), chart::series_color(i, dark), c.clone())))
            .filter(|s| !s.points.is_empty())
            .collect();
        self.chart.set_range(Some(self.period()));
        self.chart.set_empty_text(&if self.curves.borrow().is_empty() { tr("Chargement…") } else { tr("Aucune mesure sur la période") });
        self.chart.set_series(series);
    }

    fn render_table(&self) {
        let dark = theme::dark();
        let t = &self.table;
        t.clear();
        let mut rows: Vec<(usize, Row)> = self.rows().into_iter().enumerate().collect();
        let (col, asc) = self.sort.get();
        let key = |r: &Row| -> Option<f64> {
            let c = r.curve.as_deref().unwrap_or(&[]);
            let st = chart::stats(c);
            match col {
                1 => r.node.temperature,
                2 => r.node.setpoint_value(),
                3 => st.as_ref().map(|s| s.min),
                4 => st.as_ref().map(|s| s.max),
                5 => st.as_ref().map(|s| s.average),
                6 => chart::in_target(c, r.node.setpoint_value()),
                _ => None,
            }
        };
        rows.sort_by(|a, b| {
            let o = if col == 0 {
                format::cmp_names(&a.1.node.name(), &b.1.node.name())
            } else {
                key(&a.1).partial_cmp(&key(&b.1)).unwrap_or(std::cmp::Ordering::Equal)
            };
            if asc {
                o
            } else {
                o.reverse()
            }
        });
        let heads = [
            if self.by_building.get() { tr("Bâtiment") } else { tr("Salle") },
            tr("Actuelle"),
            tr("Consigne"),
            tr("Min"),
            tr("Max"),
            tr("Moyenne"),
            tr("À la consigne"),
        ];
        for (i, h) in heads.iter().enumerate() {
            let mark = if col as usize == i { if asc { " ▲" } else { " ▼" } } else { "" };
            let b = PushButton::new(&format!("{h}{mark}"));
            b.set_style(ButtonStyle::Flat);
            b.clicked().connect(move |_| {
                let p = page();
                let (c, a) = p.sort.get();
                p.sort.set((i as u8, if c as usize == i { !a } else { true }));
                p.render_table();
            });
            t.add_widget(&b, 0, i as i32 + 1);
        }
        let hidden = self.hidden.borrow().clone();
        for (line, (i, r)) in rows.iter().enumerate() {
            let y = line as i32 + 1;
            let check = CheckBox::new("", !hidden.contains(&r.node.id));
            check.set_foreground(Some(chart::series_color(*i, dark)));
            check.set_tool_tip(&tr1("Masquer ou afficher la courbe de {0}", r.node.name()));
            let id = r.node.id;
            check.toggled().connect(move |on| {
                let p = page();
                if *on {
                    p.hidden.borrow_mut().remove(&id);
                } else {
                    p.hidden.borrow_mut().insert(id);
                }
                p.render_chart();
            });
            t.add_widget(&check, y, 0);
            let name = PushButton::new(&r.node.name());
            name.set_style(ButtonStyle::Link);
            name.clicked().connect(move |_| app().open_room(id));
            t.add_widget(&name, y, 1);
            let c = r.curve.as_deref().unwrap_or(&[]);
            let st = chart::stats(c);
            let num = |v: Option<f64>| Label::styled(&format::with_symbol(v), TextStyle::Body);
            t.add_widget(&num(r.node.temperature), y, 2);
            t.add_widget(&num(r.node.setpoint_value()), y, 3);
            t.add_widget(&num(st.as_ref().map(|s| s.min)), y, 4);
            t.add_widget(&num(st.as_ref().map(|s| s.max)), y, 5);
            t.add_widget(&num(st.as_ref().map(|s| s.average)), y, 6);
            let target = chart::in_target(c, r.node.setpoint_value());
            let tl = Label::styled(&target.map(|x| format!("{} %", (x * 100.0).round())).unwrap_or_else(|| "—".into()), TextStyle::Body);
            tl.set_tool_tip(&tr("Part de la période à moins d'un demi-degré de la consigne actuelle"));
            if let Some(x) = target {
                tl.set_tone(if x >= 0.8 { Tone::Success } else if x >= 0.5 { Tone::Warning } else { Tone::Error });
            }
            t.add_widget(&tl, y, 7);
        }
        let _ = TARGET_THRESHOLD;
    }

    fn export_csv(&self) {
        let rows: Vec<Row> = self.rows().into_iter().filter(|r| r.curve.as_ref().map(|c| !c.is_empty()).unwrap_or(false)).collect();
        if rows.is_empty() {
            app().toast(&tr("Rien à exporter"), Tone::Warning);
            return;
        }
        let (s0, s1) = self.period();
        let step = ((s1 - s0) / 288).max(5 * 60_000);
        let cell = |t: &str| format!("\"{}\"", t.replace('"', "\"\""));
        let sym = format::symbol();
        let mut out = vec![std::iter::once(cell(&tr("Moment"))).chain(rows.iter().map(|r| cell(&format!("{} ({sym})", r.node.name())))).collect::<Vec<_>>().join(";")];
        let mut t = s0 - s0 % step + step;
        while t <= s1 {
            let mut line = vec![cell(&format::full(Local.timestamp_millis_opt(t).single()))];
            for r in &rows {
                let c = r.curve.as_ref().unwrap();
                let v = c.iter().filter(|p| (p.0 - t).abs() <= step / 2).min_by_key(|p| (p.0 - t).abs()).map(|p| p.1);
                line.push(v.map(|v| format!("{}", (format::from_celsius(v) * 10.0).round() / 10.0).replace('.', ",")).unwrap_or_default());
            }
            out.push(line.join(";"));
            t += step;
        }
        let text = format!("\u{feff}{}", out.join("\r\n"));
        let a = app();
        a.app.save_file(&a.win, &tr("Exporter les températures"), "thermobox-temperatures.csv", &[FileFilter::new("CSV", &["csv"])], move |path| {
            if let Some(path) = path {
                match std::fs::write(&path, text.as_bytes()) {
                    Ok(_) => app().toast(&tr1("Enregistré : {0}", path.display()), Tone::Success),
                    Err(e) => app().toast(&e.to_string(), Tone::Error),
                }
            }
        });
    }

    // ── Historique brut ─────────────────────────────────────────────────

    fn raw_kind(&self) -> &'static str {
        if self.raw_type.get() == 0 {
            "measurement"
        } else {
            "setpoint"
        }
    }

    fn load_raw(&self) {
        let admin = app().session().map(|s| s.admin()).unwrap_or(false);
        self.raw_add.set_visible(admin);
        let kind = self.raw_kind();
        let offset = self.raw_page.get() * RAW_PAGE;
        request(
            move |a| {
                a.get_counted::<Vec<Temperature>>(
                    &format!("/temperatures/type/{kind}"),
                    &[("limit", RAW_PAGE.to_string()), ("offset", offset.to_string())],
                )
            },
            move |r| {
                let p = page();
                let g = &p.raw;
                g.clear();
                g.add_widget(&Label::styled(&tr("Type"), TextStyle::Strong), 0, 0);
                g.add_widget(&Label::styled(&tr("Valeur"), TextStyle::Strong), 0, 1);
                g.add_widget(&Label::styled(&tr("Date"), TextStyle::Strong), 0, 2);
                if admin {
                    g.add_widget(&Label::styled(&tr("Actions"), TextStyle::Strong), 0, 3);
                }
                match r {
                    Ok((list, total)) => {
                        let mut list = list;
                        // Un ancien serveur renvoie tout : la page est découpée ici.
                        if total.is_none() && list.len() > RAW_PAGE {
                            list = list.into_iter().skip(offset).take(RAW_PAGE).collect();
                        }
                        if list.is_empty() {
                            g.add_widget(&ui::dim(&tr("Aucune température")), 1, 0);
                        }
                        let kind_label = if p.raw_type.get() == 0 { tr("Mesure") } else { tr("Consigne") };
                        for (i, t) in list.iter().enumerate() {
                            let y = i as i32 + 1;
                            g.add_widget(&Badge::new(&kind_label, if p.raw_type.get() == 0 { Tone::Neutral } else { Tone::Accent }), y, 0);
                            g.add_widget(&Label::styled(&format::with_symbol(t.value), TextStyle::Body), y, 1);
                            let date = t.date.as_ref().and_then(format::parse);
                            g.add_widget(&Label::new(&format::full(date)), y, 2);
                            if admin {
                                let h = HBoxLayout::with_spacing(4);
                                let e = ui::icon_button(StandardIcon::Edit, &tr("Modifier"));
                                let tt = t.clone();
                                e.clicked().connect(move |_| raw_dialog(Some(tt.clone())));
                                let d = ui::icon_button(StandardIcon::Delete, &tr("Supprimer"));
                                let id = t.id;
                                d.clicked().connect(move |_| {
                                    let Some(id) = id else { return };
                                    ui::confirm(&tr("Supprimer cette température ?"), &tr("Elle disparaît de l'historique."), &tr("Supprimer"), true, move || {
                                        call(
                                            move |a| a.delete::<serde_json::Value>(&format!("/temperatures/{id}")),
                                            |_| {
                                                app().toast(&tr("Température supprimée"), Tone::Neutral);
                                                page().load_raw();
                                            },
                                        )
                                    });
                                });
                                h.add_widget(&e);
                                h.add_widget(&d);
                                g.add_widget(&h, y, 3);
                            }
                        }
                        let page_n = p.raw_page.get();
                        let pages = total.map(|t| (t as usize).div_ceil(RAW_PAGE).max(1));
                        p.raw_pager.set_text(match pages {
                            Some(n) => format!("{} / {}", page_n + 1, n),
                            None => format!("{}", page_n + 1),
                        });
                        p.raw_prev.set_enabled(page_n > 0);
                        p.raw_next.set_enabled(pages.map(|n| page_n + 1 < n).unwrap_or(list.len() == RAW_PAGE));
                    }
                    Err(e) => {
                        g.add_widget(&ui::dim(&e.message), 1, 0);
                    }
                }
            },
        );
    }
}

/// Ajouter ou modifier une température de l'historique brut.
fn raw_dialog(edit: Option<Temperature>) {
    let a = app();
    let d = Dialog::new(&a.win, &tr("Température"));
    d.set_width(420);
    let v = VBoxLayout::with_spacing(12);
    let kind = SegmentedControl::new(&[&tr("Mesure"), &tr("Consigne")]);
    kind.set_current_index(Some(page().raw_type.get() as usize));
    kind.set_enabled(edit.is_none());
    v.add_widget(&ui::field(&tr("Type"), &kind, ""));
    let value = NumberField::new(-40.0, 120.0, 0.1);
    value.set_digits(1);
    value.set_value(edit.as_ref().and_then(|t| t.value).map(format::for_input).unwrap_or(format::for_input(20.0)));
    v.add_widget(&ui::field(&tr2("{0} ({1})", tr("Valeur"), format::symbol()), &value, ""));
    let date = DatePicker::new();
    let when = edit.as_ref().and_then(|t| t.date.as_ref()).and_then(format::parse).unwrap_or_else(Local::now);
    use chrono::{Datelike, Timelike};
    date.set_date(Some((when.year(), when.month(), when.day())));
    let time = LineEdit::new();
    time.set_text(format!("{:02}:{:02}", when.hour(), when.minute()));
    let row = HBoxLayout::with_spacing(8);
    row.add_widget(&date);
    row.add_widget(&time);
    v.add_widget(&ui::field(&tr("Date"), &row, ""));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        if r != "save" {
            dd.close();
            return;
        }
        let Some((y, m, dday)) = date.date() else { return };
        let hm: Vec<u32> = time.text().split(':').filter_map(|x| x.trim().parse().ok()).collect();
        let (h, mi) = (hm.first().copied().unwrap_or(0).min(23), hm.get(1).copied().unwrap_or(0).min(59));
        let Some(dt) = Local.with_ymd_and_hms(y, m, dday, h, mi, 0).single() else { return };
        let celsius = format::input_to_celsius(value.value());
        let body = serde_json::json!({ "value": celsius, "date": format::instant(dt) });
        let ty = if kind.current_index() == Some(1) { "setpoint" } else { "measurement" };
        let id = edit.as_ref().and_then(|t| t.id);
        dd.close();
        call(
            move |a| match id {
                Some(id) => a.put::<_, serde_json::Value>(&format!("/temperatures/{id}"), &body),
                None => a.post::<_, serde_json::Value>(&format!("/temperatures/type/{ty}"), &body),
            },
            |_| {
                app().toast(&tr("Température enregistrée"), Tone::Success);
                page().load_raw();
            },
        );
    });
    d.show();
    let _ = model::kind_rank(RoomKind::Room);
}
