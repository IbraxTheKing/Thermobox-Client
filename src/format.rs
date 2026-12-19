//! Unités, nombres, dates et textes (comme `core/unit.ts`, `core/dates.ts`,
//! `core/text.ts` du client Angular).

use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeZone};
use serde_json::Value;

use crate::i18n::{self, tr, tr1};

static FAHRENHEIT: AtomicBool = AtomicBool::new(false);

pub fn set_fahrenheit(v: bool) {
    FAHRENHEIT.store(v, Ordering::Relaxed);
}

pub fn fahrenheit() -> bool {
    FAHRENHEIT.load(Ordering::Relaxed)
}

pub fn symbol() -> &'static str {
    if fahrenheit() {
        "°F"
    } else {
        "°C"
    }
}

pub fn from_celsius(c: f64) -> f64 {
    if fahrenheit() {
        c * 9.0 / 5.0 + 32.0
    } else {
        c
    }
}

pub fn to_celsius(v: f64) -> f64 {
    if fahrenheit() {
        (v - 32.0) * 5.0 / 9.0
    } else {
        v
    }
}

/// Saisie de l'utilisateur → °C arrondi au dixième.
pub fn input_to_celsius(v: f64) -> f64 {
    (to_celsius(v) * 10.0).round() / 10.0
}

/// Pas d'une consigne dans l'unité affichée.
pub fn setpoint_step() -> f64 {
    if fahrenheit() {
        1.0
    } else {
        0.5
    }
}

/// Nombre à une décimale (séparateur de la langue).
pub fn one(v: f64) -> String {
    let s = format!("{:.1}", v);
    if i18n::decimal() == ',' {
        s.replace('.', ",")
    } else {
        s
    }
}

pub fn num(v: f64, digits: usize) -> String {
    let s = format!("{:.*}", digits, v);
    if i18n::decimal() == ',' {
        s.replace('.', ",")
    } else {
        s
    }
}

/// Température (°C reçue) dans l'unité choisie, une décimale, « — » sinon.
pub fn t(c: Option<f64>) -> String {
    match c {
        Some(c) if c.is_finite() => one(from_celsius(c)),
        _ => "—".into(),
    }
}

pub fn with_symbol(c: Option<f64>) -> String {
    match c {
        Some(_) => format!("{} {}", t(c), symbol()),
        None => "—".into(),
    }
}

/// Écart signé (« +1,2° », « −0,5° »).
pub fn delta(d: Option<f64>) -> String {
    let Some(d) = d.filter(|d| d.is_finite()) else { return String::new() };
    let v = if fahrenheit() { d * 9.0 / 5.0 } else { d };
    let r = (v * 10.0).round() / 10.0;
    format!("{}{}°", if r >= 0.0 { "+" } else { "−" }, one(r.abs()))
}

/// Valeur d'un champ de consigne (unité affichée).
pub fn for_input(c: f64) -> f64 {
    let v = from_celsius(c);
    if fahrenheit() {
        v.round()
    } else {
        (v * 10.0).round() / 10.0
    }
}

/// « 3 salles », « 1 salle ».
pub fn plural(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n > 1 { tr(plural) } else { tr(singular) })
}

// ── Textes ──────────────────────────────────────────────────────────────

/// Minuscules sans accents (recherche).
pub fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ÿ' => 'y',
            'ñ' => 'n',
            'œ' => 'o',
            'æ' => 'a',
            c => c,
        })
        .collect()
}

/// Tous les mots de `search` sont dans `text`.
pub fn matches(text: &str, search: &str) -> bool {
    let t = normalize(text);
    normalize(search).split_whitespace().all(|w| t.contains(w))
}

pub fn initial(name: &str) -> String {
    name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

pub fn cmp_names(a: &str, b: &str) -> std::cmp::Ordering {
    normalize(a).cmp(&normalize(b))
}

// ── Dates ───────────────────────────────────────────────────────────────

/// Date du serveur : ISO 8601 (avec ou sans fuseau), nombre (ms) ou tableau
/// `[a, m, j, h, mi, s, nano]` (ancien format, heure locale).
pub fn parse(v: &Value) -> Option<DateTime<Local>> {
    match v {
        Value::String(s) => parse_str(s),
        Value::Number(n) => Local.timestamp_millis_opt(n.as_i64()?).single(),
        Value::Array(a) => {
            let g = |i: usize, d: i64| a.get(i).and_then(|x| x.as_i64()).unwrap_or(d);
            Local
                .with_ymd_and_hms(g(0, 1970) as i32, g(1, 1) as u32, g(2, 1) as u32, g(3, 0) as u32, g(4, 0) as u32, g(5, 0) as u32)
                .single()
        }
        _ => None,
    }
}

pub fn parse_str(s: &str) -> Option<DateTime<Local>> {
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Local));
    }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Local.from_local_datetime(&n).single();
        }
    }
    None
}

pub fn opt(v: &Option<Value>) -> Option<DateTime<Local>> {
    v.as_ref().and_then(parse)
}

/// Instant ISO (UTC) pour les requêtes.
pub fn instant(d: DateTime<Local>) -> String {
    d.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn hhmm(d: DateTime<Local>) -> String {
    d.format("%H:%M").to_string()
}

pub fn ddmm(d: DateTime<Local>) -> String {
    if i18n::english() {
        d.format("%d/%m").to_string()
    } else {
        d.format("%d/%m").to_string()
    }
}

/// « 16/11 14:05 ».
pub fn ddmm_hhmm(d: Option<DateTime<Local>>) -> String {
    d.map(|d| format!("{} {}", ddmm(d), hhmm(d))).unwrap_or_default()
}

/// « 16/11 à 14:05 ».
pub fn ddmm_at_hhmm(d: Option<DateTime<Local>>) -> String {
    d.map(|d| crate::i18n::tr2("{0} à {1}", ddmm(d), hhmm(d))).unwrap_or_default()
}

/// « 16/11/2026 14:05 ».
pub fn full(d: Option<DateTime<Local>>) -> String {
    d.map(|d| d.format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default()
}

const MONTHS_FR: [&str; 12] =
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MONTHS_EN: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// « 16 novembre 2026 à 14:05 », « jamais ».
pub fn long(d: Option<DateTime<Local>>) -> String {
    match d {
        Some(d) => {
            let m = d.month0() as usize;
            let date = if i18n::english() {
                format!("{} {}, {}", MONTHS_EN[m], d.day(), d.year())
            } else {
                format!("{} {} {}", d.day(), MONTHS_FR[m], d.year())
            };
            crate::i18n::tr2("{0} à {1}", date, hhmm(d))
        }
        None => tr("jamais"),
    }
}

pub fn long_date(d: DateTime<Local>) -> String {
    let m = d.month0() as usize;
    if i18n::english() {
        format!("{} {}, {}", MONTHS_EN[m], d.day(), d.year())
    } else {
        format!("{} {} {}", d.day(), MONTHS_FR[m], d.year())
    }
}

/// « il y a 5 min », « il y a 2 h »…
pub fn ago(d: Option<DateTime<Local>>) -> String {
    let Some(d) = d else { return String::new() };
    let s = (Local::now() - d).num_seconds();
    if s < 60 {
        tr("à l'instant")
    } else if s < 3600 {
        tr1("il y a {0} min", s / 60)
    } else if s < 86_400 {
        tr1("il y a {0} h", s / 3600)
    } else {
        tr1("il y a {0} j", s / 86_400)
    }
}

/// Durée en secondes → « 2 j 3 h », « 5 min ».
pub fn duration(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, (secs % 86_400) / 3600, (secs % 3600) / 60);
    if d > 0 {
        format!("{d} {} {h} h", tr("j"))
    } else if h > 0 {
        format!("{h} h {m:02}")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{secs} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures() {
        set_fahrenheit(false);
        crate::i18n::init("fr", "fr");
        assert_eq!(t(Some(21.04)), "21,0");
        assert_eq!(delta(Some(-0.54)), "−0,5°");
        assert_eq!(delta(Some(1.25)), "+1,3°");
        set_fahrenheit(true);
        assert_eq!(t(Some(20.0)), "68,0");
        set_fahrenheit(false);
    }

    #[test]
    fn search() {
        assert!(matches("Salle de réunion Été", "reunion ete"));
        assert!(!matches("Bureau", "salle"));
    }

    #[test]
    fn dates() {
        assert!(parse_str("2026-11-16T10:00:00Z").is_some());
        assert!(parse_str("2026-11-16T10:00:00.123").is_some());
    }
}
