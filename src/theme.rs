//! Thème, accent et saisons — `core/accent.ts`, `core/season(s).ts`,
//! `core/background.ts`.
//!
//! L'accent choisi (palette, couleur du système ou celle de la saison) est
//! passé à l'OS (`Application::set_accent_color`) : boutons principaux,
//! sélection, commutateurs suivent. La teinte de fenêtre colore légèrement
//! le fond (Mica teinté sous Windows, dégradé sous GNOME).

use chrono::{Datelike, Local, NaiveDate};
use nativeui::prelude::*;

use crate::app::app;
use crate::colors::{palette_color, to_oklch, DEFAULT_ACCENT, PALETTES};
use crate::i18n::tr;

pub struct Season {
    pub id: &'static str,
    pub label: &'static str,
    pub greeting: &'static str,
    pub h: f64,
    pub c: f64,
    /// Couleurs des confettis de l'accueil.
    pub colors: &'static [&'static str],
    /// 0 : tombent, 1 : montent, 2 : dérivent.
    pub motion: u8,
}

pub const SEASONS: &[Season] = &[
    Season { id: "new-year", label: "Nouvel An", greeting: "Bonne année !", h: 85.0, c: 0.1, colors: &["#e7b93a", "#f3d77c", "#c9a227", "#ffffff"], motion: 0 },
    Season { id: "valentine", label: "Saint-Valentin", greeting: "Bonne Saint-Valentin", h: 5.0, c: 0.12, colors: &["#e5567a", "#f28aa5", "#c23b5d"], motion: 1 },
    Season { id: "easter", label: "Pâques", greeting: "Joyeuses Pâques", h: 145.0, c: 0.08, colors: &["#f6c6d8", "#bfe3c5", "#f9e3a1", "#c9d7f5", "#e3cdf3"], motion: 0 },
    Season { id: "bastille-day", label: "Fête nationale", greeting: "Bonne fête nationale", h: 260.0, c: 0.11, colors: &["#1f4fbf", "#ffffff", "#d8343f"], motion: 1 },
    Season { id: "halloween", label: "Halloween", greeting: "Joyeux Halloween", h: 55.0, c: 0.14, colors: &["#f08c2b", "#4b3a64", "#2b2b2b"], motion: 2 },
    Season { id: "christmas", label: "Noël", greeting: "Joyeux Noël", h: 25.0, c: 0.12, colors: &["#ffffff", "#e8f1ff", "#cfe0f5"], motion: 0 },
];

fn easter(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let date = ((h + l - 7 * m + 114) % 31) + 1;
    NaiveDate::from_ymd_opt(year, month as u32, date as u32).unwrap()
}

fn range(s: &Season, y: i32) -> (NaiveDate, NaiveDate) {
    let d = |m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
    match s.id {
        "new-year" => (d(12, 31), NaiveDate::from_ymd_opt(y + 1, 1, 3).unwrap()),
        "valentine" => (d(2, 13), d(2, 15)),
        "easter" => {
            let e = easter(y);
            (e - chrono::Days::new(2), e + chrono::Days::new(2))
        }
        "bastille-day" => (d(7, 13), d(7, 15)),
        "halloween" => (d(10, 25), d(11, 2)),
        _ => (d(12, 1), d(12, 27)),
    }
}

/// La saison en cours (si les saisons sont activées).
pub fn season() -> Option<&'static Season> {
    if !app().prefs.borrow().seasons {
        return None;
    }
    let today = Local::now().date_naive();
    SEASONS.iter().find(|s| {
        [today.year() - 1, today.year()].iter().any(|&y| {
            let (a, b) = range(s, y);
            today >= a && today <= b
        })
    })
}

pub fn season_label(s: &Season) -> String {
    tr(s.label)
}

pub fn dark() -> bool {
    let a = app();
    let theme = a.prefs.borrow().theme.clone();
    match theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => a.app.appearance().dark,
    }
}

/// Vrai : les couleurs du système par défaut, au lieu du vert de ThermoBox
/// (Android 12 et plus récent, où l'utilisateur choisit les siennes).
///
/// Les réglages de l'appareil peuvent les refuser (`system_colors`).
pub static SYSTEM_COLORS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Couleur d'accent effective (`None` : celle du système).
pub fn accent() -> Option<Color> {
    let a = app();
    let choice = a.prefs.borrow().accent.clone();
    let dk = dark();
    let system = SYSTEM_COLORS.load(std::sync::atomic::Ordering::Relaxed) && a.prefs.borrow().system_colors;
    if choice == "default" && !system {
        if let Some(s) = season() {
            return Some(palette_color(s.h, s.c, dk));
        }
        // iOS : le vert de la marque, éclairci pour rester lisible sur le verre sombre.
        if cfg!(target_os = "ios") && dk {
            return Some(Color::hex("#7FD6B0"));
        }
        return Some(DEFAULT_ACCENT);
    }
    if choice == "system" || system {
        return None;
    }
    if let Some(p) = PALETTES.iter().find(|p| p.id == choice) {
        return Some(palette_color(p.h, p.c, dk));
    }
    if choice.starts_with('#') {
        return Some(Color::hex(&choice));
    }
    Some(DEFAULT_ACCENT)
}

/// Accent affiché (le système si choisi).
pub fn accent_shown() -> Color {
    accent().or_else(|| app().app.appearance().accent).unwrap_or_else(|| DEFAULT_ACCENT)
}

/// Teinte légère du fond de fenêtre, dérivée de l'accent.
pub fn tint() -> Option<Color> {
    // Le fond de Material porte déjà la teinte ; celui d'iOS est posé par `apply`.
    if cfg!(any(target_os = "android", target_os = "ios")) || !app().prefs.borrow().tint {
        return None;
    }
    let (_, c, h) = to_oklch(accent_shown());
    Some(palette_color(h, c.min(0.06), dark()).with_alpha(if dark() { 34 } else { 26 }))
}

/// Applique le thème, l'accent et la teinte à l'application.
///
/// Idempotent : ne renvoie au système que ce qui a changé depuis la
/// dernière fois. Un changement de thème du système (évènement
/// d'apparence) rappelle `apply` ; renvoyer le même thème relancerait cet
/// évènement et ferait boucler l'application.
pub fn apply() {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(ColorScheme, Option<Color>, Option<Color>, bool)>> =
            const { std::cell::RefCell::new(None) };
    }
    let a = app();
    let theme = a.prefs.borrow().theme.clone();
    let scheme = match theme.as_str() {
        "dark" => ColorScheme::Dark,
        "light" => ColorScheme::Light,
        _ => ColorScheme::System,
    };
    let accent = accent();
    let tint = tint();
    let blur = a.prefs.borrow().blur;
    #[cfg(target_os = "ios")]
    a.win.set_background(Some(Color::hex(if dark() { "#0B0F0D" } else { "#EEF2EE" })));
    let last = LAST.with(|l| *l.borrow());
    let (s0, a0, t0, b0) = match last {
        Some(x) => (Some(x.0), Some(x.1), Some(x.2), Some(x.3)),
        None => (None, None, None, None),
    };
    if s0 != Some(scheme) {
        a.app.set_color_scheme(scheme);
    }
    if a0 != Some(accent) {
        a.app.set_accent_color(accent);
    }
    if t0 != Some(tint) && !cfg!(target_os = "ios") {
        a.win.set_tint(tint);
    }
    if b0 != Some(blur) {
        a.win.set_material(if blur { Material::Surface } else { Material::Solid });
    }
    LAST.with(|l| *l.borrow_mut() = Some((scheme, accent, tint, blur)));
}

/// La prochaine saison et son premier jour (après aujourd'hui).
pub fn next_season() -> Option<(&'static Season, NaiveDate)> {
    let today = Local::now().date_naive();
    SEASONS
        .iter()
        .flat_map(|s| [today.year(), today.year() + 1].into_iter().map(move |y| (s, range(s, y).0)))
        .filter(|(_, start)| *start > today)
        .min_by_key(|(_, start)| *start)
}

/// La saison de ce jour, que les saisons soient activées ou non.
pub fn season_of_today() -> Option<&'static Season> {
    let today = Local::now().date_naive();
    SEASONS.iter().find(|s| {
        [today.year() - 1, today.year()].iter().any(|&y| {
            let (a, b) = range(s, y);
            today >= a && today <= b
        })
    })
}
