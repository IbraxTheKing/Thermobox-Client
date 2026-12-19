//! Serveur (administrateurs) — `pages/server/` et `pages/updates/` :
//! réglages (style, nom, logo, températures acceptées, alertes), mises à
//! jour, journal des modifications et ressources (relevées toutes les 3 s).

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{
    AlertChannel, AlertOverview, AlertRule, AuditPage, AuditUser, AvailableVersion, Installation, Preparation, ServerInfo,
    ServerMetrics, Settings, TemperatureLimits, UpdatesState,
};
use crate::api;
use crate::app::{app, call, request, Any, Page};
use crate::chart;
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::Index;
use crate::theme;
use crate::ui;

const TABS: [&str; 4] = ["settings", "updates", "log", "resources"];
const AUDIT_PAGE: usize = 30;
const METRICS_KEPT: usize = 100;

pub struct Server {
    root: ui::PageRoot,
    logo: ImageView,
    title: Label,
    tabs: SegmentedControl,
    body: VBoxLayout,
    tab: Cell<usize>,
    metrics: RefCell<VecDeque<(i64, ServerMetrics)>>,
    metrics_timer: Timer,
    metric_charts: RefCell<Vec<chart::LineChart>>,
    metric_tiles: RefCell<Vec<Label>>,
    audit_filter: RefCell<(Option<i64>, String, String, Option<i64>)>,
    audit_index: Cell<usize>,
    audit_list: RefCell<Option<VBoxLayout>>,
    audit_users: RefCell<Vec<AuditUser>>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Server>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Server> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

/// Ouvre un onglet du serveur (« Voir » de la bannière de mise à jour).
pub fn open_tab(t: &str) {
    let i = TABS.iter().position(|x| *x == t).unwrap_or(0);
    app().goto("server", Some(i as i64));
}

pub fn build() {
    let root = ui::page_root(-1);
    let b = &root.body;
    let eyebrow = Label::styled(&tr("Administration"), TextStyle::Caption);
    eyebrow.set_tone(Tone::Accent);
    b.add_widget(&eyebrow);
    let head = HBoxLayout::with_spacing(12);
    let logo = ImageView::new();
    logo.set_minimum_size(36, 36);
    logo.set_max_width(36);
    logo.set_valign(Align::Center);
    head.add_widget(&logo);
    let title = Label::styled(&tr("Serveur"), TextStyle::LargeTitle);
    head.add_widget(&title);
    b.add_widget(&head);
    let tabs = SegmentedControl::new(&[&tr("Réglages"), &tr("Mises à jour"), &tr("Journal"), &tr("Ressources")]);
    tabs.set_current_index(Some(0));
    tabs.set_halign(Align::Start);
    b.add_widget(&tabs);
    let body = VBoxLayout::with_spacing(16);
    b.add_widget(&body);
    b.add_stretch();
    let me = Rc::new(Server {
        root,
        logo,
        title,
        tabs,
        body,
        tab: Cell::new(0),
        metrics: RefCell::new(VecDeque::new()),
        metrics_timer: Timer::with_interval(3000),
        metric_charts: RefCell::new(Vec::new()),
        metric_tiles: RefCell::new(Vec::new()),
        audit_filter: RefCell::new((None, String::new(), String::new(), Some(30))),
        audit_index: Cell::new(0),
        audit_list: RefCell::new(None),
        audit_users: RefCell::new(Vec::new()),
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    me.tabs.current_index_changed().connect(|i| {
        let p = page();
        p.tab.set(i.unwrap_or(0));
        p.render();
    });
    me.metrics_timer.timeout().connect(|_| {
        // Fenêtre réduite : pas de mesures toutes les 3 s pour rien.
        if app().win.is_shown() {
            page().poll_metrics();
        }
    });
    app().register("server", &tr("Serveur"), &me.root.scroll, me.clone());
}

impl Page for Server {
    fn show(&self, arg: Option<i64>) {
        if let Some(t) = arg {
            self.tab.set(t as usize);
        }
        self.tabs.set_current_index(Some(self.tab.get()));
        self.header();
        self.render();
    }
    fn leave(&self) {
        self.metrics_timer.stop();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Serveur"))
    }
}

impl Server {
    fn header(&self) {
        let a = app();
        let Some(s) = a.session() else { return };
        self.title.set_text(a.server_name(&s.api.base).unwrap_or_else(|| tr("Serveur")));
        let lv = self.logo.clone();
        ui::server_logo(&s.api.base, 36, move |img| lv.set_rgba(img.0, img.1, img.2.clone()));
    }

    fn render(&self) {
        self.metrics_timer.stop();
        self.body.clear();
        *self.audit_list.borrow_mut() = None;
        self.metric_charts.borrow_mut().clear();
        self.metric_tiles.borrow_mut().clear();
        match self.tab.get() {
            0 => self.render_settings(),
            1 => self.render_updates(),
            2 => self.render_log(),
            _ => self.render_resources(),
        }
        Animation::new(&self.body).duration(durations::FAST).opacity(0.0, 1.0).translate((0.0, 8.0), (0.0, 0.0)).start();
    }

    // ── Réglages ────────────────────────────────────────────────────────

    fn render_settings(&self) {
        let a = app();
        // Style
        let (card, v) = ui::panel(&tr("Style"));
        let panel = Switch::new(!a.home());
        v.add_widget(&ui::setting_row(
            &tr("Style panneau de configuration"),
            &tr("Cases colorées par l'écart à la consigne, voyants, barre d'écarts. Sinon : le style Maison, en tuiles et cadran."),
            &panel,
        ));
        v.add_widget(&ui::dim(&tr("Réglage administrateur : s'applique à tout le monde, sur tous les appareils.")));
        panel.toggled().connect(|on| {
            let style = if *on { "panel" } else { "glass" };
            call(
                move |a| a.put::<_, Settings>("/settings", &serde_json::json!({ "style": style })),
                |s| {
                    let a = app();
                    *a.style.borrow_mut() = s.style;
                    a.update_navigation();
                    a.prefs_changed.emit(&());
                    a.toast(&tr("Style enregistré"), Tone::Success);
                },
            );
        });
        self.body.add_widget(&card);

        // Nom et logo
        let (card, v) = ui::panel(&tr("Identité du serveur"));
        let name = LineEdit::new();
        name.set_placeholder_text(&tr("Ex. : Siège social, Maison…"));
        let base = a.session().map(|s| s.api.base.clone()).unwrap_or_default();
        name.set_text(a.servers.borrow().get(&base).and_then(|i| i.display_name.clone()).unwrap_or_default());
        let row = HBoxLayout::with_spacing(8);
        row.add_widget(&name);
        let save = ui::button(StandardIcon::Save, &tr("Enregistrer"), ButtonStyle::Tonal);
        row.add_widget(&save);
        v.add_widget(&ui::field(&tr("Nom du serveur"), &row, &tr("Affiché à la place de l'adresse dans la liste des comptes de chacun.")));
        let n2 = name.clone();
        save.clicked().connect(move |_| {
            let n = n2.text().trim().to_string();
            call(
                move |a| a.put::<_, ServerInfo>("/server/name", &serde_json::json!({ "name": if n.is_empty() { None } else { Some(n) } })),
                |info| {
                    let a = app();
                    if let Some(s) = a.session() {
                        a.remember_server(&s.api.base, info);
                    }
                    a.update_navigation();
                    page().header();
                    a.toast(&tr("Nom enregistré"), Tone::Success);
                },
            );
        });
        let lrow = HBoxLayout::with_spacing(10);
        let logo = ImageView::new();
        logo.set_minimum_size(48, 48);
        logo.set_max_width(48);
        let lv = logo.clone();
        ui::server_logo(&base, 48, move |img| lv.set_rgba(img.0, img.1, img.2.clone()));
        lrow.add_widget(&logo);
        let lt = VBoxLayout::with_spacing(2);
        lt.add_widget(&Label::styled(&tr("Logo"), TextStyle::Strong));
        lt.add_widget(&ui::dim(&tr("Affiché à côté du serveur dans la liste des comptes de chacun.")));
        lt.set_hexpand(true);
        lrow.add_widget(&lt);
        let change = ui::button(StandardIcon::Photo, &tr("Choisir…"), ButtonStyle::Tonal);
        change.clicked().connect(|_| change_logo());
        lrow.add_widget(&change);
        let auto = ui::button(StandardIcon::Undo, &tr("Automatique"), ButtonStyle::Flat);
        auto.clicked().connect(|_| {
            call(|a| a.delete::<ServerInfo>("/server/logo"), |info| logo_changed(info));
        });
        lrow.add_widget(&auto);
        v.add_widget(&lrow);
        self.body.add_widget(&card);

        // Températures acceptées
        let (card, v) = ui::panel(&tr("Températures acceptées"));
        v.add_widget(&ui::dim(&tr("Une mesure hors de ces bornes est ignorée ; une consigne hors de ces bornes est refusée.")));
        let limits = a.limits.borrow().clone().unwrap_or(TemperatureLimits {
            measurement: crate::api::models::TemperatureRange { min: -40.0, max: 85.0 },
            setpoint: crate::api::models::TemperatureRange { min: 5.0, max: 30.0 },
        });
        let g = GridLayout::new();
        g.set_horizontal_spacing(12);
        g.set_vertical_spacing(8);
        let mk = |v: f64| {
            let n = NumberField::new(-100.0, 200.0, 0.5);
            n.set_digits(1);
            n.set_value(v);
            n
        };
        let (mmin, mmax, smin, smax) = (mk(limits.measurement.min), mk(limits.measurement.max), mk(limits.setpoint.min), mk(limits.setpoint.max));
        g.add_widget(&Label::new(&tr("Mesures (°C)")), 0, 0);
        g.add_widget(&Label::new(&tr("de")), 0, 1);
        g.add_widget(&mmin, 0, 2);
        g.add_widget(&Label::new(&tr("à")), 0, 3);
        g.add_widget(&mmax, 0, 4);
        g.add_widget(&Label::new(&tr("Consignes (°C)")), 1, 0);
        g.add_widget(&Label::new(&tr("de")), 1, 1);
        g.add_widget(&smin, 1, 2);
        g.add_widget(&Label::new(&tr("à")), 1, 3);
        g.add_widget(&smax, 1, 4);
        v.add_widget(&g);
        let btns = HBoxLayout::with_spacing(8);
        let save = ui::button(StandardIcon::Save, &tr("Enregistrer"), ButtonStyle::Tonal);
        let reset = ui::button(StandardIcon::Undo, &tr("Valeurs par défaut"), ButtonStyle::Flat);
        btns.add_widget(&save);
        btns.add_widget(&reset);
        v.add_widget(&btns);
        save.clicked().connect(move |_| {
            let body = serde_json::json!({
                "measurement": { "min": mmin.value(), "max": mmax.value() },
                "setpoint": { "min": smin.value(), "max": smax.value() },
            });
            call(move |a| a.put::<_, TemperatureLimits>("/server/limits", &body), |l| {
                *app().limits.borrow_mut() = Some(l);
                app().toast(&tr("Températures acceptées enregistrées"), Tone::Success);
            });
        });
        reset.clicked().connect(|_| {
            call(|a| a.delete::<TemperatureLimits>("/server/limits"), |l| {
                *app().limits.borrow_mut() = Some(l);
                app().toast(&tr("Valeurs par défaut rétablies"), Tone::Neutral);
                page().render();
            });
        });
        self.body.add_widget(&card);

        // Alertes
        let alerts = VBoxLayout::with_spacing(12);
        alerts.add_widget(&ui::loading(&tr("Chargement…")));
        self.body.add_widget(&alerts);
        load_alerts(alerts);
    }

    // ── Mises à jour ────────────────────────────────────────────────────

    fn render_updates(&self) {
        let host = VBoxLayout::with_spacing(14);
        host.add_widget(&ui::loading(&tr("Chargement…")));
        self.body.add_widget(&host);
        let h = host.clone();
        request(
            |a| a.get::<UpdatesState>("/updates", &[]),
            move |r| match r {
                Ok(u) => render_updates_into(&h, &u),
                Err(e) => {
                    h.clear();
                    h.add_widget(&ui::message(&tr("Mises à jour indisponibles"), &e.message, Tone::Warning));
                }
            },
        );
    }

    // ── Journal ─────────────────────────────────────────────────────────

    fn render_log(&self) {
        let (card, v) = ui::panel(&tr("Journal des modifications"));
        v.add_widget(&ui::dim(&tr("Toute modification faite par un administrateur ou un gestionnaire : consignes, salles, comptes, alertes, réglages.")));
        let bar = HBoxLayout::with_spacing(8);
        let search = LineEdit::search();
        search.set_placeholder_text(&tr("Rechercher une salle, un compte, une valeur…"));
        search.set_text(self.audit_filter.borrow().2.clone());
        search.set_hexpand(true);
        search.text_changed().connect(|t| {
            let p = page();
            p.audit_filter.borrow_mut().2 = t.clone();
            p.audit_index.set(0);
            p.load_audit();
        });
        bar.add_widget(&search);
        let users = ComboBox::new(&[&tr("Tous les utilisateurs")]);
        users.set_current_index(Some(0));
        bar.add_widget(&users);
        let domains: Vec<(&str, String)> = vec![
            ("", tr("Toutes les modifications")),
            ("setpoint", tr("Consignes")),
            ("element", tr("Bâtiments, étages et salles")),
            ("measurement", tr("Mesures")),
            ("user", tr("Comptes")),
            ("group", tr("Groupes")),
            ("users", tr("Imports de comptes")),
            ("rule", tr("Règles d'alerte")),
            ("channel", tr("Canaux d'alerte")),
            ("limits", tr("Températures acceptées")),
            ("logo", tr("Logo du serveur")),
            ("name", tr("Nom du serveur")),
            ("style", tr("Style")),
            ("update", tr("Mises à jour")),
            ("account", tr("Mots de passe")),
            ("audit", tr("Journal")),
        ];
        let dom = ComboBox::new(&domains.iter().map(|d| d.1.as_str()).collect::<Vec<_>>());
        dom.set_current_index(domains.iter().position(|d| d.0 == self.audit_filter.borrow().1).or(Some(0)));
        let keys: Vec<String> = domains.iter().map(|d| d.0.to_string()).collect();
        dom.current_index_changed().connect(move |i| {
            let p = page();
            p.audit_filter.borrow_mut().1 = i.and_then(|i| keys.get(i).cloned()).unwrap_or_default();
            p.audit_index.set(0);
            p.load_audit();
        });
        bar.add_widget(&dom);
        let periods = [Some(1), Some(7), Some(30), Some(365), None];
        let per = ComboBox::new(&[&tr("24 heures"), &tr("7 jours"), &tr("30 jours"), &tr("1 an"), &tr("Tout")]);
        per.set_current_index(periods.iter().position(|p| *p == self.audit_filter.borrow().3).or(Some(2)));
        per.current_index_changed().connect(move |i| {
            let p = page();
            p.audit_filter.borrow_mut().3 = i.and_then(|i| periods.get(i).copied()).flatten();
            p.audit_index.set(0);
            p.load_audit();
        });
        bar.add_widget(&per);
        v.add_widget(&bar);
        // Conservation
        let keep = HBoxLayout::with_spacing(8);
        keep.add_widget(&ui::dim(&tr("Conserver")));
        let ret_values = [Some(30), Some(90), Some(365), Some(1095), None];
        let ret = ComboBox::new(&[&tr("30 jours"), &tr("90 jours"), &tr("1 an"), &tr("3 ans"), &tr("Pour toujours")]);
        keep.add_widget(&ret);
        keep.add_stretch();
        v.add_widget(&keep);
        let r2 = ret.clone();
        request(
            |a| a.get::<serde_json::Value>("/audit/settings", &[]),
            move |r| {
                if let Ok(s) = r {
                    let d = s.get("retentionDays").and_then(|x| x.as_i64());
                    r2.set_current_index(ret_values.iter().position(|v| *v == d).or(Some(4)));
                }
            },
        );
        ret.current_index_changed().connect(move |i| {
            let days = i.and_then(|i| ret_values.get(i).copied()).flatten();
            call(
                move |a| a.put::<_, serde_json::Value>("/audit/settings", &serde_json::json!({ "retentionDays": days })),
                move |_| {
                    app().toast(&match days {
                        None => tr("Le journal est gardé pour toujours"),
                        Some(d) => tr1("Le journal est gardé {0} jours", d),
                    }, Tone::Success);
                },
            );
        });
        let list = VBoxLayout::with_spacing(4);
        v.add_widget(&list);
        *self.audit_list.borrow_mut() = Some(list);
        self.body.add_widget(&card);
        let u2 = users.clone();
        request(
            |a| a.get::<Vec<AuditUser>>("/audit/users", &[]),
            move |r| {
                if let Ok(list) = r {
                    let mut names = vec![tr("Tous les utilisateurs")];
                    names.extend(list.iter().map(|u| u.username.clone()));
                    u2.set_items(&names.iter().map(String::as_str).collect::<Vec<_>>());
                    let cur = page().audit_filter.borrow().0;
                    u2.set_current_index(list.iter().position(|u| u.id == cur && cur.is_some()).map(|i| i + 1).or(Some(0)));
                    *page().audit_users.borrow_mut() = list;
                }
            },
        );
        users.current_index_changed().connect(|i| {
            let p = page();
            let id = i.filter(|i| *i > 0).and_then(|i| p.audit_users.borrow().get(i - 1).and_then(|u| u.id));
            p.audit_filter.borrow_mut().0 = id;
            p.audit_index.set(0);
            p.load_audit();
        });
        self.load_audit();
    }

    fn load_audit(&self) {
        let (user, action, q, days) = self.audit_filter.borrow().clone();
        let index = self.audit_index.get();
        request(
            move |a| {
                let mut p: Vec<(&str, String)> = vec![("offset", (index * AUDIT_PAGE).to_string()), ("limit", AUDIT_PAGE.to_string())];
                if let Some(u) = user {
                    p.push(("user", u.to_string()));
                }
                if !action.is_empty() {
                    p.push(("action", action.clone()));
                }
                if !q.trim().is_empty() {
                    p.push(("q", q.trim().to_string()));
                }
                if let Some(d) = days {
                    p.push(("from", format::instant(chrono::Local::now() - chrono::Duration::days(d))));
                }
                a.get::<AuditPage>("/audit", &p)
            },
            move |r| {
                let p = page();
                let Some(list) = p.audit_list.borrow().clone() else { return };
                list.clear();
                match r {
                    Ok(pg) => {
                        list.add_widget(&ui::dim(&match pg.total {
                            0 => tr("Aucune modification"),
                            1 => tr("1 modification"),
                            n => tr1("{0} modifications", n),
                        }));
                        if pg.entries.is_empty() {
                            list.add_widget(&ui::dim(&tr("Rien ne correspond à ces filtres.")));
                        }
                        for e in &pg.entries {
                            let row = HBoxLayout::with_spacing(10);
                            let when = e.at.as_ref().and_then(format::parse);
                            let t = Label::styled(&format::ddmm_hhmm(when), TextStyle::Body);
                            t.set_tone(Tone::Dim);
                            t.set_fixed_width(110);
                            row.add_widget(&t);
                            let who = Label::styled(&e.username, TextStyle::Strong);
                            who.set_fixed_width(110);
                            row.add_widget(&who);
                            let text = describe(e);
                            let l = ui::wrap(&text);
                            l.set_hexpand(true);
                            if let Some(d) = &e.details {
                                l.set_tool_tip(&serde_json::to_string_pretty(d).unwrap_or_default());
                            }
                            row.add_widget(&l);
                            list.add_widget(&row);
                        }
                        let pages = (pg.total as usize).div_ceil(AUDIT_PAGE).max(1);
                        if pages > 1 {
                            let pager = HBoxLayout::with_spacing(8);
                            pager.set_halign(Align::Center);
                            let prev = ui::icon_button(StandardIcon::ChevronLeft, &tr("Page précédente"));
                            prev.set_enabled(index > 0);
                            prev.clicked().connect(|_| {
                                let p = page();
                                p.audit_index.set(p.audit_index.get().saturating_sub(1));
                                p.load_audit();
                            });
                            let next = ui::icon_button(StandardIcon::ChevronRight, &tr("Page suivante"));
                            next.set_enabled(index + 1 < pages);
                            next.clicked().connect(|_| {
                                let p = page();
                                p.audit_index.set(p.audit_index.get() + 1);
                                p.load_audit();
                            });
                            pager.add_widget(&prev);
                            pager.add_widget(&Label::new(&format!("{} / {pages}", index + 1)));
                            pager.add_widget(&next);
                            list.add_widget(&pager);
                        }
                    }
                    Err(e) if e.missing() => list.add_widget(&ui::dim(&tr("Ce serveur ne tient pas encore de journal des modifications (ThermoBox 26.12 ou plus récent)."))),
                    Err(e) => list.add_widget(&ui::message("", &e.message, Tone::Error)),
                }
            },
        );
    }

    // ── Ressources ──────────────────────────────────────────────────────

    fn render_resources(&self) {
        let tiles = GridLayout::new();
        tiles.set_homogeneous(true);
        tiles.set_horizontal_spacing(12);
        let mut labels = Vec::new();
        for (i, (icon, t)) in [
            (StandardIcon::Computer, tr("Processeur")),
            (StandardIcon::Memory, tr("Mémoire Java")),
            (StandardIcon::Layers, tr("Threads")),
            (StandardIcon::Clock, tr("En marche depuis")),
        ]
        .iter()
        .enumerate()
        {
            let c = Card::new();
            let v = VBoxLayout::with_spacing(4);
            let h = HBoxLayout::with_spacing(6);
            let ic = Icon::sized(*icon, 14);
            ic.set_tone(Tone::Dim);
            h.add_widget(&ic);
            h.add_widget(&ui::dim(t));
            v.add_widget(&h);
            let val = Label::styled("—", TextStyle::Title);
            v.add_widget(&val);
            let note = ui::dim("");
            v.add_widget(&note);
            c.set_layout(&v);
            tiles.add_widget(&c, 0, i as i32);
            labels.push(val);
            labels.push(note);
        }
        self.body.add_widget(&tiles);
        *self.metric_tiles.borrow_mut() = labels;
        let grid = GridLayout::new();
        grid.set_homogeneous(true);
        grid.set_horizontal_spacing(12);
        grid.set_vertical_spacing(12);
        let mut charts = Vec::new();
        for (i, (t, unit)) in [(tr("Processeur"), "%"), (tr("Mémoire Java"), "Mo"), (tr("Threads"), ""), (tr("Pauses du ramasse-miettes"), "ms")]
            .iter()
            .enumerate()
        {
            let (card, v) = ui::panel(t);
            let c = chart::LineChart::new(200);
            c.set_unit(unit, Some(0.0));
            c.set_empty_text(&tr("Relevés en cours… (toutes les 3 secondes)"));
            v.add_widget(&c);
            grid.add_widget(&card, (i / 2) as i32, (i % 2) as i32);
            charts.push(c);
        }
        self.body.add_widget(&grid);
        *self.metric_charts.borrow_mut() = charts;
        self.draw_metrics();
        self.poll_metrics();
        self.metrics_timer.start();
    }

    fn poll_metrics(&self) {
        request(
            |a| a.get::<ServerMetrics>("/server/metrics", &[]),
            |r| {
                let p = page();
                match r {
                    Ok(m) => {
                        let mut q = p.metrics.borrow_mut();
                        q.push_back((chrono::Utc::now().timestamp_millis(), m));
                        while q.len() > METRICS_KEPT {
                            q.pop_front();
                        }
                        drop(q);
                        p.draw_metrics();
                    }
                    Err(e) => {
                        p.metrics_timer.stop();
                        if e.missing() {
                            p.body.add_widget(&ui::message(&tr("Disponible avec ThermoBox 26.12"), &tr("Ce serveur ne donne ni ses ressources ni ces réglages."), Tone::Neutral));
                        }
                    }
                }
            },
        );
    }

    fn draw_metrics(&self) {
        let q = self.metrics.borrow();
        let dark = theme::dark();
        let tiles = self.metric_tiles.borrow();
        if let (Some((_, m)), 8) = (q.back(), tiles.len()) {
            let n = |v: Option<f64>, d: usize| v.map(|x| format::num(x, d)).unwrap_or_else(|| "—".into());
            tiles[0].set_text(format!("{} %", n(m.process_cpu, 1)));
            tiles[1].set_text(tr2("machine : {0} % · {1} processeur(s)", n(m.system_cpu, 1), m.processors));
            tiles[2].set_text(format!("{} {}", format::num(m.heap_used_mb, 0), tr("Mo")));
            tiles[3].set_text(tr2("sur {0} Mo réservés, {1} Mo au plus", format::num(m.heap_committed_mb, 0), format::num(m.heap_max_mb, 0)));
            tiles[4].set_text(m.threads.to_string());
            let gc: f64 = q.iter().collect::<Vec<_>>().windows(2).map(|w| (w[1].1.gc_time_ms - w[0].1.gc_time_ms).max(0.0)).sum();
            tiles[5].set_text(tr1("pauses du ramasse-miettes : {0} ms sur la période", format::num(gc, 0)));
            tiles[6].set_text(format::duration(m.uptime_seconds));
            tiles[7].set_text(tr1("{0} passages du ramasse-miettes", m.gc_count));
        }
        let charts = self.metric_charts.borrow();
        if charts.len() != 4 {
            return;
        }
        let pts = |f: &dyn Fn(&ServerMetrics) -> Option<f64>| q.iter().filter_map(|(t, m)| f(m).map(|v| (*t, v))).collect::<Vec<_>>();
        charts[0].set_series(vec![
            chart::Series { area: true, ..chart::Series::line(&tr("ThermoBox"), theme::accent_shown(), pts(&|m| m.process_cpu)) },
            chart::Series::line(&tr("Machine"), chart::series_color(1, dark), pts(&|m| m.system_cpu)),
        ]);
        charts[1].set_series(vec![
            chart::Series { area: true, ..chart::Series::line(&tr("Utilisée"), theme::accent_shown(), pts(&|m| Some(m.heap_used_mb))) },
            chart::Series::line(&tr("Réservée"), chart::series_color(1, dark), pts(&|m| Some(m.heap_committed_mb))),
        ]);
        charts[2].set_series(vec![chart::Series::line(&tr("Threads"), theme::accent_shown(), pts(&|m| Some(m.threads as f64)))]);
        let gc: Vec<(i64, f64)> = q.iter().collect::<Vec<_>>().windows(2).map(|w| (w[1].0, (w[1].1.gc_time_ms - w[0].1.gc_time_ms).max(0.0))).collect();
        charts[3].set_series(vec![chart::Series::line(&tr("Pauses"), chart::series_color(4, dark), gc)]);
    }
}

fn logo_changed(info: ServerInfo) {
    let a = app();
    if let Some(s) = a.session() {
        ui::forget_images(&format!("logo:{}", s.api.base));
        a.remember_server(&s.api.base, info);
    }
    a.toast(&tr("Logo enregistré"), Tone::Success);
    page().header();
    page().render();
    a.update_navigation();
}

fn change_logo() {
    let a = app();
    a.app.pick_file(&a.win, &tr("Logo du serveur"), &[FileFilter::new(&tr("Images"), &["png", "jpg", "jpeg", "gif", "svg"])], |p| {
        let Some(p) = p else { return };
        let Ok(bytes) = std::fs::read(&p) else { return };
        let ct = match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
            "png" => "image/png",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            _ => "image/jpeg",
        };
        call(move |a| a.send_bytes::<ServerInfo>("PUT", "/server/logo", &[], &bytes, ct), logo_changed);
    });
}

// ── Mises à jour ────────────────────────────────────────────────────────

fn render_updates_into(host: &VBoxLayout, u: &UpdatesState) {
    host.clear();
    let head = HBoxLayout::with_spacing(10);
    let installed = VBoxLayout::with_spacing(2);
    installed.add_widget(&ui::dim(&tr("Version installée")));
    installed.add_widget(&Label::styled(&u.installed_version.clone().unwrap_or_else(|| "—".into()), TextStyle::Title));
    if let Some(d) = u.last_check.as_deref().and_then(format::parse_str) {
        installed.add_widget(&ui::dim(&tr1("Dernière vérification : {0}", format::ago(Some(d)))));
    }
    installed.set_hexpand(true);
    head.add_widget(&installed);
    let check = ui::button(StandardIcon::Refresh, &tr("Vérifier maintenant"), ButtonStyle::Tonal);
    let h = host.clone();
    check.clicked().connect(move |_| {
        let h = h.clone();
        call(|a| a.send::<serde_json::Value, UpdatesState>("POST", "/updates/check", None), move |u| {
            render_updates_into(&h, &u);
            app().update_badge.set(u.update_available);
            app().update_navigation();
            app().toast(&tr("Vérification faite"), Tone::Neutral);
        });
    });
    head.add_widget(&check);
    let (card, v) = ui::panel("");
    v.add_widget(&head);
    if let Some(notes) = u.installed_notes.as_ref().filter(|n| !n.is_empty()) {
        let e = Expander::new(&tr("Notes de cette version"));
        {
            // Notes de version en Markdown (titres, listes, code, liens).
            let md = Markdown::new();
            md.set_markdown(notes);
            e.set_widget(&md);
        }
        v.add_widget(&e);
    }
    host.add_widget(&card);
    if let Some(e) = &u.error {
        host.add_widget(&ui::message(&tr("La dernière vérification a échoué"), e, Tone::Error));
    }
    if u.automatic_install == Some(false) {
        host.add_widget(&ui::message(&tr("Installation automatique impossible sur ce serveur"), u.install_mode.as_deref().unwrap_or(""), Tone::Warning));
    }
    if let Some(i) = &u.installation {
        host.add_widget(&installation_card(i));
    }
    host.add_widget(&ui::section_title(&tr("Versions disponibles")));
    if u.available.is_empty() {
        host.add_widget(&ui::dim(&tr("Aucune version plus récente.")));
    }
    for v in u.available.iter().chain(u.older_versions.iter()) {
        host.add_widget(&version_card(v));
    }
}

fn installation_card(i: &Installation) -> Any {
    let (card, v) = ui::panel(&tr1("Installation de {0}", &i.target));
    let tone = match i.state.as_str() {
        "SUCCEEDED" | "DONE" => Tone::Success,
        "FAILED" => Tone::Error,
        _ => Tone::Accent,
    };
    let h = HBoxLayout::with_spacing(8);
    h.add_widget(&Badge::new(&i.state, tone));
    h.add_widget(&ui::dim(&tr2("Par {0}, le {1}", &i.user, format::full(i.finished_at.as_deref().or(Some(i.started_at.as_str())).and_then(format::parse_str)))));
    v.add_widget(&h);
    if !i.message.is_empty() {
        v.add_widget(&ui::wrap(&i.message));
    }
    for s in &i.steps {
        let r = HBoxLayout::with_spacing(6);
        let (icon, t) = match s.state.as_str() {
            "DONE" => (StandardIcon::Success, Tone::Success),
            "FAILED" => (StandardIcon::Error, Tone::Error),
            "RUNNING" => (StandardIcon::Sync, Tone::Accent),
            _ => (StandardIcon::Clock, Tone::Dim),
        };
        let ic = Icon::sized(icon, 14);
        ic.set_tone(t);
        r.add_widget(&ic);
        r.add_widget(&Label::new(&s.title));
        if !s.detail.is_empty() {
            r.add_widget(&ui::dim(&s.detail));
        }
        v.add_widget(&r);
    }
    if let Some(b) = &i.backup_file {
        v.add_widget(&ui::dim(&tr1("Sauvegarde de la base : {0}", b)));
    }
    card
}

fn version_card(ver: &AvailableVersion) -> Any {
    let (card, v) = ui::panel("");
    let h = HBoxLayout::with_spacing(8);
    h.add_widget(&Label::styled(&ver.version, TextStyle::Heading));
    if !ver.type_label.is_empty() {
        h.add_widget(&Badge::new(&ver.type_label, Tone::Neutral));
    }
    if ver.recommended {
        h.add_widget(&Badge::new(&tr("Recommandée"), Tone::Success));
    }
    if ver.prerelease {
        h.add_widget(&Badge::new(&tr("Préversion"), Tone::Warning));
    }
    if ver.older {
        h.add_widget(&Badge::new(&tr("Antérieure"), Tone::Neutral));
    }
    if ver.incompatible {
        h.add_widget(&Badge::new(&tr("Incompatible"), Tone::Error));
    }
    let sp = Label::new("");
    sp.set_hexpand(true);
    h.add_widget(&sp);
    if !ver.url.is_empty() {
        let gh = ui::button(StandardIcon::External, &tr("Sur GitHub"), ButtonStyle::Flat);
        let url = ver.url.clone();
        gh.clicked().connect(move |_| {
            let _ = app().app.open_url(&url);
        });
        h.add_widget(&gh);
    }
    let install = ui::button(StandardIcon::Download, &tr("Installer…"), if ver.older { ButtonStyle::Tonal } else { ButtonStyle::Accent });
    install.set_enabled(ver.blocked_by.is_none());
    let version = ver.version.clone();
    install.clicked().connect(move |_| prepare(version.clone()));
    h.add_widget(&install);
    v.add_widget(&h);
    if !ver.title.is_empty() && ver.title != ver.version {
        v.add_widget(&Label::styled(&ver.title, TextStyle::Strong));
    }
    let mut meta = Vec::new();
    if let Some(d) = ver.published_at.as_deref().and_then(format::parse_str) {
        meta.push(tr1("publiée le {0}", format::long_date(d)));
    }
    if !ver.channel.is_empty() {
        meta.push(ver.channel.clone());
    }
    if !meta.is_empty() {
        v.add_widget(&ui::dim(&meta.join(" · ")));
    }
    if let Some(m) = &ver.migration {
        v.add_widget(&ui::message(&tr("Opérations à prévoir"), m, Tone::Warning));
    }
    if let Some(b) = &ver.blocked_by {
        v.add_widget(&ui::message("", b, Tone::Warning));
    }
    if !ver.notes.is_empty() {
        let e = Expander::new(&tr("Notes de version"));
        {
            // Notes de version en Markdown (titres, listes, code, liens).
            let md = Markdown::new();
            md.set_markdown(&ver.notes);
            e.set_widget(&md);
        }
        v.add_widget(&e);
    }
    card
}

fn prepare(version: String) {
    let v2 = version.clone();
    call(
        move |a| a.get::<Preparation>(&format!("/updates/{}", url::form_urlencoded::byte_serialize(v2.as_bytes()).collect::<String>()), &[]),
        move |p| {
            let d = Dialog::new(&app().win, &tr("Installer une version"));
            d.set_width(600);
            let v = VBoxLayout::with_spacing(10);
            v.add_widget(&Label::styled(&tr2("{0} → {1}", p.installed_version.clone().unwrap_or_default(), &p.version.version), TextStyle::Heading));
            for c in &p.checks {
                let tone = match c.level.as_str() {
                    "ERROR" | "BLOCKING" => Tone::Error,
                    "WARNING" => Tone::Warning,
                    _ => Tone::Success,
                };
                v.add_widget(&ui::message(&c.title, &c.detail, tone));
            }
            if !p.simple_rollback {
                v.add_widget(&ui::message(&tr("Retour arrière non garanti"), &tr("Une sauvegarde de la base est faite avant l'installation : elle seule permettrait de revenir en arrière."), Tone::Warning));
            }
            let backup = CheckBox::new(&tr("Sauvegarder la base de données avant"), true);
            backup.set_enabled(!p.backup_required);
            v.add_widget(&backup);
            let risks = CheckBox::new(&tr("J'ai lu les avertissements et j'accepte les risques"), false);
            risks.set_visible(p.confirmation_required);
            v.add_widget(&risks);
            d.set_content(&v);
            d.add_button("install", &tr("Installer"), if p.simple_rollback { ButtonRole::Default } else { ButtonRole::Destructive });
            d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
            d.set_button_enabled("install", p.installable && !p.confirmation_required);
            let dd = d.clone();
            let installable = p.installable;
            risks.toggled().connect(move |on| dd.set_button_enabled("install", installable && *on));
            let dd = d.clone();
            d.rejected().connect(move |_| dd.close());
            let dd = d.clone();
            d.response().connect(move |r| {
                dd.close();
                if r != "install" {
                    return;
                }
                let body = serde_json::json!({ "backupDatabase": backup.is_checked(), "acceptRisks": risks.is_checked() });
                let version = version.clone();
                call(
                    move |a| a.post::<_, Installation>(&format!("/updates/{}/install", url::form_urlencoded::byte_serialize(version.as_bytes()).collect::<String>()), &body),
                    |_| {
                        app().toast(&tr("Installation lancée : le serveur redémarre sur la nouvelle version."), Tone::Accent);
                        page().render();
                    },
                );
            });
            d.show();
        },
    );
}

// ── Alertes ─────────────────────────────────────────────────────────────

fn load_alerts(host: VBoxLayout) {
    request(
        |a| a.get::<AlertOverview>("/alerts", &[]),
        move |r| {
            host.clear();
            match r {
                Ok(o) => render_alerts(&host, &o),
                Err(e) if e.missing() => {}
                Err(e) => host.add_widget(&ui::message(&tr("Alertes de température"), &e.message, Tone::Error)),
            }
        },
    );
}

fn reload_alerts() {
    page().render();
}

fn render_alerts(host: &VBoxLayout, o: &AlertOverview) {
    let (card, v) = ui::panel(&tr("Alertes de température"));
    let st = HBoxLayout::with_spacing(8);
    let s = &o.status;
    let mut text = if !s.enabled {
        tr("Désactivée sur ce serveur (THERMOBOX_ALERTS=false) : aucune salle n'est surveillée par lui.")
    } else {
        tr1("{0} salle(s) surveillée(s)", s.watched_rooms)
    };
    if let Some(t) = s.last_run.as_ref().and_then(format::parse) {
        text.push_str(&format!(" · {}", tr1("dernier passage {0}", format::ago(Some(t)))));
    }
    let l = ui::wrap(&text);
    l.set_hexpand(true);
    st.add_widget(&Label::styled(&tr("Surveillance des salles"), TextStyle::Strong));
    st.add_widget(&l);
    st.add_widget(&if !s.enabled {
        Badge::new(&tr("Désactivée"), Tone::Neutral)
    } else if s.last_error.is_some() {
        Badge::new(&tr("Erreur"), Tone::Error)
    } else if !o.active.is_empty() {
        Badge::new(&tr1("{0} en cours", o.active.len()), Tone::Error)
    } else {
        Badge::new(&tr("Tout va bien"), Tone::Success)
    });
    v.add_widget(&st);
    if let Some(e) = &s.last_error {
        v.add_widget(&ui::message("", e, Tone::Error));
    }
    for ev in &o.active {
        let text = format!(
            "{} · {} — {} ({}) · {}",
            ev.room_name.clone().unwrap_or_default(),
            ev.place,
            format::with_symbol(Some(ev.temperature)),
            tr1("consigne {0}", format::with_symbol(Some(ev.setpoint))),
            ev.rule_name
        );
        v.add_widget(&ui::message(&tr("Alerte en cours"), &text, Tone::Error));
    }
    for dl in &o.failed_deliveries {
        v.add_widget(&ui::message(&tr1("Message non envoyé · {0}", &dl.channel_name), dl.last_error.as_deref().unwrap_or(""), Tone::Warning));
    }
    host.add_widget(&card);

    // Canaux
    let (card, v) = ui::panel("");
    let h = HBoxLayout::with_spacing(8);
    let t = Label::styled(&tr("Canaux"), TextStyle::Heading);
    t.set_hexpand(true);
    h.add_widget(&t);
    let add = ui::button(StandardIcon::Add, &tr("Ajouter"), ButtonStyle::Tonal);
    add.clicked().connect(|_| channel_dialog(None));
    h.add_widget(&add);
    v.add_widget(&h);
    if o.channels.is_empty() {
        v.add_widget(&ui::empty_state(StandardIcon::Bell, &tr("Aucun canal"), &tr("Un e-mail (serveur SMTP) ou un webhook (Discord, Slack, Teams, n8n…) : où envoyer les alertes.")));
    }
    for c in &o.channels {
        let row = HBoxLayout::with_spacing(8);
        let sw = Switch::new(c.enabled);
        let id = c.id;
        sw.toggled().connect(move |on| {
            let on = *on;
            call(move |a| a.put::<_, AlertChannel>(&format!("/alerts/channels/{id}/enabled"), &serde_json::json!({ "enabled": on })), |_| {});
        });
        row.add_widget(&sw);
        let tx = VBoxLayout::with_spacing(0);
        tx.add_widget(&Label::styled(&c.name, TextStyle::Strong));
        let detail = if c.kind == "EMAIL" {
            c.email.as_ref().map(|e| format!("{} · {}", tr("E-mail"), e.recipients.join(", "))).unwrap_or_default()
        } else {
            c.webhook.as_ref().map(|w| format!("{} · {}", w.format, w.url_preview.clone().unwrap_or_default())).unwrap_or_default()
        };
        tx.add_widget(&ui::dim(&detail));
        if c.secret_unreadable {
            let w = Label::styled(&tr("Secrets illisibles : modifie le canal pour les saisir à nouveau."), TextStyle::Caption);
            w.set_tone(Tone::Error);
            tx.add_widget(&w);
        }
        tx.set_hexpand(true);
        row.add_widget(&tx);
        let test = ui::button(StandardIcon::Mail, &tr("Tester"), ButtonStyle::Flat);
        test.set_enabled(c.enabled);
        test.clicked().connect(move |_| {
            call(move |a| a.post::<_, serde_json::Value>(&format!("/alerts/channels/{id}/test"), &serde_json::json!({})), |r| {
                let ok = r.get("status").and_then(|s| s.as_str()).map(|s| s == "SENT").unwrap_or(true);
                let err = r.get("lastError").and_then(|s| s.as_str()).unwrap_or("").to_string();
                app().toast(&if ok { tr("Message de test envoyé") } else { format!("{} : {err}", tr("Échec de l'envoi")) }, if ok { Tone::Success } else { Tone::Error });
            });
        });
        row.add_widget(&test);
        let edit = ui::icon_button(StandardIcon::Edit, &tr("Modifier"));
        let cc = c.clone();
        edit.clicked().connect(move |_| channel_dialog(Some(cc.clone())));
        row.add_widget(&edit);
        let del = ui::icon_button(StandardIcon::Delete, &tr("Supprimer"));
        let name = c.name.clone();
        del.clicked().connect(move |_| {
            ui::confirm(&tr1("Supprimer « {0} » ?", &name), &tr("Les règles n'enverront plus rien par ce canal."), &tr("Supprimer"), true, move || {
                call(move |a| a.delete::<serde_json::Value>(&format!("/alerts/channels/{id}")), |_| reload_alerts());
            });
        });
        row.add_widget(&del);
        v.add_widget(&row);
    }
    host.add_widget(&card);

    // Règles
    let (card, v) = ui::panel("");
    let h = HBoxLayout::with_spacing(8);
    let t = Label::styled(&tr("Règles"), TextStyle::Heading);
    t.set_hexpand(true);
    h.add_widget(&t);
    let channels = o.channels.clone();
    let add = ui::button(StandardIcon::Add, &tr("Ajouter"), ButtonStyle::Tonal);
    let ch = channels.clone();
    add.clicked().connect(move |_| rule_dialog(None, ch.clone()));
    h.add_widget(&add);
    v.add_widget(&h);
    if o.rules.is_empty() {
        v.add_widget(&ui::empty_state(
            StandardIcon::Sliders,
            &tr("Aucune règle"),
            &tr("Quand alerter (écart à la consigne, durée), où (toute l'installation ou certains bâtiments, étages, salles) et quels canaux prévenir."),
        ));
    }
    for r in &o.rules {
        let row = HBoxLayout::with_spacing(8);
        let sw = Switch::new(r.enabled);
        let id = r.id;
        sw.toggled().connect(move |on| {
            let on = *on;
            call(move |a| a.put::<_, AlertRule>(&format!("/alerts/rules/{id}/enabled"), &serde_json::json!({ "enabled": on })), |_| {});
        });
        row.add_widget(&sw);
        let tx = VBoxLayout::with_spacing(0);
        tx.add_widget(&Label::styled(&r.name, TextStyle::Strong));
        let where_ = if r.global { tr("Toute l'installation") } else { r.scope.iter().map(|s| s.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ") };
        let detail = format!(
            "{} · {} · {}",
            tr1("plus de {0} au-dessus de la consigne", format::delta(Some(r.tolerance)).trim_start_matches('+')),
            tr1("pendant {0}", format::duration(r.min_duration_seconds)),
            where_
        );
        tx.add_widget(&ui::dim(&detail));
        let chans = r.channels.iter().map(|c| c.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ");
        tx.add_widget(&ui::dim(&if chans.is_empty() { tr("Aucun canal") } else { tr1("Prévient : {0}", chans) }));
        tx.set_hexpand(true);
        row.add_widget(&tx);
        let edit = ui::icon_button(StandardIcon::Edit, &tr("Modifier"));
        let (rr, ch) = (r.clone(), channels.clone());
        edit.clicked().connect(move |_| rule_dialog(Some(rr.clone()), ch.clone()));
        row.add_widget(&edit);
        let del = ui::icon_button(StandardIcon::Delete, &tr("Supprimer"));
        let name = r.name.clone();
        del.clicked().connect(move |_| {
            ui::confirm(&tr1("Supprimer « {0} » ?", &name), &tr("Ses alertes en cours se terminent."), &tr("Supprimer"), true, move || {
                call(move |a| a.delete::<serde_json::Value>(&format!("/alerts/rules/{id}")), |_| reload_alerts());
            });
        });
        row.add_widget(&del);
        v.add_widget(&row);
    }
    host.add_widget(&card);
}

fn channel_dialog(edit: Option<AlertChannel>) {
    let d = Dialog::new(&app().win, &if edit.is_some() { tr("Modifier le canal") } else { tr("Nouveau canal") });
    d.set_width(520);
    let v = VBoxLayout::with_spacing(10);
    let name = LineEdit::new();
    name.set_text(edit.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    v.add_widget(&ui::field(&tr("Nom"), &name, ""));
    let kind = SegmentedControl::new(&[&tr("E-mail"), &tr("Webhook")]);
    kind.set_current_index(Some(if edit.as_ref().map(|c| c.kind == "WEBHOOK").unwrap_or(false) { 1 } else { 0 }));
    kind.set_enabled(edit.is_none());
    v.add_widget(&ui::field(&tr("Type"), &kind, ""));
    // E-mail
    let email_box = VBoxLayout::with_spacing(8);
    let e = edit.as_ref().and_then(|c| c.email.clone());
    let host = LineEdit::new();
    host.set_text(e.as_ref().map(|x| x.host.clone()).unwrap_or_default());
    let port = NumberField::new(1.0, 65535.0, 1.0);
    port.set_value(e.as_ref().map(|x| x.port as f64).unwrap_or(587.0));
    let secs = ["STARTTLS", "SSL", "NONE"];
    let security = ComboBox::new(&[&tr("STARTTLS (port 587)"), &tr("SSL / TLS (port 465)"), &tr("Aucun (réseau de confiance seulement)")]);
    security.set_current_index(e.as_ref().and_then(|x| secs.iter().position(|s| *s == x.security)).or(Some(0)));
    let p2 = port.clone();
    security.current_index_changed().connect(move |i| p2.set_value([587.0, 465.0, 25.0][i.unwrap_or(0)]));
    let user = LineEdit::new();
    user.set_text(e.as_ref().and_then(|x| x.username.clone()).unwrap_or_default());
    let pass = LineEdit::password();
    pass.set_placeholder_text(&if e.as_ref().map(|x| x.password_set).unwrap_or(false) { tr("Inchangé") } else { String::new() });
    let from = LineEdit::new();
    from.set_text(e.as_ref().map(|x| x.from.clone()).unwrap_or_default());
    let to = LineEdit::new();
    to.set_text(e.as_ref().map(|x| x.recipients.join(", ")).unwrap_or_default());
    let r1 = HBoxLayout::with_spacing(8);
    r1.add_widget(&ui::field(&tr("Serveur SMTP"), &host, ""));
    r1.add_widget(&ui::field(&tr("Port"), &port, ""));
    email_box.add_widget(&r1);
    email_box.add_widget(&ui::field(&tr("Chiffrement"), &security, ""));
    let r2 = HBoxLayout::with_spacing(8);
    r2.add_widget(&ui::field(&tr("Identifiant (facultatif)"), &user, ""));
    r2.add_widget(&ui::field(&tr("Mot de passe"), &pass, ""));
    email_box.add_widget(&r2);
    email_box.add_widget(&ui::field(&tr("Expéditeur"), &from, ""));
    email_box.add_widget(&ui::field(&tr("Destinataires"), &to, &tr("Séparés par des virgules")));
    v.add_widget(&email_box);
    // Webhook
    let hook_box = VBoxLayout::with_spacing(8);
    let w = edit.as_ref().and_then(|c| c.webhook.clone());
    let fmts = ["DISCORD", "SLACK", "GENERIC"];
    let fmt = ComboBox::new(&["Discord", &tr("Slack, Mattermost, Rocket.Chat, Teams"), &tr("Générique (JSON)")]);
    fmt.set_current_index(w.as_ref().and_then(|x| fmts.iter().position(|f| *f == x.format)).or(Some(0)));
    let url = LineEdit::new();
    url.set_placeholder_text(&if w.as_ref().map(|x| x.url_set).unwrap_or(false) { w.as_ref().and_then(|x| x.url_preview.clone()).unwrap_or_else(|| tr("Inchangée")) } else { "https://…".into() });
    let auth = LineEdit::password();
    auth.set_placeholder_text(&if w.as_ref().map(|x| x.authorization_set).unwrap_or(false) { tr("Inchangé") } else { tr("Facultatif") });
    hook_box.add_widget(&ui::field(&tr("Format"), &fmt, ""));
    hook_box.add_widget(&ui::field(&tr("Adresse du webhook"), &url, ""));
    hook_box.add_widget(&ui::field(&tr("En-tête Authorization"), &auth, ""));
    v.add_widget(&hook_box);
    let is_hook = kind.current_index() == Some(1);
    email_box.set_visible(!is_hook);
    hook_box.set_visible(is_hook);
    let (eb, hb) = (Any(email_box.widget_id()), Any(hook_box.widget_id()));
    kind.current_index_changed().connect(move |i| {
        eb.set_visible(*i != Some(1));
        hb.set_visible(*i == Some(1));
    });
    let enabled = Switch::new(edit.as_ref().map(|c| c.enabled).unwrap_or(true));
    v.add_widget(&ui::setting_row(&tr("Actif"), "", &enabled));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r != "save" {
            return;
        }
        let hook = kind.current_index() == Some(1);
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s.trim().to_string()) };
        let body = if hook {
            serde_json::json!({
                "name": name.text().trim(), "kind": "WEBHOOK", "enabled": enabled.is_checked(),
                "webhook": { "format": fmts[fmt.current_index().unwrap_or(0)], "url": opt(url.text()), "authorization": opt(auth.text()) }
            })
        } else {
            serde_json::json!({
                "name": name.text().trim(), "kind": "EMAIL", "enabled": enabled.is_checked(),
                "email": {
                    "host": host.text().trim(), "port": port.value() as u16, "security": secs[security.current_index().unwrap_or(0)],
                    "username": opt(user.text()), "password": opt(pass.text()), "from": from.text().trim(),
                    "recipients": to.text().split([',', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()
                }
            })
        };
        let id = edit.as_ref().map(|c| c.id);
        call(
            move |a| match id {
                Some(id) => a.put::<_, AlertChannel>(&format!("/alerts/channels/{id}"), &body),
                None => a.post::<_, AlertChannel>("/alerts/channels", &body),
            },
            |c| {
                app().toast(&tr1("Canal « {0} » enregistré", &c.name), Tone::Success);
                reload_alerts();
            },
        );
    });
    d.show();
}

fn rule_dialog(edit: Option<AlertRule>, channels: Vec<AlertChannel>) {
    let d = Dialog::new(&app().win, &if edit.is_some() { tr("Modifier la règle") } else { tr("Nouvelle règle") });
    d.set_width(560);
    let v = VBoxLayout::with_spacing(10);
    let name = LineEdit::new();
    name.set_text(edit.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| tr("Trop chaud")));
    v.add_widget(&ui::field(&tr("Nom"), &name, ""));
    let tol = NumberField::new(0.0, 20.0, 0.5);
    tol.set_digits(1);
    tol.set_value(edit.as_ref().map(|r| r.tolerance).unwrap_or(2.0));
    v.add_widget(&ui::setting_row(&tr("Écart au-dessus de la consigne (°C)"), "", &tol));
    let mins = |s: i64| (s / 60) as f64;
    let dur = NumberField::new(0.0, 360.0, 1.0);
    dur.set_value(mins(edit.as_ref().map(|r| r.min_duration_seconds).unwrap_or(900)));
    v.add_widget(&ui::setting_row(&tr("Pendant au moins (minutes)"), "", &dur));
    let clear = NumberField::new(0.0, 360.0, 1.0);
    clear.set_value(mins(edit.as_ref().map(|r| r.clear_after_seconds).unwrap_or(600)));
    v.add_widget(&ui::setting_row(&tr("Terminée après (minutes sous le seuil)"), "", &clear));
    let remind = NumberField::new(0.0, 10080.0, 5.0);
    remind.set_value(mins(edit.as_ref().map(|r| r.reminder_seconds).unwrap_or(0)));
    v.add_widget(&ui::setting_row(&tr("Rappel (minutes, 0 : aucun)"), "", &remind));
    let resolved = Switch::new(edit.as_ref().map(|r| r.notify_resolution).unwrap_or(true));
    v.add_widget(&ui::setting_row(&tr("Prévenir quand c'est rentré dans l'ordre"), "", &resolved));
    let global = Switch::new(edit.as_ref().map(|r| r.global).unwrap_or(true));
    v.add_widget(&ui::setting_row(&tr("Toute l'installation"), &tr("Sinon : les bâtiments, étages et salles cochés"), &global));
    let scope: Rc<RefCell<HashSet<i64>>> = Rc::new(RefCell::new(edit.as_ref().map(|r| r.scope.iter().map(|s| s.id).collect()).unwrap_or_default()));
    let scroll = ScrollArea::new();
    scroll.set_minimum_size(400, 160);
    let sv = VBoxLayout::with_spacing(2);
    if let Some(tree) = app().tree() {
        let ix = Index::new(&tree);
        fn walk<'a>(ix: &Index<'a>, p: Option<i64>, depth: i32, out: &mut Vec<(&'a crate::api::models::Node, i32)>) {
            for c in ix.children(p) {
                if c.kind == crate::api::models::RoomKind::Device {
                    continue;
                }
                out.push((c, depth));
                walk(ix, Some(c.id), depth + 1, out);
            }
        }
        let mut all = Vec::new();
        walk(&ix, None, 0, &mut all);
        for (n, depth) in all {
            let c = CheckBox::new(&n.name(), scope.borrow().contains(&n.id));
            c.set_margins(Margins { left: depth * 20, top: 0, right: 0, bottom: 0 });
            let (st, id) = (scope.clone(), n.id);
            c.toggled().connect(move |on| {
                if *on {
                    st.borrow_mut().insert(id);
                } else {
                    st.borrow_mut().remove(&id);
                }
            });
            sv.add_widget(&c);
        }
    }
    scroll.set_widget(&sv);
    scroll.set_visible(!global.is_checked());
    v.add_widget(&scroll);
    let sw = Any(scroll.widget_id());
    global.toggled().connect(move |on| sw.set_visible(!on));
    v.add_widget(&Label::styled(&tr("Canaux à prévenir"), TextStyle::Strong));
    let chosen: Rc<RefCell<HashSet<i64>>> = Rc::new(RefCell::new(
        edit.as_ref().map(|r| r.channels.iter().map(|c| c.id).collect()).unwrap_or_else(|| channels.iter().map(|c| c.id).collect()),
    ));
    if channels.is_empty() {
        v.add_widget(&ui::dim(&tr("Aucun canal : ajoute d'abord un e-mail ou un webhook.")));
    }
    for c in &channels {
        let cb = CheckBox::new(&c.name, chosen.borrow().contains(&c.id));
        let (st, id) = (chosen.clone(), c.id);
        cb.toggled().connect(move |on| {
            if *on {
                st.borrow_mut().insert(id);
            } else {
                st.borrow_mut().remove(&id);
            }
        });
        v.add_widget(&cb);
    }
    let enabled = Switch::new(edit.as_ref().map(|r| r.enabled).unwrap_or(true));
    v.add_widget(&ui::setting_row(&tr("Active"), "", &enabled));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r != "save" {
            return;
        }
        let body = serde_json::json!({
            "name": name.text().trim(),
            "enabled": enabled.is_checked(),
            "tolerance": tol.value(),
            "minDurationSeconds": (dur.value() * 60.0) as i64,
            "clearAfterSeconds": (clear.value() * 60.0) as i64,
            "reminderSeconds": (remind.value() * 60.0) as i64,
            "notifyResolution": resolved.is_checked(),
            "global": global.is_checked(),
            "scope": if global.is_checked() { Vec::new() } else { scope.borrow().iter().copied().collect::<Vec<_>>() },
            "channels": chosen.borrow().iter().copied().collect::<Vec<_>>(),
        });
        let id = edit.as_ref().map(|r| r.id);
        call(
            move |a| match id {
                Some(id) => a.put::<_, AlertRule>(&format!("/alerts/rules/{id}"), &body),
                None => a.post::<_, AlertRule>("/alerts/rules", &body),
            },
            |r| {
                app().toast(&tr1("Règle « {0} » enregistrée", &r.name), Tone::Success);
                reload_alerts();
            },
        );
    });
    d.show();
}

// ── Journal : une ligne lisible par entrée ──────────────────────────────

fn describe(e: &crate::api::models::AuditEntry) -> String {
    let name = e.target_name.clone().or(e.target_id.map(|i| format!("#{i}"))).unwrap_or_default();
    let (domain, act) = e.action.split_once('.').unwrap_or((e.action.as_str(), ""));
    let changes = e.details.as_ref().and_then(|d| d.get("changes")).cloned().unwrap_or(serde_json::Value::Null);
    let t = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_f64()).map(|x| format::with_symbol(Some(x))).unwrap_or_else(|| "—".into());
    let verb = match act {
        "create" => tr("a créé"),
        "delete" => tr("a supprimé"),
        "move" => tr("a déplacé"),
        "enable" => tr("a activé"),
        "disable" => tr("a désactivé"),
        _ => tr("a modifié"),
    };
    match domain {
        "setpoint" => tr2("a réglé la consigne de {0} sur {1}", &name, t(changes.get("value").or(changes.get("setpoint")))),
        "element" => format!("{verb} {name}"),
        "measurement" | "roomtemp" => format!("{verb} {} {name}", tr("une mesure de")),
        "user" => format!("{verb} {} {name}", tr("le compte")),
        "users" => tr("a importé des comptes"),
        "group" => format!("{verb} {} {name}", tr("le groupe")),
        "channel" => format!("{verb} {} {name}", tr("le canal")),
        "rule" => format!("{verb} {} {name}", tr("la règle")),
        "logo" => tr("a changé le logo du serveur"),
        "limits" => tr("a changé les températures acceptées"),
        "name" => tr("a changé le nom du serveur"),
        "style" => tr("a changé le style"),
        "update" => tr1("a lancé l'installation de {0}", &name),
        "account" => tr("a changé un mot de passe"),
        "audit" => tr("a changé la conservation du journal"),
        _ => format!("{} {name}", e.action),
    }
}

#[allow(dead_code)]
fn _unused() {
    let _ = api::readable;
}
