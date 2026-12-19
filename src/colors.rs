//! États et couleurs des salles (comme `core/state.ts` et `core/colors.ts`),
//! couleurs d'accent de ThermoBox (`core/accent.ts`, OKLCH → sRGB).

use nativeui::{Color, Tone};

use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum RoomState {
    Stable,
    Heating,
    TooHot,
    Unknown,
}

pub const STATE_ORDER: [RoomState; 4] = [RoomState::Stable, RoomState::Heating, RoomState::TooHot, RoomState::Unknown];

/// Écart à partir duquel une salle s'éloigne de sa consigne.
pub const TARGET_THRESHOLD: f64 = 0.5;

impl RoomState {
    pub fn of(average: Option<f64>, setpoint: Option<f64>) -> Self {
        match (average, setpoint) {
            (Some(a), Some(s)) => {
                let d = a - s;
                if d <= -TARGET_THRESHOLD {
                    RoomState::Heating
                } else if d >= TARGET_THRESHOLD {
                    RoomState::TooHot
                } else {
                    RoomState::Stable
                }
            }
            _ => RoomState::Unknown,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            RoomState::Stable => "STABLE",
            RoomState::Heating => "HEATING",
            RoomState::TooHot => "TOO_HOT",
            RoomState::Unknown => "UNKNOWN",
        }
    }

    pub fn label(self) -> String {
        tr(match self {
            RoomState::Stable => "Stable",
            RoomState::Heating => "En chauffe",
            RoomState::TooHot => "Trop chaud",
            RoomState::Unknown => "Pas de données",
        })
    }

    /// Nom court des feux du tableau (« À la consigne »…).
    pub fn light_name(self) -> String {
        tr(match self {
            RoomState::Stable => "À la consigne",
            RoomState::Heating => "En chauffe",
            RoomState::TooHot => "Trop chaudes",
            RoomState::Unknown => "Sans données",
        })
    }

    pub fn tone(self) -> Tone {
        match self {
            RoomState::Stable => Tone::Success,
            RoomState::Heating => Tone::Accent,
            RoomState::TooHot => Tone::Error,
            RoomState::Unknown => Tone::Dim,
        }
    }

    /// Couleur d'état (pastilles, courbes).
    pub fn color(self, dark: bool) -> Color {
        match (self, dark) {
            (RoomState::Stable, false) => Color::hex("#2f8a5b"),
            (RoomState::Stable, true) => Color::hex("#5cc48e"),
            (RoomState::Heating, false) => Color::hex("#2f6db8"),
            (RoomState::Heating, true) => Color::hex("#6aa6ec"),
            (RoomState::TooHot, false) => Color::hex("#c4453a"),
            (RoomState::TooHot, true) => Color::hex("#ef7b6e"),
            (RoomState::Unknown, false) => Color::hex("#7c8680"),
            (RoomState::Unknown, true) => Color::hex("#9aa49e"),
        }
    }

    pub fn off_setpoint(self) -> bool {
        matches!(self, RoomState::Heating | RoomState::TooHot)
    }
}

fn lerp_stops(stops: &[(f64, [u8; 3])], x: f64) -> Color {
    let v = x.clamp(stops[0].0, stops[stops.len() - 1].0);
    for w in stops.windows(2) {
        let (a, ca) = w[0];
        let (b, cb) = w[1];
        if v <= b {
            let t = if b > a { (v - a) / (b - a) } else { 0.0 };
            return Color::rgb(ca[0], ca[1], ca[2]).mix(Color::rgb(cb[0], cb[1], cb[2]), t);
        }
    }
    let l = stops[stops.len() - 1].1;
    Color::rgb(l[0], l[1], l[2])
}

const DELTA_LIGHT: [(f64, [u8; 3]); 7] = [
    (-2.5, [47, 95, 174]),
    (-1.2, [169, 193, 226]),
    (-0.5, [183, 219, 193]),
    (0.0, [172, 213, 183]),
    (0.5, [183, 219, 193]),
    (1.2, [240, 180, 143]),
    (2.5, [201, 74, 53]),
];

const DELTA_DARK: [(f64, [u8; 3]); 7] = [
    (-2.5, [70, 115, 196]),
    (-1.2, [43, 68, 103]),
    (-0.5, [34, 72, 52]),
    (0.0, [33, 80, 55]),
    (0.5, [34, 72, 52]),
    (1.2, [110, 64, 42]),
    (2.5, [200, 82, 60]),
];

/// Couleur d'une case du « Panneau de configuration » : fond, texte, texte doux.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CellColor {
    pub background: Color,
    pub text: Color,
    pub soft: Color,
}

pub fn delta_color(delta: Option<f64>, dark: bool, tolerance: f64) -> CellColor {
    let Some(d) = delta.filter(|d| d.is_finite()).map(|d| d / tolerance.max(0.1)) else {
        return if dark {
            CellColor { background: Color::rgb(33, 39, 36), text: Color::hex("#9aa49e"), soft: Color::hex("#7c8680") }
        } else {
            CellColor { background: Color::rgb(236, 238, 233), text: Color::hex("#5d6862"), soft: Color::hex("#7c8680") }
        };
    };
    let bg = lerp_stops(if dark { &DELTA_DARK } else { &DELTA_LIGHT }, d);
    let light = 0.299 * bg.r as f64 + 0.587 * bg.g as f64 + 0.114 * bg.b as f64 > 150.0;
    CellColor {
        background: bg,
        text: if light { Color::hex("#1d2421") } else { Color::rgb(255, 255, 255) },
        soft: if light { Color::rgba(29, 36, 33, 168) } else { Color::rgba(255, 255, 255, 199) },
    }
}

const TEMPERATURE: [(f64, [u8; 3]); 7] = [
    (16.0, [0x3d, 0x6c, 0xb4]),
    (18.5, [0x2e, 0x8c, 0xa0]),
    (20.0, [0x3a, 0x8f, 0x78]),
    (21.8, [0x5f, 0x9a, 0x57]),
    (23.0, [0xc0, 0x8a, 0x3a]),
    (24.5, [0xd0, 0x66, 0x3f]),
    (26.0, [0xc2, 0x41, 0x3a]),
];

const DELTA_HOME: [(f64, [u8; 3]); 7] = [
    (-2.5, [0x3d, 0x6c, 0xb4]),
    (-1.2, [0x2e, 0x8c, 0xa0]),
    (-0.5, [0x3a, 0x8f, 0x78]),
    (0.5, [0x4f, 0x97, 0x62]),
    (0.95, [0xc0, 0x8a, 0x3a]),
    (1.7, [0xd0, 0x66, 0x3f]),
    (2.5, [0xc2, 0x41, 0x3a]),
];

pub const UNKNOWN: Color = Color::rgb(0x8a, 0x96, 0x90);

pub fn temperature_color(t: Option<f64>) -> Color {
    match t.filter(|t| t.is_finite()) {
        Some(t) => lerp_stops(&TEMPERATURE, t),
        None => UNKNOWN,
    }
}

/// Couleur d'une pièce (« Maison ») : selon l'écart à la consigne ou la température.
pub fn room_color(temperature: Option<f64>, setpoint: Option<f64>, by_delta: bool, tolerance: f64) -> Color {
    match (by_delta, temperature, setpoint) {
        (true, Some(t), Some(s)) => lerp_stops(&DELTA_HOME, (t - s) / tolerance.max(0.1)),
        _ => temperature_color(temperature),
    }
}

/// Fond teinté doux (page d'une pièce, carte).
pub fn tint_soft(c: Color, base: Color, dark: bool) -> Color {
    base.mix(c, if dark { 0.30 } else { 0.24 })
}

/// Couleur forte lisible (texte sur fond teinté).
pub fn tint_strong(c: Color, dark: bool) -> Color {
    if dark {
        c.mix(Color::rgb(255, 255, 255), 0.28)
    } else {
        c.mix(Color::hex("#1d2421"), 0.22)
    }
}

// ── Accent (OKLCH → sRGB) ───────────────────────────────────────────────

pub struct Palette {
    pub id: &'static str,
    pub label: &'static str,
    pub h: f64,
    pub c: f64,
}

pub const PALETTES: [Palette; 8] = [
    Palette { id: "ocean", label: "Océan", h: 250.0, c: 0.12 },
    Palette { id: "lagoon", label: "Lagon", h: 205.0, c: 0.09 },
    Palette { id: "moss", label: "Mousse", h: 130.0, c: 0.08 },
    Palette { id: "amber", label: "Ambre", h: 70.0, c: 0.11 },
    Palette { id: "coral", label: "Corail", h: 35.0, c: 0.13 },
    Palette { id: "rose", label: "Rose", h: 355.0, c: 0.12 },
    Palette { id: "lavender", label: "Lavande", h: 295.0, c: 0.12 },
    Palette { id: "slate", label: "Ardoise", h: 255.0, c: 0.025 },
];

/// Accent par défaut de ThermoBox.
pub const DEFAULT_ACCENT: Color = Color::rgb(0x2f, 0x6b, 0x58);

/// OKLCH → sRGB (Björn Ottosson).
pub fn oklch(l: f64, c: f64, h: f64) -> Color {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
    let g = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
    let bb = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3;
    let enc = |x: f64| {
        let x = x.clamp(0.0, 1.0);
        let v = if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u8
    };
    Color::rgb(enc(r), enc(g), enc(bb))
}

/// Accent d'une palette (clarté adaptée au thème).
pub fn palette_color(h: f64, c: f64, dark: bool) -> Color {
    oklch(if dark { 0.72 } else { 0.52 }, c, h)
}

/// sRGB → (L, C, h) OKLCH (accent du système en palette).
pub fn to_oklch(col: Color) -> (f64, f64, f64) {
    let dec = |v: u8| {
        let x = v as f64 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (dec(col.r), dec(col.g), dec(col.b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let ll = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    (ll, (a * a + bb * bb).sqrt(), bb.atan2(a).to_degrees().rem_euclid(360.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        assert_eq!(RoomState::of(Some(19.0), Some(20.0)), RoomState::Heating);
        assert_eq!(RoomState::of(Some(20.2), Some(20.0)), RoomState::Stable);
        assert_eq!(RoomState::of(Some(21.0), Some(20.0)), RoomState::TooHot);
        assert_eq!(RoomState::of(None, Some(20.0)), RoomState::Unknown);
    }

    #[test]
    fn oklch_round_trip() {
        let c = Color::hex("#2f6b58");
        let (l, ch, h) = to_oklch(c);
        let back = oklch(l, ch, h);
        assert!((back.r as i32 - c.r as i32).abs() <= 1 && (back.g as i32 - c.g as i32).abs() <= 1);
    }
}
