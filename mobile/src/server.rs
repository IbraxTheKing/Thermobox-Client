//! Serveur (administrateurs) : alertes, mises à jour, journal, ressources,
//! réglages, plugins.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{Navigator, Screen};
use serde_json::{json, Value};

use crate::api::models::{
    AlertOverview, AuditPage, AuditUser, AvailableVersion, Installation, Preparation, ServerInfo, ServerMetrics, Settings, TemperatureLimits, TemperatureRange, UpdatesState,
};
use crate::app::{act, app, call, request, OrToast};
use crate::chart::{self, LineChart};
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, field, page, Group};
use crate::{format, theme, ui};

pub fn register(nav: &Navigator) {
    let n = nav.clone();
    nav.register("server", move |_| {
        let (root, body, host) = home(&n);
        let n = n.clone();
        let _ = body;
        Screen::new(tr("Serveur"), &root).on_appear(move || fill(&n, &host))
    });
    crate::alerts::register(nav);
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
    nav.register("log", |_| Screen::new(tr("Journal"), &Log::build()));
    nav.register("settings", |_| Screen::new(tr("Réglages du serveur"), &settings()));
    nav.register("plugins", |_| {
        let (root, body) = page(&tr("Plugins"), &tr("Ceux du serveur"));
        let v = VBoxLayout::with_spacing(14);
        body.add_widget(&v);
        crate::server_plugins::render(&v);
        Screen::new(tr("Plugins"), &root)
    });
}

fn open(nav: &Navigator, route: &'static str) -> impl Fn() + 'static {
    let nav = nav.clone();
    move || {
        let _ = nav.push(route);
    }
}

fn home(nav: &Navigator) -> (ScrollArea, VBoxLayout, VBoxLayout) {
    let a = app();
    let base = a.session().map(|s| s.api.base).unwrap_or_default();
    let version = a.servers.borrow().get(&base).map(|i| i.version.clone()).unwrap_or_default();
    let (root, body) = page(&tr("Serveur"), &format!("{}, ThermoBox {version}", a.server_label(&base)));
    a.set_actions("server", vec![act(StandardIcon::Settings, &tr("Réglages du serveur"), open(nav, "settings"))]);
    let host = VBoxLayout::with_spacing(8);
    body.add_widget(&host);
    (root, body, host)
}

/// Ce que l'accueil du serveur montre ; chaque part peut manquer.
type Summary = (Option<UpdatesState>, Option<ServerMetrics>, Option<AlertOverview>, Option<AuditPage>);

fn fill(nav: &Navigator, host: &VBoxLayout) {
    let (nav, host) = (nav.clone(), host.clone());
    request(
        |a| -> crate::api::ApiResult<Summary> {
            Ok((a.get("/updates", &[]).ok(), a.get("/server/metrics", &[]).ok(), a.get("/alerts", &[]).ok(), a.get("/audit", &[("limit", "3".into())]).ok()))
        },
        move |r| {
            let Ok((updates, metrics, alerts, audit)) = r else { return };
            host.clear();
            if let Some(v) = updates.as_ref().filter(|u| u.update_available).and_then(|u| u.latest_patch.as_ref().or(u.latest_feature.as_ref()).or(u.available.first())) {
                let mut g = Group::new();
                let row = g.go(StandardIcon::CloudDownload, &tr1("{0} est disponible", &v.version), &tr("Notes de version et installation"), open(&nav, "updates"));
                row.set_tint(Some(theme::accent_shown().with_alpha(60)));
                host.add_widget(&g.build());
            }
            if let Some(m) = &metrics {
                let row = HBoxLayout::with_spacing(8);
                row.set_homogeneous(true);
                let cpu = m.process_cpu.map(|x| format!("{} %", format::num(x, 0))).unwrap_or_else(|| "—".into());
                for (i, (t, v)) in [(tr("Processeur"), cpu), (tr("Mémoire"), tr1("{0} Mo", format::num(m.heap_used_mb, 0)))].into_iter().enumerate() {
                    let c = Card::new();
                    c.set_hexpand(true);
                    c.set_corner_radius(28);
                    c.add_native_class(["shape-bl", "shape-tr"][i]);
                    c.set_padding_margins(Margins { left: 20, top: 16, right: 16, bottom: 16 });
                    let b = VBoxLayout::with_spacing(2);
                    b.add_widget(&ui::dim(&t));
                    b.add_widget(&Label::styled(&v, TextStyle::Numeric));
                    c.set_layout(&b);
                    c.on_click(open(&nav, "resources"));
                    row.add_widget(&c);
                }
                host.add_widget(&row);
            }
            let mut g = Group::new();
            let about = match &alerts {
                Some(o) if !o.active.is_empty() => tr2("{0} en cours, {1} règle(s)", o.active.len(), o.rules.len()),
                Some(o) => tr1("Rien en cours, {0} règle(s)", o.rules.len()),
                None => tr("Règles et canaux"),
            };
            let icon = Icon::sized(StandardIcon::ChevronRight, 20);
            icon.set_tone(Tone::Dim);
            let end = HBoxLayout::with_spacing(8);
            if let Some(o) = alerts.as_ref().filter(|o| !o.active.is_empty()) {
                let b = Badge::new(&o.active.len().to_string(), Tone::Error);
                b.set_valign(Align::Center);
                end.add_widget(&b);
            }
            icon.set_valign(Align::Center);
            end.add_widget(&icon);
            g.with(Some(StandardIcon::Bell), &tr("Alertes"), &about, &end).on_click(open(&nav, "alerts"));
            let installed = updates.as_ref().and_then(|u| u.installed_version.clone()).map(|v| tr1("Installée : {0}", v)).unwrap_or_default();
            g.go(StandardIcon::CloudDownload, &tr("Mises à jour"), &installed, open(&nav, "updates"));
            g.go(StandardIcon::Performance, &tr("Ressources"), &tr("Processeur, mémoire, threads"), open(&nav, "resources"));
            g.go(StandardIcon::Settings, &tr("Réglages du serveur"), &tr("Nom, logo, températures, mode Pro"), open(&nav, "settings"));
            if crate::server_plugins::available() {
                g.go(StandardIcon::Extensions, &tr("Plugins"), &tr("PluginEngine et plugins du serveur"), open(&nav, "plugins"));
            }
            host.add_widget(&g.build());
            if let Some(p) = audit.filter(|p| !p.entries.is_empty()) {
                host.add_widget(&kit::section(&tr("Journal")));
                host.add_widget(&entries(&p));
                let b = PushButton::new(&tr("Voir tout le journal"));
                b.set_style(ButtonStyle::Tonal);
                kit::action(&b, true);
                let f = open(&nav, "log");
                b.clicked().connect(move |_| f());
                host.add_widget(&b);
            }
        },
    );
}

fn entries(p: &AuditPage) -> VBoxLayout {
    let mut g = Group::new();
    for e in &p.entries {
        let icon = match e.action.split('.').next().unwrap_or("") {
            "setpoint" | "limits" => StandardIcon::Thermometer,
            "element" | "measurement" => StandardIcon::Building,
            "user" | "users" | "group" | "account" => StandardIcon::Users,
            "rule" | "channel" => StandardIcon::Bell,
            "update" => StandardIcon::CloudDownload,
            _ => StandardIcon::Settings,
        };
        let when = e.at.as_ref().and_then(format::parse);
        g.info(icon, &format!("{} {}", e.username, crate::audit::describe(e)), &format::ago(when));
    }
    g.build()
}

// ── Ressources ──────────────────────────────────────────────────────────

struct Resources {
    root: ScrollArea,
    figures: VBoxLayout,
    charts: [LineChart; 3],
    timer: Timer,
    seen: Rc<RefCell<VecDeque<(i64, ServerMetrics)>>>,
}

impl Resources {
    fn build() -> Self {
        let (root, body) = page(&tr("Ressources"), &tr("Relevées toutes les 5 secondes"));
        let figures = VBoxLayout::new();
        figures.add_widget(&ui::loading(&tr("Chargement…")));
        body.add_widget(&figures);
        let charts = [(tr("Processeur"), "%"), (tr("Mémoire Java"), "Mo"), (tr("Threads"), "")].map(|(t, unit)| {
            body.add_widget(&kit::section(&t));
            let (card, v) = kit::block();
            let c = LineChart::new(150);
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

fn read(figures: VBoxLayout, charts: [LineChart; 3], seen: Rc<RefCell<VecDeque<(i64, ServerMetrics)>>>) {
    request(
        |a| a.get::<ServerMetrics>("/server/metrics", &[]),
        move |r| {
            let m = match r {
                Ok(m) => m,
                Err(e) => {
                    figures.clear();
                    figures.add_widget(&ui::message("", &e.message, Tone::Error));
                    return;
                }
            };
            let n = |v: Option<f64>| v.map(|x| format!("{} %", format::num(x, 1))).unwrap_or_else(|| "—".into());
            let mut g = Group::new();
            for (t, v) in [
                (tr("Processeur"), n(m.process_cpu)),
                (tr("Machine entière"), n(m.system_cpu)),
                (tr("Mémoire Java"), tr2("{0} Mo sur {1} Mo", format::num(m.heap_used_mb, 0), format::num(m.heap_max_mb, 0))),
                (tr("Pauses du ramasse-miettes"), tr2("{0}, {1} ms en tout", m.gc_count, format::num(m.gc_time_ms, 0))),
                (tr("En marche depuis"), format::duration(m.uptime_seconds)),
            ] {
                let l = Label::styled(&v, TextStyle::Body);
                l.set_tone(Tone::Dim);
                g.with(None, &t, "", &l);
            }
            figures.clear();
            figures.add_widget(&g.build());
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
            charts[2].set_series(line(tr("Threads"), &|m| Some(m.threads as f64)));
        },
    );
}

// ── Mises à jour ────────────────────────────────────────────────────────

fn updates() -> ScrollArea {
    let (root, body, head) = kit::titled(&tr("Mises à jour"), "");
    let host = VBoxLayout::with_spacing(8);
    host.add_widget(&ui::loading(&tr("Chargement…")));
    body.add_widget(&host);
    let (h, hd) = (host.clone(), head.clone());
    app().set_actions("updates", vec![act(StandardIcon::Refresh, &tr("Vérifier maintenant"), move || {
        let (h, hd) = (h.clone(), hd.clone());
        call(|a| a.send::<Value, UpdatesState>("POST", "/updates/check", None), move |u| {
            versions(&h, &hd, &u);
            app().toast(&tr("Vérification faite"), Tone::Neutral);
        });
    })]);
    request(
        |a| a.get::<UpdatesState>("/updates", &[]),
        move |r| match r {
            Ok(u) => versions(&host, &head, &u),
            Err(e) => {
                host.clear();
                host.add_widget(&ui::message(&tr("Mises à jour indisponibles"), &e.message, Tone::Warning));
            }
        },
    );
    root
}

fn versions(host: &VBoxLayout, head: &kit::Headline, u: &UpdatesState) {
    host.clear();
    let mut about = vec![tr1("Installée : {0}", u.installed_version.clone().unwrap_or_else(|| "—".into()))];
    if let Some(d) = u.last_check.as_deref().and_then(format::parse_str) {
        about.push(tr1("vérifié {0}", format::ago(Some(d))));
    }
    head.set(&if u.update_available { tr("Mise à jour disponible") } else { tr("À jour") }, &about.join(", "));
    if let Some(e) = &u.error {
        host.add_widget(&ui::message(&tr("La dernière vérification a échoué"), e, Tone::Error));
    }
    if u.automatic_install == Some(false) {
        host.add_widget(&ui::message(&tr("Installation automatique impossible sur ce serveur"), u.install_mode.as_deref().unwrap_or(""), Tone::Warning));
    }
    if let Some(i) = &u.installation {
        host.add_widget(&installation(i));
    }
    for (title, list) in [(tr("Versions disponibles"), &u.available), (tr("Versions antérieures"), &u.older_versions)] {
        if list.is_empty() {
            continue;
        }
        host.add_widget(&kit::section(&title));
        for v in list {
            host.add_widget(&version(v, u.automatic_install != Some(false)));
        }
    }
    if let Some(n) = u.installed_notes.as_ref().filter(|n| !n.is_empty()) {
        host.add_widget(&kit::section(&tr("Notes de cette version")));
        let (c, v) = kit::block();
        let md = Markdown::new();
        md.set_markdown(n);
        v.add_widget(&md);
        host.add_widget(&c);
    }
}

fn installation(i: &Installation) -> VBoxLayout {
    let mut g = Group::new();
    let by = tr2("Par {0}, le {1}", &i.user, format::full(i.finished_at.as_deref().or(Some(i.started_at.as_str())).and_then(format::parse_str)));
    g.info(
        match i.state.as_str() {
            "SUCCEEDED" | "DONE" => StandardIcon::Success,
            "FAILED" => StandardIcon::Error,
            _ => StandardIcon::Sync,
        },
        &tr1("Installation de {0}", &i.target),
        &if i.message.is_empty() { by } else { format!("{by}. {}", i.message) },
    );
    for s in &i.steps {
        let icon = match s.state.as_str() {
            "DONE" => StandardIcon::Check,
            "FAILED" => StandardIcon::Error,
            "RUNNING" => StandardIcon::Sync,
            _ => StandardIcon::Clock,
        };
        g.info(icon, &s.title, &s.detail);
    }
    g.build()
}

fn version(ver: &AvailableVersion, automatic: bool) -> Card {
    let (c, v) = kit::block();
    v.add_widget(&Label::styled(&ver.version, TextStyle::Title));
    let mut tags = Vec::new();
    if ver.recommended {
        tags.push(tr("Recommandée"));
    }
    if ver.prerelease {
        tags.push(tr("Préversion"));
    }
    if ver.incompatible {
        tags.push(tr("Incompatible"));
    }
    if !ver.type_label.is_empty() {
        tags.push(ver.type_label.clone());
    }
    if let Some(d) = ver.published_at.as_deref().and_then(format::parse_str) {
        tags.push(tr1("publiée le {0}", format::long_date(d)));
    }
    v.add_widget(&ui::dim(&tags.join(", ")));
    if let Some(m) = &ver.migration {
        v.add_widget(&ui::message(&tr("Opérations à prévoir"), m, Tone::Warning));
    }
    if let Some(b) = &ver.blocked_by {
        v.add_widget(&ui::message("", b, Tone::Warning));
    }
    let line = HBoxLayout::with_spacing(8);
    line.set_homogeneous(true);
    let notes = PushButton::new(&tr("Notes"));
    notes.set_style(ButtonStyle::Tonal);
    notes.set_hexpand(true);
    notes.set_visible(!ver.notes.is_empty());
    let (title, text) = (ver.version.clone(), ver.notes.clone());
    notes.clicked().connect(move |_| {
        let d = Dialog::new(&app().win, &title);
        let md = Markdown::new();
        md.set_markdown(&text);
        d.set_content(&kit::scrolled(&md));
        d.add_button("ok", &tr("Fermer"), ButtonRole::Default);
        let dd = d.clone();
        d.response().connect(move |_| dd.close());
        let dd = d.clone();
        d.rejected().connect(move |_| dd.close());
        d.show();
    });
    line.add_widget(&notes);
    let install = PushButton::new(&tr("Installer"));
    install.set_style(if ver.older { ButtonStyle::Tonal } else { ButtonStyle::Accent });
    install.set_hexpand(true);
    install.set_enabled(ver.blocked_by.is_none() && automatic);
    let name = ver.version.clone();
    install.clicked().connect(move |_| prepare(name.clone()));
    line.add_widget(&install);
    v.add_widget(&line);
    c
}

fn escaped(v: &str) -> String {
    url::form_urlencoded::byte_serialize(v.as_bytes()).collect()
}

fn prepare(version: String) {
    let path = format!("/updates/{}", escaped(&version));
    call(
        move |a| a.get::<Preparation>(&path, &[]),
        move |p| {
            let v = VBoxLayout::with_spacing(12);
            v.add_widget(&Label::styled(&tr2("{0} → {1}", p.installed_version.clone().unwrap_or_default(), &p.version.version), TextStyle::Heading));
            let mut g = Group::new();
            for c in &p.checks {
                let icon = match c.level.as_str() {
                    "ERROR" | "BLOCKING" => StandardIcon::Error,
                    "WARNING" => StandardIcon::Warning,
                    _ => StandardIcon::Check,
                };
                g.info(icon, &c.title, &c.detail);
            }
            v.add_widget(&g.build());
            if !p.simple_rollback {
                v.add_widget(&ui::wrap(&tr("Une sauvegarde de la base est faite avant l'installation : elle seule permettrait de revenir en arrière.")));
            }
            let (backup, risks) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(false)));
            let mut g = Group::new();
            let x = backup.clone();
            g.check(&tr("Sauvegarder la base de données avant"), "", 0, true, move |on| x.set(on)).set_enabled(!p.backup_required);
            if p.confirmation_required {
                let x = risks.clone();
                g.check(&tr("J'ai lu les avertissements et j'accepte les risques"), "", 0, false, move |on| x.set(on));
            }
            v.add_widget(&g.build());
            let (installable, confirm, required) = (p.installable, p.confirmation_required, p.backup_required);
            let version = version.clone();
            let d = kit::dialog(&tr("Installer une version"), &v, &tr("Installer"), move || {
                if confirm && !risks.get() {
                    app().toast(&tr("Coche la case pour accepter les risques"), Tone::Warning);
                    return false;
                }
                let body = json!({ "backupDatabase": backup.get() || required, "acceptRisks": risks.get() });
                let path = format!("/updates/{}/install", escaped(&version));
                call(
                    move |a| a.post::<_, Installation>(&path, &body),
                    |_| app().toast(&tr("Installation lancée : le serveur redémarre sur la nouvelle version."), Tone::Accent),
                );
                true
            });
            d.set_button_enabled("ok", installable);
        },
    );
}

// ── Journal ─────────────────────────────────────────────────────────────

const LOG_PAGE: usize = 30;

struct Log {
    head: kit::Headline,
    list: VBoxLayout,
    more: PushButton,
    seen: Cell<usize>,
    turn: Cell<u32>,
    user: Cell<Option<i64>>,
    action: RefCell<String>,
    days: Cell<i64>,
    words: RefCell<String>,
}

impl Log {
    fn build() -> ScrollArea {
        let (root, body, head) = kit::titled(&tr("Journal"), &tr("Qui a changé quoi"));
        let me = Rc::new(Log {
            head,
            list: VBoxLayout::with_spacing(3),
            more: PushButton::new(&tr("Afficher la suite")),
            seen: Cell::new(0),
            turn: Cell::new(0),
            user: Cell::new(None),
            action: RefCell::default(),
            days: Cell::new(30),
            words: RefCell::default(),
        });
        let m = me.clone();
        body.add_widget(&kit::choice(&[(1, tr("24 h")), (7, tr("7 j")), (30, tr("30 j")), (0, tr("Tout"))], &30, move |d| {
            m.days.set(d);
            m.load(true);
        }));
        body.add_widget(&me.list);
        me.more.set_style(ButtonStyle::Tonal);
        kit::action(&me.more, true);
        let m = me.clone();
        me.more.clicked().connect(move |_| m.load(false));
        body.add_widget(&me.more);
        let m = me.clone();
        app().set_actions("log", vec![act(StandardIcon::Filter, &tr("Filtrer"), move || m.filter())]);
        me.load(true);
        root
    }

    fn filter(self: &Rc<Self>) {
        let me = self.clone();
        call(
            |a| a.get::<Vec<AuditUser>>("/audit/users", &[]),
            move |users| {
                let v = VBoxLayout::with_spacing(12);
                let words = LineEdit::search();
                words.set_placeholder_text(&tr("Une salle, un compte, une valeur…"));
                words.set_text(me.words.borrow().clone());
                v.add_widget(&words);
                let mut l = vec![(None, tr("Tous les utilisateurs"))];
                l.extend(users.into_iter().filter(|u| u.id.is_some()).map(|u| (u.id, u.username)));
                let user = Rc::new(Cell::new(me.user.get()));
                let x = user.clone();
                field(&v, &tr("Utilisateur"), &kit::combo(&l, &me.user.get(), move |u| x.set(u)));
                let kinds: Vec<(String, String)> = [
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
                ]
                .map(|(k, l)| (k.to_string(), l))
                .to_vec();
                let kind = Rc::new(RefCell::new(me.action.borrow().clone()));
                let (x, now) = (kind.clone(), kind.borrow().clone());
                field(&v, &tr("Modifications"), &kit::combo(&kinds, &now, move |k| *x.borrow_mut() = k));
                let me = me.clone();
                kit::dialog(&tr("Filtrer le journal"), &v, &tr("Appliquer"), move || {
                    *me.words.borrow_mut() = words.text().trim().to_string();
                    *me.action.borrow_mut() = kind.borrow().clone();
                    me.user.set(user.get());
                    me.load(true);
                    true
                });
            },
        );
    }

    fn load(self: &Rc<Self>, reset: bool) {
        if reset {
            self.seen.set(0);
        }
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let mut q: Vec<(&str, String)> = vec![("offset", self.seen.get().to_string()), ("limit", LOG_PAGE.to_string())];
        if let Some(u) = self.user.get() {
            q.push(("user", u.to_string()));
        }
        if !self.action.borrow().is_empty() {
            q.push(("action", self.action.borrow().clone()));
        }
        if !self.words.borrow().is_empty() {
            q.push(("q", self.words.borrow().clone()));
        }
        if self.days.get() > 0 {
            q.push(("from", format::instant(chrono::Local::now() - chrono::Duration::days(self.days.get()))));
        }
        let me = self.clone();
        request(
            move |a| a.get::<AuditPage>("/audit", &q),
            move |r| {
                if me.turn.get() != turn {
                    return;
                }
                if reset {
                    me.list.clear();
                }
                match r {
                    Ok(p) => {
                        me.head.set(&tr("Journal"), &match p.total {
                            0 => tr("Aucune modification"),
                            1 => tr("1 modification"),
                            n => tr1("{0} modification(s)", n),
                        });
                        me.seen.set(me.seen.get() + p.entries.len());
                        me.more.set_visible((me.seen.get() as i64) < p.total);
                        me.list.add_widget(&entries(&p));
                    }
                    Err(e) => {
                        me.more.set_visible(false);
                        me.list.add_widget(&ui::message("", &if e.missing() { tr("Ce serveur ne tient pas encore de journal des modifications (ThermoBox 26.12 ou plus récent).") } else { e.message }, Tone::Warning));
                    }
                }
            },
        );
    }
}

// ── Réglages ────────────────────────────────────────────────────────────

fn settings() -> ScrollArea {
    let a = app();
    let base = a.session().map(|s| s.api.base).unwrap_or_default();
    let (root, body) = page(&tr("Réglages du serveur"), &tr("Pour tout le monde, sur tous les appareils"));

    let mut g = Group::new();
    g.switch(None, &tr("Mode Pro"), &tr("Cartes colorées par l'écart à la consigne, titres neutres. Sinon : le mode Maison."), *a.style.borrow() == "panel", |on| {
        call(
            move |a| a.put::<_, Settings>("/settings", &json!({ "style": if on { "panel" } else { "glass" } })),
            |s| {
                *app().style.borrow_mut() = s.style;
                app().prefs_changed.emit(&());
            },
        );
    });
    body.add_widget(&g.build());

    body.add_widget(&kit::section(&tr("Nom et logo")));
    let name = LineEdit::new();
    name.set_text(a.server_name(&base).unwrap_or_default());
    name.set_placeholder_text(&tr("Ex. : Siège social, Maison…"));
    field(&body, &tr("Nom du serveur"), &name);
    let save = PushButton::new(&tr("Enregistrer le nom"));
    save.set_style(ButtonStyle::Tonal);
    save.clicked().connect(move |_| {
        let n = name.text().trim().to_string();
        call(move |a| a.put::<_, ServerInfo>("/server/name", &json!({ "name": (!n.is_empty()).then_some(n) })), |i| remember(i, &tr("Nom enregistré")));
    });
    body.add_widget(&save);
    let logo = ImageView::new();
    logo.set_minimum_size(40, 40);
    let l = logo.clone();
    ui::server_logo(&base, 40, move |img| l.set_rgba(img.0, img.1, img.2.clone()));
    let mut g = Group::new();
    g.with(Some(StandardIcon::Photo), &tr("Logo"), &tr("Touche pour en choisir un autre"), &logo).on_click(change_logo);
    g.go(StandardIcon::Refresh, &tr("Logo automatique"), &tr("Celui du site du serveur, ou de ThermoBox"), || {
        call(|a| a.delete::<ServerInfo>("/server/logo"), |i| remember(i, &tr("Logo enregistré")));
    });
    body.add_widget(&g.build());

    if crate::https::available() {
        body.add_widget(&kit::section("HTTPS"));
        let (card, v) = kit::block();
        let host = VBoxLayout::with_spacing(8);
        v.add_widget(&host);
        crate::https::render(&host);
        body.add_widget(&card);
    }

    body.add_widget(&kit::section(&tr("Températures acceptées")));
    body.add_widget(&ui::dim(&tr("Une mesure hors de ces bornes est ignorée ; une consigne hors de ces bornes est refusée.")));
    let limits = (*a.limits.borrow()).unwrap_or(TemperatureLimits { measurement: TemperatureRange { min: -40.0, max: 85.0 }, setpoint: TemperatureRange { min: 5.0, max: 30.0 } });
    let number = |title: String, celsius: f64| {
        let n = NumberField::new(-150.0, 250.0, 0.5);
        n.set_digits(1);
        n.set_value(format::for_input(celsius));
        field(&body, &format!("{title} ({})", format::symbol()), &n);
        n
    };
    let fields = [
        number(tr("Consigne la plus basse"), limits.setpoint.min),
        number(tr("Consigne la plus haute"), limits.setpoint.max),
        number(tr("Mesure la plus basse"), limits.measurement.min),
        number(tr("Mesure la plus haute"), limits.measurement.max),
    ];
    let line = HBoxLayout::with_spacing(8);
    let save = PushButton::new(&tr("Enregistrer"));
    save.set_style(ButtonStyle::Tonal);
    let reset = PushButton::new(&tr("Valeurs par défaut"));
    reset.set_style(ButtonStyle::Flat);
    line.add_widget(&save);
    line.add_widget(&reset);
    body.add_widget(&line);
    let f = fields.clone();
    save.clicked().connect(move |_| {
        let v = [0, 1, 2, 3].map(|i| (format::input_to_celsius(f[i].value()) * 10.0).round() / 10.0);
        if v[0] >= v[1] || v[2] >= v[3] {
            return app().toast(&tr("Le minimum doit être plus bas que le maximum"), Tone::Warning);
        }
        let body = TemperatureLimits { setpoint: TemperatureRange { min: v[0], max: v[1] }, measurement: TemperatureRange { min: v[2], max: v[3] } };
        call(move |a| a.put::<_, TemperatureLimits>("/server/limits", &body), |l| {
            *app().limits.borrow_mut() = Some(l);
            app().toast(&tr("Températures acceptées enregistrées"), Tone::Success);
        });
    });
    reset.clicked().connect(move |_| {
        let f = fields.clone();
        call(|a| a.delete::<TemperatureLimits>("/server/limits"), move |l| {
            for (n, v) in f.iter().zip([l.setpoint.min, l.setpoint.max, l.measurement.min, l.measurement.max]) {
                n.set_value(format::for_input(v));
            }
            *app().limits.borrow_mut() = Some(l);
            app().toast(&tr("Valeurs par défaut rétablies"), Tone::Neutral);
        });
    });

    body.add_widget(&kit::section(&tr("Journal")));
    let host = VBoxLayout::new();
    body.add_widget(&host);
    request(
        |a| a.get::<Value>("/audit/settings", &[]),
        move |r| {
            let Ok(s) = r else { return };
            let keep = [(Some(30), tr("30 jours")), (Some(90), tr("90 jours")), (Some(180), tr("6 mois")), (Some(365), tr("1 an")), (Some(730), tr("2 ans")), (Some(1825), tr("5 ans")), (None, tr("Pour toujours"))];
            let now = s.get("retentionDays").and_then(|x| x.as_i64());
            field(&host, &tr("Conserver"), &kit::combo(&keep, &now, |days: Option<i64>| {
                call(move |a| a.put::<_, Value>("/audit/settings", &json!({ "retentionDays": days })), move |_| {
                    app().toast(&days.map(|d| tr1("Le journal est gardé {0} jours", d)).unwrap_or_else(|| tr("Le journal est gardé pour toujours")), Tone::Success);
                });
            }));
        },
    );

    if a.server_features(&base).iter().any(|f| f == "source-code") {
        source(&body);
    }
    root
}

/// Code source du serveur (AGPL-3.0) : à changer quand il fait tourner un fork.
fn source(body: &VBoxLayout) {
    body.add_widget(&kit::section(&tr("Code source")));
    body.add_widget(&ui::dim(&tr("Chaque utilisateur peut obtenir les sources du serveur qu'il utilise (AGPL 3.0). S'il fait tourner un fork, donne son adresse et ce qu'il change.")));
    let (url, note) = (LineEdit::new(), LineEdit::new());
    field(body, &tr("Adresse du fork (vide : le dépôt officiel)"), &url);
    field(body, &tr("Ce qu'il change"), &note);
    let save = PushButton::new(&tr("Enregistrer"));
    save.set_style(ButtonStyle::Tonal);
    body.add_widget(&save);
    let (u, n) = (url.clone(), note.clone());
    request(
        |a| a.get::<Value>("/server/source", &[]),
        move |r| {
            let Ok(s) = r else { return };
            let get = |k: &str| s.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            if get("origin") == "admin" {
                u.set_text(get("url"));
                n.set_text(get("note"));
            }
        },
    );
    save.clicked().connect(move |_| {
        let opt = |l: &LineEdit| Some(l.text().trim().to_string()).filter(|t| !t.is_empty());
        let body = json!({ "url": opt(&url), "note": opt(&note) });
        call(move |a| a.put::<_, Value>("/server/source", &body), |_| app().toast(&tr("Enregistré"), Tone::Success));
    });
}

fn remember(info: ServerInfo, text: &str) {
    let a = app();
    if let Some(s) = a.session() {
        ui::forget_images(&format!("logo:{}", s.api.base));
        a.remember_server(&s.api.base, info);
    }
    a.toast(text, Tone::Success);
}

fn change_logo() {
    let a = app();
    a.app
        .pick_file(&a.win, &tr("Logo du serveur"), &[FileFilter::new(&tr("Images"), &["png", "jpg", "jpeg", "gif", "svg"])], |p| {
            let Some(bytes) = p.and_then(|p| std::fs::read(p).ok()) else { return };
            let kind = match &bytes[..bytes.len().min(4)] {
                [0x89, b'P', ..] => "image/png",
                [b'G', b'I', ..] => "image/gif",
                [b'<', ..] => "image/svg+xml",
                _ => "image/jpeg",
            };
            call(move |a| a.send_bytes::<ServerInfo>("PUT", "/server/logo", &[], &bytes, kind), |i| remember(i, &tr("Logo enregistré")));
        })
        .or_toast();
}
