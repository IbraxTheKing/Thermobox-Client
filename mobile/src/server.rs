//! Serveur (administrateurs) : ressources, mises à jour, journal, plugins,
//! style. Les alertes et les réglages fins restent sur l'ordinateur et dans
//! l'application officielle.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};
use serde_json::{json, Value};

use crate::api::models::{AuditPage, ServerMetrics, Settings, UpdatesState};
use crate::app::{app, call, request};
use crate::chart::{self, LineChart};
use crate::i18n::{tr, tr1, tr2};
use crate::{format, page, row, theme, ui};

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("server", move |_| Screen::new(tr("Serveur"), &home(&n)));
    nav.register("resources", |_| {
        let r = Rc::new(Resources::build());
        let (a, b) = (r.clone(), r.clone());
        // Relevées seulement tant que l'écran est visible
        Screen::new(tr("Ressources"), &r.root)
            .on_appear(move || {
                a.poll();
                a.timer.start();
            })
            .on_disappear(move || b.timer.stop())
    });
    nav.register("updates", |_| Screen::new(tr("Mises à jour"), &updates()));
    nav.register("log", |_| Screen::new(tr("Journal"), &log()));
    nav.register("plugins", |_| {
        let (root, body) = page(&tr("Plugins"), "");
        let v = VBoxLayout::with_spacing(14);
        body.add_widget(&v);
        crate::server_plugins::render(&v);
        Screen::new(tr("Plugins"), &root)
    });
    let _ = nav.push("server");
    nav
}

fn home(nav: &Navigator) -> ScrollArea {
    let a = app();
    let base = a.session().map(|s| s.api.base).unwrap_or_default();
    let version = a.servers.borrow().get(&base).map(|i| i.version.clone()).unwrap_or_default();
    let (root, body) = page(&a.server_label(&base), &format!("ThermoBox {version} · {}", crate::api::readable(&base)));
    let (card, v) = ui::panel("");
    let open = |route: &'static str| -> Option<Box<dyn Fn()>> {
        let nav = nav.clone();
        Some(Box::new(move || {
            let _ = nav.push(route);
        }))
    };
    v.add_widget(&row(StandardIcon::Chart, &tr("Ressources"), &tr("Processeur, mémoire, threads"), open("resources")));
    v.add_widget(&Separator::new());
    v.add_widget(&row(StandardIcon::CloudDownload, &tr("Mises à jour"), &tr("Version installée, versions disponibles"), open("updates")));
    v.add_widget(&Separator::new());
    v.add_widget(&row(StandardIcon::Document, &tr("Journal"), &tr("Qui a changé quoi"), open("log")));
    if crate::server_plugins::available() {
        v.add_widget(&Separator::new());
        v.add_widget(&row(StandardIcon::Extensions, &tr("Plugins"), &tr("PluginEngine et plugins du serveur"), open("plugins")));
    }
    body.add_widget(&card);
    let (card, v) = ui::panel(&tr("Style"));
    let sw = Switch::new(*a.style.borrow() == "panel");
    v.add_widget(&ui::setting_row(&tr("Style panneau de configuration"), &tr("Réglage administrateur : s'applique à tout le monde, sur tous les appareils."), &sw));
    sw.toggled().connect(|on| {
        let style = if *on { "panel" } else { "glass" };
        call(
            move |a| a.put::<_, Settings>("/settings", &json!({ "style": style })),
            |s| {
                *app().style.borrow_mut() = s.style;
                app().prefs_changed.emit(&());
            },
        );
    });
    body.add_widget(&card);
    root
}

// ── Ressources ──────────────────────────────────────────────────────────

struct Resources {
    root: ScrollArea,
    figures: Label,
    charts: [LineChart; 2],
    timer: Timer,
    seen: Rc<RefCell<VecDeque<(i64, ServerMetrics)>>>,
}

impl Resources {
    fn build() -> Self {
        let (root, body) = page(&tr("Ressources"), "");
        let (card, v) = ui::panel("");
        let figures = ui::wrap(&tr("Chargement…"));
        v.add_widget(&figures);
        body.add_widget(&card);
        let charts = [(tr("Processeur"), "%"), (tr("Mémoire Java"), "Mo")].map(|(t, unit)| {
            let (card, v) = ui::panel(&t);
            let c = LineChart::new(170);
            c.set_unit(unit, Some(0.0));
            v.add_widget(&c);
            body.add_widget(&card);
            c
        });
        let me = Self { root, figures, charts, timer: Timer::with_interval(5000), seen: Rc::default() };
        let (f, c, s) = (me.figures.clone(), me.charts.clone(), me.seen.clone());
        me.timer.timeout().connect(move |_| read(f.clone(), c.clone(), s.clone()));
        me
    }

    fn poll(&self) {
        read(self.figures.clone(), self.charts.clone(), self.seen.clone());
    }
}

fn read(figures: Label, charts: [LineChart; 2], seen: Rc<RefCell<VecDeque<(i64, ServerMetrics)>>>) {
    request(
        |a| a.get::<ServerMetrics>("/server/metrics", &[]),
        move |r| {
            let m = match r {
                Ok(m) => m,
                Err(e) => return figures.set_text(e.message),
            };
            let n = |v: Option<f64>| v.map(|x| format::num(x, 1)).unwrap_or_else(|| "—".into());
            figures.set_text(
                [
                    tr2("Processeur : {0} % (machine : {1} %)", n(m.process_cpu), n(m.system_cpu)),
                    tr2("Mémoire Java : {0} Mo sur {1} Mo au plus", format::num(m.heap_used_mb, 0), format::num(m.heap_max_mb, 0)),
                    tr1("Threads : {0}", m.threads),
                    tr1("En marche depuis {0}", format::duration(m.uptime_seconds)),
                ]
                .join("\n"),
            );
            let mut q = seen.borrow_mut();
            q.push_back((chrono::Utc::now().timestamp_millis(), m));
            while q.len() > 120 {
                q.pop_front();
            }
            let line = |name: String, f: &dyn Fn(&ServerMetrics) -> Option<f64>| {
                vec![chart::Series { area: true, ..chart::Series::line(&name, theme::accent_shown(), q.iter().filter_map(|(t, m)| f(m).map(|v| (*t, v))).collect()) }]
            };
            charts[0].set_series(line(tr("ThermoBox"), &|m| m.process_cpu));
            charts[1].set_series(line(tr("Utilisée"), &|m| Some(m.heap_used_mb)));
        },
    );
}

// ── Mises à jour ────────────────────────────────────────────────────────

fn updates() -> ScrollArea {
    let (root, body) = page(&tr("Mises à jour"), "");
    let host = VBoxLayout::with_spacing(14);
    host.add_widget(&ui::loading(&tr("Chargement…")));
    body.add_widget(&host);
    let h = host.clone();
    let show = move |u: UpdatesState| {
        h.clear();
        let (card, v) = ui::panel("");
        v.add_widget(&row(StandardIcon::Info, &tr1("Version {0}", u.installed_version.clone().unwrap_or_default()), &tr1("Canal {0}", &u.channel), None));
        if let Some(e) = &u.error {
            v.add_widget(&ui::message("", e, Tone::Warning));
        }
        let mut shown = Vec::new();
        for x in [&u.latest_patch, &u.latest_feature].into_iter().flatten() {
            if shown.contains(&x.version) {
                continue;
            }
            shown.push(x.version.clone());
            v.add_widget(&row(StandardIcon::CloudDownload, &tr1("ThermoBox {0} est disponible", &x.version), &x.type_label, None));
        }
        if shown.is_empty() {
            v.add_widget(&row(StandardIcon::Check, &tr("Le serveur est à jour"), "", None));
        } else {
            v.add_widget(&ui::dim(&tr("L'installation (sauvegarde, vérifications, redémarrage) se lance depuis l'ordinateur ou l'application officielle.")));
        }
        h.add_widget(&card);
    };
    let show = Rc::new(show);
    let s = show.clone();
    request(|a| a.get::<UpdatesState>("/updates", &[]), move |r| match r {
        Ok(u) => s(u),
        Err(e) => {
            host.clear();
            host.add_widget(&ui::message(&tr("Mises à jour indisponibles"), &e.message, Tone::Warning));
        }
    });
    let check = ui::button(StandardIcon::Refresh, &tr("Rechercher"), ButtonStyle::Tonal);
    check.clicked().connect(move |_| {
        let s = show.clone();
        call(|a| a.send::<Value, UpdatesState>("POST", "/updates/check", None), move |u| s(u));
    });
    body.add_widget(&check);
    root
}

// ── Journal ─────────────────────────────────────────────────────────────

fn log() -> VBoxLayout {
    let root = VBoxLayout::with_spacing(12);
    root.set_margins(Margins { left: 16, top: 14, right: 16, bottom: 0 });
    root.add_widget(&Label::styled(&tr("Journal"), TextStyle::LargeTitle));
    let state = ui::dim(&tr("Chargement…"));
    root.add_widget(&state);
    let list = ListWidget::new();
    list.set_vexpand(true);
    list.set_accessible_name(&tr("Journal"));
    root.add_widget(&list);
    request(
        |a| a.get::<AuditPage>("/audit", &[("limit", "200".into()), ("offset", "0".into())]),
        move |r| match r {
            Ok(p) => {
                state.set_text(tr1("Les {0} dernières modifications", p.entries.len()));
                list.set_items(
                    p.entries
                        .iter()
                        .map(|e| ListItem { title: format!("{} {}", e.username, crate::audit::describe(e)), subtitle: Some(format::full(format::opt(&e.at))), ..Default::default() })
                        .collect(),
                );
            }
            Err(e) => state.set_text(e.message),
        },
    );
    root
}
