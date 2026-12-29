//! Serveur › Plugins (administrateurs) : PluginEngine, le paquet qui fait
//! tourner les plugins du serveur — à installer si on en veut, à retirer
//! sinon —, puis les plugins eux-mêmes : archive envoyée, approuvée avec ce
//! qu'elle demande, activée, supprimée. Leurs réglages et leur journal sont
//! dans le client Angular.

use nativeui::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::models::ServerInfo;
use crate::app::{app, call, request, OrToast};
use crate::i18n::{tr, tr1};
use crate::ui;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Engine {
    allowed: bool,
    version: Option<String>,
    running: bool,
    installing: bool,
    downloaded: u64,
    total: u64,
    error: Option<String>,
    size: Option<u64>,
    installed_by: Option<String>,
    file_ready: bool,
    folder: String,
    server_version: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Perm {
    key: String,
    new: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Pending {
    version: String,
    sha256: String,
    permissions: Vec<Perm>,
    network: Vec<Perm>,
    warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Plugin {
    id: String,
    name: String,
    version: Option<String>,
    description: Option<String>,
    author: Option<String>,
    installed: bool,
    enabled: bool,
    running: bool,
    error: Option<String>,
    permissions: Vec<Perm>,
    network: Vec<String>,
    pending: Option<Pending>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Plugins {
    plugins: Vec<Plugin>,
}

fn has(feature: &str) -> bool {
    let a = app();
    a.session().map(|s| a.server_features(&s.api.base).iter().any(|f| f == feature)).unwrap_or(false)
}

/// Le serveur connaît les plugins : l'onglet existe.
pub fn available() -> bool {
    has("plugin-engine") || has("server-plugins")
}

fn permission(key: &str) -> String {
    match key {
        "rooms.read" => tr("Lire les bâtiments, étages et salles"),
        "climate.read" => tr("Lire les températures et les consignes"),
        "storage" => tr("Garder des données dans ses propres tables"),
        "network" => tr("Aller sur Internet (les sites listés uniquement)"),
        "tasks" => tr("Lancer des tâches à intervalle régulier"),
        "routes" => tr("Répondre aux clients (ses propres adresses de l'API)"),
        "client" => tr("Envoyer une partie aux clients qui acceptent les plugins du serveur"),
        k => k.to_string(),
    }
}

fn mb(bytes: u64) -> String {
    tr1("{0} Mo", (bytes as f64 / 1_048_576.0).round().max(1.0) as u64)
}

pub fn render(body: &VBoxLayout) {
    if !available() {
        body.add_widget(&ui::empty_state(
            StandardIcon::Extensions,
            &tr("Pas de plugins sur ce serveur"),
            &tr("Il faut ThermoBox 27.1 ou plus récent."),
        ));
        return;
    }
    let engine = VBoxLayout::with_spacing(16);
    let list = VBoxLayout::with_spacing(16);
    body.add_widget(&engine);
    body.add_widget(&list);
    if has("plugin-engine") {
        load_engine(engine, list.clone());
    }
    if has("server-plugins") {
        load_plugins(list);
    }
}

// ── PluginEngine ────────────────────────────────────────────────────────

fn load_engine(host: VBoxLayout, list: VBoxLayout) {
    request(
        |a| a.get::<Engine>("/plugin-engine", &[]),
        move |r| match r {
            Ok(e) => show_engine(&host, &list, e),
            Err(e) => {
                host.clear();
                host.add_widget(&ui::message("PluginEngine", &e.message, Tone::Warning));
            }
        },
    );
}

/// Installé ou retiré : le serveur n'annonce plus les mêmes fonctions.
fn refresh(list: VBoxLayout) {
    request(
        |a| a.get::<ServerInfo>("/server", &[]),
        move |r| {
            let (Ok(info), Some(s)) = (r, app().session()) else { return };
            app().remember_server(&s.api.base, info);
            crate::plugins::start_all();
            app().update_navigation();
            list.clear();
            if has("server-plugins") {
                load_plugins(list);
            }
        },
    );
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct EngineVersion {
    version: String,
    prerelease: bool,
    published_at: Option<String>,
    size: u64,
    installed: bool,
    server: bool,
    /// Inconnu avant le téléchargement : None.
    compatible: Option<bool>,
    reason: Option<String>,
    blockers: Vec<Blocker>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Blocker {
    name: String,
    version: String,
}

/// Les versions publiées de PluginEngine : celle à installer, au choix.
fn show_versions(into: &VBoxLayout, host: &VBoxLayout, list: &VBoxLayout) {
    into.clear();
    into.add_widget(&ui::dim(&tr("Recherche des versions…")));
    let (into, host, list) = (into.clone(), host.clone(), list.clone());
    request(
        |a| a.get::<Vec<EngineVersion>>("/plugin-engine/versions", &[]),
        move |r| {
            into.clear();
            let versions = match r {
                Ok(v) => v,
                Err(e) => {
                    into.add_widget(&ui::message("", &e.message, Tone::Warning));
                    return;
                }
            };
            if versions.is_empty() {
                into.add_widget(&ui::dim(&tr("Aucune version publiée pour l'instant.")));
            }
            for x in versions {
                into.add_widget(&version_row(x, &host, &list));
            }
        },
    );
}

fn version_row(x: EngineVersion, host: &VBoxLayout, list: &VBoxLayout) -> HBoxLayout {
    let row = HBoxLayout::with_spacing(10);
    let t = VBoxLayout::with_spacing(2);
    t.set_hexpand(true);
    t.add_widget(&Label::styled(&x.version, TextStyle::Strong));
    let mut about = Vec::new();
    if x.server {
        about.push(tr("celle du serveur"));
    }
    if x.prerelease {
        about.push(tr("préversion"));
    }
    if let Some(d) = x.published_at.as_deref().and_then(crate::format::parse_str) {
        about.push(crate::format::long_date(d));
    }
    about.push(mb(x.size));
    t.add_widget(&ui::dim(&about.join(", ")));
    let names = x.blockers.iter().map(|b| format!("{} {}", b.name, b.version)).collect::<Vec<_>>().join(", ");
    let why = if !names.is_empty() {
        Some(tr1("Incompatible avec {0} : mets ce plugin à jour ou désactive-le d'abord.", names))
    } else if x.reason.is_some() {
        Some(tr("Demande un serveur ThermoBox plus récent."))
    } else {
        None
    };
    if let Some(w) = &why {
        let l = ui::wrap(w);
        l.set_tone(Tone::Warning);
        t.add_widget(&l);
    }
    row.add_widget(&t);
    if x.installed {
        let b = Badge::new(&tr("Installée"), Tone::Success);
        b.set_valign(Align::Center);
        row.add_widget(&b);
        return row;
    }
    let add = PushButton::new(&tr("Installer"));
    add.set_style(ButtonStyle::Tonal);
    add.set_valign(Align::Center);
    add.set_enabled(why.is_none());
    let (h, l, version) = (host.clone(), list.clone(), x.version);
    add.clicked().connect(move |_| {
        let (h, l, version) = (h.clone(), l.clone(), version.clone());
        ui::confirm(
            &tr1("Installer PluginEngine {0} ?", &version),
            &tr("Les plugins redémarrent. Si l'un d'eux ne repart pas, la version actuelle est remise."),
            &tr("Installer"),
            false,
            move || {
                let (h, l, v) = (h.clone(), l.clone(), version.clone());
                call(
                    move |a| a.send_q::<Value, Engine>("POST", "/plugin-engine/install", &[("version", v)], None),
                    move |e| show_engine(&h, &l, e),
                );
            },
        );
    });
    row.add_widget(&add);
    row
}

fn show_engine(host: &VBoxLayout, list: &VBoxLayout, e: Engine) {
    host.clear();
    let (card, v) = ui::panel("PluginEngine");
    v.add_widget(&ui::dim(&tr("Le support des plugins du serveur : un paquet à part, installé seulement si vous en voulez. Sans lui, le serveur reste plus léger et aucun plugin ne peut y tourner.")));
    if e.installing {
        let bar = ProgressBar::new();
        if e.total > 0 {
            bar.set_value((e.downloaded * 100 / e.total) as f64);
        }
        v.add_widget(&bar);
        let done = if e.total > 0 { format!("{} / {}", mb(e.downloaded), mb(e.total)) } else { tr("Installation…") };
        v.add_widget(&ui::dim(&done));
        let (h, l) = (host.clone(), list.clone());
        Timer::single_shot(700, move || {
            request(
                |a| a.get::<Engine>("/plugin-engine", &[]),
                move |r| {
                    let Ok(e) = r else { return };
                    if !e.installing {
                        match &e.error {
                            Some(m) => app().toast(m, Tone::Error),
                            None => app().toast(&tr("PluginEngine installé"), Tone::Success),
                        }
                        refresh(l.clone());
                    }
                    show_engine(&h, &l, e);
                },
            );
        });
    } else {
        let row = HBoxLayout::with_spacing(10);
        if e.running {
            let b = Badge::new(&tr("En marche"), Tone::Success);
            b.set_valign(Align::Center);
            row.add_widget(&b);
            let mut t = e.version.clone().unwrap_or_default();
            if let Some(s) = e.size {
                t += &format!(" · {}", mb(s));
            }
            if let Some(by) = &e.installed_by {
                t += &format!(" · {}", tr1("installé par {0}", by));
            }
            let l = ui::dim(&t);
            l.set_hexpand(true);
            row.add_widget(&l);
            let rm = ui::button(StandardIcon::Delete, &tr("Retirer"), ButtonStyle::Flat);
            let (h, l) = (host.clone(), list.clone());
            rm.clicked().connect(move |_| {
                let (h, l) = (h.clone(), l.clone());
                ui::confirm(
                    &tr("Retirer PluginEngine ?"),
                    &tr("Les plugins du serveur s'arrêtent et le moteur est supprimé. Les plugins, leurs réglages et leurs données sont gardés : ils repartent si vous le réinstallez."),
                    &tr("Retirer"),
                    true,
                    move || {
                        let (h, l) = (h.clone(), l.clone());
                        call(|a| a.delete::<Engine>("/plugin-engine"), move |e| {
                            refresh(l.clone());
                            show_engine(&h, &l, e);
                        });
                    },
                );
            });
            row.add_widget(&rm);
        } else {
            let text = if !e.allowed {
                tr("Les plugins sont coupés sur ce serveur (THERMOBOX_PLUGINS=false) : PluginEngine ne peut pas être installé d'ici.")
            } else if e.file_ready {
                tr("Le fichier PluginEngine.jar déposé sur le serveur sera utilisé.")
            } else {
                crate::i18n::tr2(
                    "Téléchargé par le serveur depuis la release ThermoBox {0} (environ 40 Mo), vérifié puis essayé. Sans Internet : déposez PluginEngine.jar dans {1} sur le serveur.",
                    &e.server_version,
                    &e.folder,
                )
            };
            let l = ui::dim(&text);
            l.set_hexpand(true);
            row.add_widget(&l);
            if e.allowed {
                let add = ui::button(StandardIcon::CloudDownload, &tr("Installer PluginEngine"), ButtonStyle::Accent);
                add.set_valign(Align::Center);
                let (h, l) = (host.clone(), list.clone());
                add.clicked().connect(move |_| {
                    let (h, l) = (h.clone(), l.clone());
                    call(|a| a.post::<_, Engine>("/plugin-engine/install", &json!({})), move |e| show_engine(&h, &l, e));
                });
                row.add_widget(&add);
            }
        }
        v.add_widget(&row);
        if let Some(m) = &e.error {
            v.add_widget(&ui::message("", m, Tone::Error));
        }
        if e.allowed && has("plugin-engine-versions") {
            let versions = VBoxLayout::with_spacing(10);
            let choose = PushButton::new(&tr("Choisir une version"));
            choose.set_style(ButtonStyle::Flat);
            choose.set_halign(Align::Start);
            v.add_widget(&choose);
            v.add_widget(&versions);
            let (h, l) = (host.clone(), list.clone());
            let b = choose.clone();
            choose.clicked().connect(move |_| {
                b.set_visible(false);
                show_versions(&versions, &h, &l);
            });
        }
    }
    host.add_widget(&card);
}

// ── Les plugins du serveur ──────────────────────────────────────────────

fn load_plugins(host: VBoxLayout) {
    request(
        |a| a.get::<Plugins>("/server-plugins", &[]),
        move |r| {
            host.clear();
            match r {
                Ok(p) => show_plugins(&host, p.plugins),
                Err(e) => host.add_widget(&ui::message(&tr("Plugins serveur"), &e.message, Tone::Warning)),
            };
        },
    );
}

fn show_plugins(host: &VBoxLayout, plugins: Vec<Plugin>) {
    let (card, v) = ui::panel(&tr("Plugins serveur"));
    let row = HBoxLayout::with_spacing(10);
    let l = ui::dim(&tr("Chaque plugin tourne isolé, ne peut ni modifier ni supprimer les données de ThermoBox, et n'a que les permissions que vous approuvez."));
    l.set_hexpand(true);
    row.add_widget(&l);
    let send = ui::button(StandardIcon::Add, &tr("Envoyer une archive…"), ButtonStyle::Tonal);
    send.set_valign(Align::Center);
    let h = host.clone();
    send.clicked().connect(move |_| upload(h.clone()));
    row.add_widget(&send);
    v.add_widget(&row);
    host.add_widget(&card);
    if plugins.is_empty() {
        host.add_widget(&ui::empty_state(
            StandardIcon::Extensions,
            &tr("Aucun plugin sur ce serveur"),
            &tr("Envoyez une archive .tbsplugin : rien ne tourne avant que vous ayez approuvé ce qu'elle demande."),
        ));
    }
    let new = ui::arrivals("server-plugins", plugins.iter().map(|p| p.id.clone()));
    for p in plugins {
        let fresh = new.contains(&p.id);
        let card = card_of(host, p);
        host.add_widget(&card);
        if fresh {
            ui::enter(&card);
        }
    }
}

fn upload(host: VBoxLayout) {
    let a = app();
    a.app
        .pick_file(&a.win, &tr("Envoyer un plugin serveur"), &[FileFilter::new(&tr("Plugins ThermoBox"), &["tbsplugin", "zip"])], move |path| {
            let Some(path) = path else { return };
            let host = host.clone();
            match std::fs::read(&path) {
                Ok(b) => call(
                    move |a| a.send_bytes::<Value>("POST", "/server-plugins", &[], &b, "application/octet-stream"),
                    move |_| load_plugins(host.clone()),
                ),
                Err(e) => app().toast(&e.to_string(), Tone::Error),
            }
        })
        .or_toast();
}

fn card_of(host: &VBoxLayout, p: Plugin) -> Card {
    let card = Card::new();
    let me = ui::any(&card);
    card.set_class("panel", true);
    let v = VBoxLayout::with_spacing(10);
    let head = HBoxLayout::with_spacing(10);
    head.add_widget(&Icon::new(StandardIcon::Extensions));
    let t = VBoxLayout::new();
    t.set_hexpand(true);
    let name = Label::new(&format!("{} {}", p.name, p.version.as_deref().unwrap_or("")));
    name.set_class("row-title", true);
    t.add_widget(&name);
    t.add_widget(&ui::dim(&match &p.author {
        Some(a) => format!("{} · {a}", p.id),
        None => p.id.clone(),
    }));
    head.add_widget(&t);
    let (state, tone) = if !p.installed {
        (tr("En attente d'approbation"), Tone::Warning)
    } else if p.running {
        (tr("En marche"), Tone::Success)
    } else if p.enabled {
        (tr("Arrêté"), Tone::Warning)
    } else {
        (tr("Désactivé"), Tone::Neutral)
    };
    let b = Badge::new(&state, tone);
    b.set_valign(Align::Center);
    head.add_widget(&b);
    if p.installed {
        let sw = Switch::new(p.enabled);
        sw.set_valign(Align::Center);
        let (h, id) = (host.clone(), p.id.clone());
        sw.toggled().connect(move |on| {
            let (h, id, on) = (h.clone(), id.clone(), *on);
            call(
                move |a| a.put::<_, Value>(&format!("/server-plugins/{id}/enabled"), &json!({ "enabled": on })),
                move |_| load_plugins(h.clone()),
            );
        });
        head.add_widget(&sw);
    }
    v.add_widget(&head);
    if let Some(d) = &p.description {
        v.add_widget(&ui::wrap(d));
    }
    if let Some(e) = &p.error {
        v.add_widget(&ui::message("", e, Tone::Error));
    }
    if let Some(w) = &p.pending {
        let title = if p.installed { tr1("Nouvelle version {0} : elle demande", &w.version) } else { tr("Ce plugin demande") };
        v.add_widget(&Label::styled(&title, TextStyle::Strong));
        let mark = |x: &Perm| if x.new && p.installed { format!(" ({})", tr("nouveau")) } else { String::new() };
        for x in &w.permissions {
            v.add_widget(&ui::wrap(&format!("• {}{}", permission(&x.key), mark(x))));
        }
        if w.permissions.is_empty() {
            v.add_widget(&ui::wrap(&format!("• {}", tr("Aucune permission : il ne fait que s'exécuter, isolé"))));
        }
        for x in &w.network {
            v.add_widget(&ui::wrap(&format!("• {}{}", x.key, mark(x))));
        }
        for x in &w.warnings {
            v.add_widget(&ui::message("", x, Tone::Warning));
        }
        let row = HBoxLayout::with_spacing(8);
        row.add_stretch();
        let no = ui::button(StandardIcon::Close, &tr("Refuser"), ButtonStyle::Flat);
        let (h, id) = (host.clone(), p.id.clone());
        no.clicked().connect(move |_| {
            let (h, id) = (h.clone(), id.clone());
            call(move |a| a.delete::<Value>(&format!("/server-plugins/{id}/pending")), move |_| load_plugins(h.clone()));
        });
        row.add_widget(&no);
        let yes = ui::button(StandardIcon::Check, &if p.installed { tr("Approuver la mise à jour") } else { tr("Approuver et démarrer") }, ButtonStyle::Accent);
        let (h, id, sha, on) = (host.clone(), p.id.clone(), w.sha256.clone(), !p.installed || p.enabled);
        yes.clicked().connect(move |_| {
            let (h, id, sha) = (h.clone(), id.clone(), sha.clone());
            call(
                move |a| a.post::<_, Value>(&format!("/server-plugins/{id}/approve"), &json!({ "sha256": sha, "enable": on })),
                move |_| load_plugins(h.clone()),
            );
        });
        row.add_widget(&yes);
        v.add_widget(&row);
    }
    if p.installed {
        let perms = FlowLayout::new();
        perms.set_spacing(6);
        for x in &p.permissions {
            let b = Badge::new(&x.key, if x.key == "network" { Tone::Warning } else { Tone::Neutral });
            b.set_tool_tip(&permission(&x.key));
            perms.add_widget(&b);
        }
        for n in &p.network {
            perms.add_widget(&Badge::new(n, Tone::Neutral));
        }
        v.add_widget(&perms);
        let row = HBoxLayout::new();
        let rm = ui::button(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Flat);
        let (h, id, name) = (host.clone(), p.id.clone(), p.name.clone());
        rm.clicked().connect(move |_| {
            let (h, id) = (h.clone(), id.clone());
            ui::confirm(
                &tr("Supprimer ce plugin du serveur ?"),
                &tr1("{0} sera arrêté et supprimé. Ses données restent dans la base : il les retrouve s'il est réinstallé.", &name),
                &tr("Supprimer"),
                true,
                move || {
                    let (h, id) = (h.clone(), id.clone());
                    call(move |a| a.delete::<Value>(&format!("/server-plugins/{id}")), move |_| ui::leave(me, move || load_plugins(h)));
                },
            );
        });
        row.add_widget(&rm);
        v.add_widget(&row);
    }
    card.set_layout(&v);
    card
}
