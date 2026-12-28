//! Lignes « Mise à jour du client », partagées par À propos et les
//! Préférences (l'état est dans `crate::update`).

use nativeui::prelude::*;

use crate::app::app;
use crate::i18n::{tr, tr1};
use crate::ui;
use crate::update::{self, Kind, Phase};

pub fn channel_name(k: Kind) -> String {
    match k {
        Kind::Stable => tr("Stable"),
        Kind::Rc | Kind::Beta => tr("Bêta"),
        Kind::Alpha => tr("Alpha"),
        Kind::Nightly => tr("Nightly"),
    }
}

/// Remplit `v` avec l'état des mises à jour : version trouvée, bouton
/// « Installer et redémarrer », progression, erreur, « à jour ».
pub fn fill(v: &VBoxLayout) {
    v.clear();
    let installed = update::installed();
    let phase = update::phase();
    let found = update::found();
    let support = update::support();

    let line = HBoxLayout::with_spacing(12);
    let icon = Icon::sized(
        match (&phase, &found) {
            (Phase::Checking, _) => StandardIcon::Refresh,
            (_, Some(_)) => StandardIcon::CloudDownload,
            _ if update::error().is_some() => StandardIcon::Warning,
            _ if update::checked() => StandardIcon::Check,
            _ => StandardIcon::Info,
        },
        18,
    );
    icon.set_tone(if found.is_some() { Tone::Accent } else { Tone::Dim });
    icon.set_valign(Align::Start);
    line.add_widget(&icon);
    let text = VBoxLayout::with_spacing(3);
    text.set_hexpand(true);
    let (title, detail) = match (&phase, &found) {
        (Phase::Checking, _) => (tr("Recherche d'une nouvelle version…"), String::new()),
        (_, Some(f)) => (tr1("ThermoBox {0} est disponible", &f.version.tag), if f.title != f.version.tag { f.title.clone() } else { String::new() }),
        _ if update::checked() => (tr("Le client est à jour"), tr1("Version {0}", installed)),
        _ => (tr1("Version {0}", installed), tr("Pas encore vérifié")),
    };
    let tl = Label::styled(&title, TextStyle::Strong);
    tl.set_word_wrap(true);
    text.add_widget(&tl);
    if !detail.is_empty() {
        text.add_widget(&ui::dim(&detail));
    }
    let mut meta = tr1("Canal {0}", channel_name(update::channel()));
    if let Some(at) = update::checked_at().and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
        meta += " · ";
        meta += &tr1("vérifié à {0}", at.with_timezone(&chrono::Local).format("%H:%M").to_string());
    }
    text.add_widget(&ui::dim(&meta));
    line.add_widget(&text);

    // Action à droite.
    match (&phase, &found) {
        (Phase::Idle, Some(f)) if f.asset.is_some() && support.is_some() => {
            let b = PushButton::new(&tr("Installer et redémarrer"));
            b.set_style(ButtonStyle::Accent);
            b.set_valign(Align::Center);
            b.clicked().connect(|_| update::install());
            line.add_widget(&b);
        }
        (Phase::Idle, Some(f)) => {
            let b = PushButton::new(&tr("Voir la version"));
            b.set_valign(Align::Center);
            let page = f.page.clone();
            b.clicked().connect(move |_| {
                if let Err(e) = app().app.open_url(&page) {
                    app().toast(&e.to_string(), Tone::Error);
                }
            });
            line.add_widget(&b);
        }
        (Phase::Idle, None) => {
            let b = PushButton::new(&tr("Rechercher"));
            b.set_valign(Align::Center);
            b.clicked().connect(|_| update::check(true));
            line.add_widget(&b);
        }
        _ => {}
    }
    v.add_widget(&line);

    match &phase {
        Phase::Downloading(p) => {
            let bar = ProgressBar::new();
            bar.set_range(0.0, 1.0);
            bar.set_value(p.unwrap_or(0.0) as f64);
            v.add_widget(&bar);
            v.add_widget(&ui::dim(&match p {
                Some(p) => tr1("Téléchargement… {0} %", (p * 100.0).round() as i32),
                None => tr("Téléchargement…"),
            }));
        }
        Phase::Installing => v.add_widget(&ui::dim(&tr("Installation : ThermoBox va redémarrer."))),
        _ => {}
    }
    if let Some(f) = &found {
        if matches!(phase, Phase::Idle) {
            if support.is_none() {
                v.add_widget(&ui::dim(&tr(
                    "Cette copie ne peut pas se mettre à jour elle-même (compilée à la main ou dossier protégé) : télécharge la version depuis sa page.",
                )));
            } else if f.asset.is_none() {
                v.add_widget(&ui::dim(&tr("Le fichier de ce système est encore en préparation : réessaie dans quelques minutes.")));
            }
        }
    }
    if let Some(e) = update::error() {
        let l = Label::new(&e);
        l.set_word_wrap(true);
        l.set_tone(Tone::Error);
        v.add_widget(&l);
    }
}
