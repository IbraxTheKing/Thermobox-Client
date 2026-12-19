//! Températures / Historique — `pages/measurements/` : chiffres du moment,
//! courbes de toutes les salles (ou des bâtiments) sur 24 h, 7 j ou 30 j,
//! tableau comparatif triable, export CSV.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::{Local, TimeZone};
use nativeui::prelude::*;

use crate::api::models::{Node, Point as ApiPoint};
use crate::app::{app, request, Page};
use crate::chart::{self, Pt};
use crate::colors::{RoomState, TARGET_THRESHOLD};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::Index;
use crate::theme;
use crate::ui;

/// Salles par requête de courbes (le serveur les calcule l'une après
/// l'autre : de petites requêtes arrivent plus vite, comme le client Tauri).
const BATCH: usize = 6;
/// Lignes affichées (et courbes lues) à la fois ; « Afficher plus » ajoute
/// la suite. Un serveur de milliers de salles ne lit que ce qui se voit.
const ROWS: usize = 20;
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
    hours: Cell<i64>,
    by_building: Cell<bool>,
    building_id: Cell<Option<i64>>,
    curves: RefCell<HashMap<i64, Vec<Pt>>>,
    curves_key: RefCell<String>,
    hidden: RefCell<HashSet<i64>>,
    /// Courbes demandées (en cours ou lues) pour la clé courante.
    asked: RefCell<HashSet<i64>>,
    shown: Cell<usize>,
    more: PushButton,
    sort: Cell<(u8, bool)>,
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
    let more = ui::button(StandardIcon::ChevronDown, "", ButtonStyle::Flat);
    more.set_halign(Align::Center);
    more.set_visible(false);
    v.add_widget(&more);
    b.add_widget(&card);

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
        hours: Cell::new(24),
        by_building: Cell::new(false),
        building_id: Cell::new(None),
        curves: RefCell::new(HashMap::new()),
        curves_key: RefCell::new(String::new()),
        hidden: RefCell::new(HashSet::new()),
        asked: RefCell::new(HashSet::new()),
        shown: Cell::new(ROWS),
        more,
        sort: Cell::new((0, true)),
        loading: Cell::new(0),
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    refresh.clicked().connect(|_| {
        page().curves_key.borrow_mut().clear();
        app().reload_tree();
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
    me.more.clicked().connect(|_| {
        let p = page();
        p.shown.set(p.shown.get() + ROWS);
        p.ensure_curves();
        p.render_table();
    });
    app().register("measurements", &tr("Températures"), &me.root.scroll, me.clone());
}

impl Page for Measurements {
    fn show(&self, _arg: Option<i64>) {
        self.curves_key.borrow_mut().clear();
        self.render();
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
        let key = format!("{}|{}|{:?}", self.hours.get(), self.by_building.get(), self.building_id.get());
        if *self.curves_key.borrow() != key {
            *self.curves_key.borrow_mut() = key;
            self.curves.borrow_mut().clear();
            self.asked.borrow_mut().clear();
            self.shown.set(ROWS);
        }
        self.ensure_curves();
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

    /// Lignes dans l'ordre du tableau (avec leur rang de couleur).
    fn sorted_rows(&self) -> Vec<(usize, Row)> {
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
        rows
    }

    /// Lit les courbes des lignes affichées qui ne le sont pas encore.
    fn ensure_curves(&self) {
        let shown = self.shown.get();
        let wanted: Vec<i64> = self
            .sorted_rows()
            .into_iter()
            .take(shown)
            .map(|(_, r)| r.node.id)
            .filter(|id| !self.asked.borrow().contains(id))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.asked.borrow_mut().extend(wanted.iter().copied());
        let key = self.curves_key.borrow().clone();
        self.load_curves(wanted, key);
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
            let batch_ids = batch.clone();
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
                        Err(e) => {
                            for id in &batch_ids {
                                p.asked.borrow_mut().remove(id);
                            }
                            app().error(&e)
                        }
                    }
                },
            );
        }
    }

    fn render_chart(&self) {
        let dark = theme::dark();
        let rows: Vec<(usize, Row)> = self.sorted_rows().into_iter().take(self.shown.get()).collect();
        let hidden = self.hidden.borrow();
        let series: Vec<chart::Series> = rows
            .iter()
            .map(|(i, r)| (*i, r))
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
        let all = self.sorted_rows();
        let total = all.len();
        let shown = self.shown.get().min(total);
        let rows: Vec<(usize, Row)> = all.into_iter().take(shown).collect();
        let (col, asc) = self.sort.get();
        self.more.set_visible(total > shown);
        self.more.set_text(tr2("Afficher plus ({0} sur {1})", shown, total));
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
}
