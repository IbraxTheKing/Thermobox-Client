//! Couleurs d'état des salles : fond, texte et détail d'une tuile, selon le
//! thème et le mode daltonien.

use nativeui::Color;

use crate::app::app;
use crate::colors::{temperature_color, tint_soft, tint_strong, RoomState};
use crate::model::RoomSummary;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub background: Color,
    pub ink: Color,
    pub detail: Color,
}

fn look(bg: &str, ink: &str, detail: &str) -> Look {
    Look { background: Color::hex(bg), ink: Color::hex(ink), detail: Color::hex(detail) }
}

/// Couleurs d'un état. Bleu et orange restent distincts dans une vision
/// rouge-vert ; turquoise et rose dans une vision bleu-jaune.
pub fn state(s: RoomState) -> Look {
    let dark = theme::dark();
    let mode = app().prefs.borrow().color_vision.clone();
    use RoomState::*;
    match (s, mode.as_str(), dark) {
        (Unknown, _, false) => look("#E4EAE4", "#171D19", "#404943"),
        (Unknown, _, true) => look("#262B27", "#DEE4DE", "#BFC9C1"),
        (Stable, "none", false) => look("#D3EBD3", "#1E3B1F", "#2F6534"),
        (Stable, "none", true) => look("#21432A", "#CDEBCF", "#A3D3A8"),
        (Stable, _, false) => look("#ECE9D2", "#2E2B16", "#5B5730"),
        (Stable, _, true) => look("#3A3823", "#EDE9CD", "#CFCAA4"),
        (Heating, "blue-yellow", false) => look("#BFE9E4", "#003733", "#075E57"),
        (Heating, "blue-yellow", true) => look("#0B4A45", "#BDF0EA", "#8FD5CD"),
        (Heating, _, false) => look("#CFE5F5", "#00344F", "#1B5A80"),
        (Heating, _, true) => look("#123A52", "#BCE0FA", "#9CCBEB"),
        (TooHot, "blue-yellow", false) => look("#FBD3DC", "#4A0A1E", "#8C2745"),
        (TooHot, "blue-yellow", true) => look("#5E1D32", "#FFD9E1", "#F6AFC0"),
        (TooHot, _, false) => look("#FBDDC9", "#4A2000", "#8A4310"),
        (TooHot, _, true) => look("#5A3012", "#FFDCC6", "#F5B78E"),
    }
}

/// Une salle : la couleur de son état, ou celle de sa température.
pub fn room(r: &RoomSummary) -> Look {
    if app().prefs.borrow().home_colors != "temperature" || r.room.temperature.is_none() {
        return state(r.state);
    }
    let dark = theme::dark();
    let (base, ink) = if dark { ("#1F1F1F", "#EEF2F0") } else { ("#FFFFFF", "#1B1B1B") };
    let c = temperature_color(r.room.temperature);
    Look { background: tint_soft(c, Color::hex(base), dark), ink: Color::hex(ink), detail: tint_strong(c, dark) }
}

/// Le signe d'un état, en plus de sa couleur.
pub fn sign(s: RoomState) -> &'static str {
    if app().prefs.borrow().color_vision == "none" {
        return "";
    }
    match s {
        RoomState::Heating => "▼ ",
        RoomState::Stable => "● ",
        RoomState::TooHot => "▲ ",
        RoomState::Unknown => "",
    }
}

pub fn label(s: RoomState) -> String {
    use crate::i18n::tr;
    match s {
        RoomState::Stable => tr("À la consigne"),
        RoomState::Heating => tr("En chauffe"),
        RoomState::TooHot => tr("Trop chaud"),
        RoomState::Unknown => tr("Pas de mesure"),
    }
}
