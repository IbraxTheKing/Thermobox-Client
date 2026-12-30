//! Les composants déclaratifs des plugins (`view.show`) — le même format que
//! `plugins/plugin-components.ts` du client Angular, vérifié avec les mêmes
//! règles, puis dessiné avec les widgets natifs (WinUI 3, GTK 4, AppKit).

use std::cell::RefCell;
use std::rc::Rc;

use nativeui::prelude::*;
use serde_json::{json, Map, Value};

use crate::app::any;
use crate::{chart, format, theme, ui};

const DEPTH: usize = 12;
const NODES: usize = 2000;
const TEXT: usize = 2000;
const ROWS: usize = 500;
const POINTS: usize = 5000;

const TYPES: [&str; 19] = [
    "text", "row", "column", "grid", "card", "stat", "badge", "notice", "table", "list", "chart",
    "button", "field", "form", "image", "link", "divider", "spacer", "progress",
];
const TONES: [&str; 5] = ["neutral", "info", "good", "warn", "bad"];
pub const ICONS: [&str; 47] = [
    "home",
    "building",
    "layers",
    "room",
    "thermometer",
    "sun",
    "moon",
    "cloud",
    "rain",
    "snow",
    "wind",
    "drop",
    "bolt",
    "warning",
    "info",
    "check",
    "close",
    "clock",
    "calendar",
    "chart",
    "bell",
    "user",
    "users",
    "settings",
    "refresh",
    "plus",
    "minus",
    "edit",
    "trash",
    "search",
    "star",
    "heart",
    "arrow-up",
    "arrow-down",
    "arrow-right",
    "external",
    "download",
    "upload",
    "lock",
    "key",
    "server",
    "box",
    "list",
    "table",
    "leaf",
    "fire",
    "layers",
];

/// L'icône native d'une icône des plugins (ou d'une PrimeIcon « pi-… » : au plus proche).
pub fn icon(name: &str) -> StandardIcon {
    match name.trim_start_matches("pi-") {
        "home" => StandardIcon::Home,
        "building" => StandardIcon::Building,
        "layers" | "clone" => StandardIcon::Layers,
        "room" | "th-large" => StandardIcon::Grid,
        "thermometer" | "gauge" => StandardIcon::Thermometer,
        "sun" | "fire" => StandardIcon::Sun,
        "moon" => StandardIcon::Moon,
        "cloud" | "rain" | "snow" => StandardIcon::Cloud,
        "cloud-download" => StandardIcon::CloudDownload,
        "wind" | "forward" => StandardIcon::Activity,
        "drop" | "tint" => StandardIcon::Activity,
        "bolt" => StandardIcon::Performance,
        "warning" | "exclamation-triangle" => StandardIcon::Warning,
        "info" | "info-circle" => StandardIcon::Info,
        "check" => StandardIcon::Check,
        "close" | "times" => StandardIcon::Close,
        "clock" => StandardIcon::Clock,
        "calendar" => StandardIcon::Calendar,
        "chart" | "chart-line" => StandardIcon::Chart,
        "bell" => StandardIcon::Bell,
        "user" => StandardIcon::User,
        "users" => StandardIcon::Users,
        "settings" | "cog" => StandardIcon::Settings,
        "refresh" => StandardIcon::Refresh,
        "plus" => StandardIcon::Add,
        "minus" => StandardIcon::Remove,
        "edit" | "pencil" => StandardIcon::Edit,
        "trash" => StandardIcon::Delete,
        "search" => StandardIcon::Search,
        "star" => StandardIcon::Star,
        "heart" => StandardIcon::Heart,
        "arrow-up" => StandardIcon::ArrowUp,
        "arrow-down" => StandardIcon::ArrowDown,
        "arrow-right" => StandardIcon::ChevronRight,
        "external" | "external-link" => StandardIcon::External,
        "download" => StandardIcon::Download,
        "upload" => StandardIcon::Upload,
        "lock" => StandardIcon::Lock,
        "key" => StandardIcon::Lock,
        "server" => StandardIcon::Server,
        "list" => StandardIcon::List,
        "table" => StandardIcon::Grid,
        "leaf" | "sparkles" => StandardIcon::Lightbulb,
        _ => StandardIcon::Extensions,
    }
}

fn tone(t: Option<&str>) -> Tone {
    match t {
        Some("info") => Tone::Accent,
        Some("good") => Tone::Success,
        Some("warn") => Tone::Warning,
        Some("bad") => Tone::Error,
        _ => Tone::Neutral,
    }
}

// ── Vérification ────────────────────────────────────────────────────────

struct Check {
    count: usize,
}

fn fail<T>(path: &str, m: &str) -> Result<T, String> {
    Err(format!("show: {path}: {m}"))
}

fn s(
    n: &Map<String, Value>,
    k: &str,
    path: &str,
    required: bool,
    max: usize,
) -> Result<Option<String>, String> {
    match n.get(k) {
        None | Some(Value::Null) => {
            if required {
                fail(path, &format!("{k}: text expected"))
            } else {
                Ok(None)
            }
        }
        Some(Value::String(v)) => Ok(Some(v.chars().take(max).collect())),
        Some(Value::Number(v)) => Ok(Some(v.to_string())),
        _ => fail(path, &format!("{k}: text expected")),
    }
}

fn one_of(
    n: &Map<String, Value>,
    k: &str,
    list: &[&str],
    path: &str,
) -> Result<Option<String>, String> {
    match n.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) if list.contains(&v.as_str()) => Ok(Some(v.clone())),
        _ => fail(path, &format!("{k}: one of {}", list.join(", "))),
    }
}

fn number(n: &Map<String, Value>, k: &str, path: &str) -> Result<Option<f64>, String> {
    match n.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(v)) => Ok(v.as_f64().filter(|x| x.is_finite())),
        _ => fail(path, &format!("{k}: number expected")),
    }
}

fn valid_action(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 60
        && a.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
}

fn valid_name(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 60
        && a.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}

/// Les pages de l'application connues des deux clients.
pub fn valid_route(to: &str) -> bool {
    let path = to.split('?').next().unwrap_or("");
    let Some(rest) = path.strip_prefix("/app/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        ["overview" | "rooms" | "measurements" | "plugins" | "profile" | "preferences" | "about"
        | "management" | "server"] => true,
        ["room", id] => !id.is_empty() && id.len() <= 12 && id.bytes().all(|c| c.is_ascii_digit()),
        ["plugin", p, v] => (3..=64).contains(&p.len()) && !v.is_empty() && v.len() <= 41,
        _ => false,
    }
}

/// L'arbre vérifié et copié (propriétés inconnues retirées) ; une erreur dit où.
pub fn check(raw: &Value) -> Result<Vec<Value>, String> {
    let list: Vec<&Value> = match raw {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    let mut c = Check { count: 0 };
    list.iter()
        .enumerate()
        .map(|(i, v)| c.walk(v, &format!("[{i}]"), 1))
        .collect()
}

impl Check {
    fn walk(&mut self, v: &Value, path: &str, depth: usize) -> Result<Value, String> {
        self.count += 1;
        if self.count > NODES {
            return fail(path, "2000 components at most");
        }
        if depth > DEPTH {
            return fail(path, "12 levels at most");
        }
        let Some(n) = v.as_object() else {
            return fail(path, "a component is an object { type, … }");
        };
        let Some(ty) = n
            .get("type")
            .and_then(|t| t.as_str())
            .filter(|t| TYPES.contains(t))
        else {
            return fail(path, &format!("type: one of {}", TYPES.join(", ")));
        };
        let p = format!("{path}({ty})");
        let mut o = Map::new();
        o.insert("type".into(), json!(ty));
        macro_rules! put {
            ($k:expr, $v:expr) => {
                if let Some(v) = $v {
                    o.insert(String::from($k), v);
                }
            };
        }
        macro_rules! text {
            ($k:expr, $req:expr, $max:expr) => {
                s(n, $k, &p, $req, $max)?.map(Value::String)
            };
        }
        macro_rules! pick {
            ($k:expr, $list:expr) => {
                one_of(n, $k, &$list, &p)?.map(Value::String)
            };
        }
        let children = |me: &mut Check| -> Result<Value, String> {
            match n.get("children") {
                None | Some(Value::Null) => Ok(json!([])),
                Some(Value::Array(a)) => {
                    let mut out = Vec::new();
                    for (i, c) in a.iter().enumerate() {
                        out.push(me.walk(c, &format!("{p}.children[{i}]"), depth + 1)?);
                    }
                    Ok(Value::Array(out))
                }
                _ => fail(&p, "children: a list"),
            }
        };
        match ty {
            "text" => {
                put!("text", text!("text", true, TEXT));
                put!(
                    "style",
                    pick!(
                        "style",
                        ["body", "title", "subtitle", "caption", "muted", "mono", "strong"]
                    )
                );
                put!("tone", pick!("tone", TONES));
                put!("icon", pick!("icon", ICONS));
            }
            "row" | "column" => {
                put!("gap", pick!("gap", ["none", "small", "medium", "large"]));
                put!(
                    "align",
                    pick!("align", ["start", "center", "end", "stretch"])
                );
                put!("wrap", Some(json!(n.get("wrap") == Some(&json!(true)))));
                let c = children(self)?;
                o.insert("children".into(), c);
            }
            "grid" => {
                let cols = number(n, "columns", &p)?.unwrap_or(2.0);
                if ![1.0, 2.0, 3.0, 4.0].contains(&cols) {
                    return fail(&p, "columns: 1 to 4");
                }
                o.insert("columns".into(), json!(cols as i64));
                let c = children(self)?;
                o.insert("children".into(), c);
            }
            "card" => {
                put!("title", text!("title", false, 120));
                put!("subtitle", text!("subtitle", false, 200));
                put!("icon", pick!("icon", ICONS));
                let c = children(self)?;
                o.insert("children".into(), c);
            }
            "stat" => {
                put!("label", text!("label", true, 120));
                let value = match n.get("value") {
                    None | Some(Value::Null) => Value::Null,
                    Some(Value::String(x)) => json!(x.chars().take(60).collect::<String>()),
                    Some(Value::Number(x)) if x.as_f64().map(f64::is_finite).unwrap_or(false) => {
                        json!(x)
                    }
                    _ => return fail(&p, "value: a text or a number"),
                };
                o.insert("value".into(), value);
                put!("unit", text!("unit", false, 20));
                put!("icon", pick!("icon", ICONS));
                put!("tone", pick!("tone", TONES));
                put!("hint", text!("hint", false, 200));
                put!(
                    "temperature",
                    Some(json!(n.get("temperature") == Some(&json!(true))))
                );
            }
            "badge" => {
                put!("text", text!("text", true, 60));
                put!("tone", pick!("tone", TONES));
                put!("icon", pick!("icon", ICONS));
            }
            "notice" => {
                put!("text", text!("text", true, TEXT));
                put!("title", text!("title", false, 120));
                put!("tone", pick!("tone", TONES).or(Some(json!("info"))));
            }
            "table" => {
                let Some(cols) = n
                    .get("columns")
                    .and_then(|c| c.as_array())
                    .filter(|c| !c.is_empty() && c.len() <= 20)
                else {
                    return fail(&p, "columns: 1 to 20");
                };
                let mut columns = Vec::new();
                for (i, c) in cols.iter().enumerate() {
                    let q = format!("{p}.columns[{i}]");
                    let Some(c) = c.as_object() else {
                        return fail(&q, "an object");
                    };
                    let key = s(c, "key", &q, true, 60)?.unwrap_or_default();
                    if !valid_name(&key) {
                        return fail(&q, "key: letters, digits, _ . -");
                    }
                    let mut col = Map::new();
                    col.insert("key".into(), json!(key));
                    col.insert("label".into(), json!(s(c, "label", &q, true, 60)?));
                    if let Some(a) = one_of(c, "align", &["start", "end", "center"], &q)? {
                        col.insert("align".into(), json!(a));
                    }
                    columns.push(Value::Object(col));
                }
                let rows = match n.get("rows") {
                    None | Some(Value::Null) => vec![],
                    Some(Value::Array(r)) if r.len() <= ROWS => r.clone(),
                    _ => return fail(&p, "rows: a list of 500 at most"),
                };
                let mut out = Vec::new();
                for (i, r) in rows.iter().enumerate() {
                    let Some(r) = r.as_object() else {
                        return fail(&format!("{p}.rows[{i}]"), "an object");
                    };
                    let mut row = Map::new();
                    for c in &columns {
                        let k = c["key"].as_str().unwrap_or_default();
                        let v = match r.get(k) {
                            None | Some(Value::Null) => Value::Null,
                            Some(x @ (Value::Number(_) | Value::Bool(_))) => x.clone(),
                            Some(Value::String(x)) => {
                                json!(x.chars().take(500).collect::<String>())
                            }
                            Some(x) => json!(x.to_string().chars().take(500).collect::<String>()),
                        };
                        row.insert(k.into(), v);
                    }
                    out.push(Value::Object(row));
                }
                o.insert("columns".into(), Value::Array(columns));
                o.insert("rows".into(), Value::Array(out));
                put!("empty", text!("empty", false, 200));
            }
            "list" => {
                let items = match n.get("items") {
                    None | Some(Value::Null) => vec![],
                    Some(Value::Array(r)) if r.len() <= ROWS => r.clone(),
                    _ => return fail(&p, "items: a list of 500 at most"),
                };
                let mut out = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let q = format!("{p}.items[{i}]");
                    let Some(it) = it.as_object() else {
                        return fail(&q, "an object");
                    };
                    let mut m = Map::new();
                    m.insert("title".into(), json!(s(it, "title", &q, true, 200)?));
                    for (k, max) in [("subtitle", 300), ("value", 60)] {
                        if let Some(x) = s(it, k, &q, false, max)? {
                            m.insert(k.into(), json!(x));
                        }
                    }
                    if let Some(x) = one_of(it, "icon", &ICONS, &q)? {
                        m.insert("icon".into(), json!(x));
                    }
                    if let Some(a) = s(it, "action", &q, false, 60)? {
                        if !valid_action(&a) {
                            return fail(&q, "invalid action");
                        }
                        m.insert("action".into(), json!(a));
                    }
                    if let Some(d) = data(it.get("data"), &q)? {
                        m.insert("data".into(), d);
                    }
                    out.push(Value::Object(m));
                }
                o.insert("items".into(), Value::Array(out));
                put!("empty", text!("empty", false, 200));
            }
            "chart" => {
                let Some(series) = n
                    .get("series")
                    .and_then(|x| x.as_array())
                    .filter(|x| x.len() <= 12)
                else {
                    return fail(&p, "series: a list of 12 at most");
                };
                let mut points = 0;
                let mut out = Vec::new();
                for (i, sr) in series.iter().enumerate() {
                    let q = format!("{p}.series[{i}]");
                    let Some(sr) = sr.as_object() else {
                        return fail(&q, "an object");
                    };
                    let Some(pts) = sr.get("points").and_then(|x| x.as_array()) else {
                        return fail(&q, "points: a list");
                    };
                    points += pts.len();
                    if points > POINTS {
                        return fail(&p, "5000 points at most");
                    }
                    let mut list = Vec::new();
                    for (j, pt) in pts.iter().enumerate() {
                        let r = format!("{q}.points[{j}]");
                        let x = match pt.get("x") {
                            Some(Value::String(x)) => json!(x.chars().take(40).collect::<String>()),
                            Some(x @ Value::Number(_)) => x.clone(),
                            _ => return fail(&r, "x: a date (ISO 8601), a number or a label"),
                        };
                        let y = match pt.get("y") {
                            None | Some(Value::Null) => Value::Null,
                            Some(Value::Number(y))
                                if y.as_f64().map(f64::is_finite).unwrap_or(false) =>
                            {
                                json!(y)
                            }
                            _ => return fail(&r, "y: a number or null"),
                        };
                        list.push(json!({ "x": x, "y": y }));
                    }
                    let mut m = Map::new();
                    m.insert("name".into(), json!(s(sr, "name", &q, true, 60)?));
                    if let Some(t) = one_of(sr, "tone", &TONES, &q)? {
                        m.insert("tone".into(), json!(t));
                    }
                    m.insert("points".into(), Value::Array(list));
                    out.push(Value::Object(m));
                }
                o.insert("series".into(), Value::Array(out));
                put!(
                    "kind",
                    pick!("kind", ["line", "bar"]).or(Some(json!("line")))
                );
                put!("unit", text!("unit", false, 20));
                put!(
                    "temperature",
                    Some(json!(n.get("temperature") == Some(&json!(true))))
                );
                if let Some(h) = number(n, "height", &p)? {
                    o.insert("height".into(), json!(h.clamp(80.0, 480.0)));
                }
            }
            "button" => {
                let a = s(n, "action", &p, true, 60)?.unwrap_or_default();
                if !valid_action(&a) {
                    return fail(&p, "invalid action");
                }
                o.insert("action".into(), json!(a));
                put!("label", text!("label", true, 80));
                put!(
                    "style",
                    pick!("style", ["primary", "secondary", "danger", "text"])
                );
                put!("icon", pick!("icon", ICONS));
                put!("data", data(n.get("data"), &p)?);
                put!(
                    "disabled",
                    Some(json!(n.get("disabled") == Some(&json!(true))))
                );
            }
            "field" => {
                let name = s(n, "name", &p, true, 60)?.unwrap_or_default();
                if !valid_name(&name) {
                    return fail(&p, "name: letters, digits, _ . -");
                }
                o.insert("name".into(), json!(name));
                put!("label", text!("label", true, 120));
                let kind = one_of(
                    n,
                    "kind",
                    &["text", "number", "select", "switch", "date", "textarea"],
                    &p,
                )?
                .unwrap_or_else(|| "text".into());
                if let Some(c) = s(n, "change", &p, false, 60)? {
                    if !valid_action(&c) {
                        return fail(&p, "invalid change action");
                    }
                    o.insert("change".into(), json!(c));
                }
                match n.get("value") {
                    None | Some(Value::Null) => {}
                    Some(v @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => {
                        o.insert("value".into(), v.clone());
                    }
                    _ => return fail(&p, "value: a text, a number or true/false"),
                }
                for k in ["min", "max", "step"] {
                    put!(k, number(n, k, &p)?.map(|x| json!(x)));
                }
                put!("placeholder", text!("placeholder", false, 120));
                put!("hint", text!("hint", false, 200));
                if kind == "select" {
                    let Some(opts) = n
                        .get("options")
                        .and_then(|x| x.as_array())
                        .filter(|x| x.len() <= 200)
                    else {
                        return fail(&p, "options: a list of 200 at most");
                    };
                    let mut out = Vec::new();
                    for (i, op) in opts.iter().enumerate() {
                        let q = format!("{p}.options[{i}]");
                        let Some(op) = op.as_object() else {
                            return fail(&q, "an object");
                        };
                        out.push(json!({ "value": s(op, "value", &q, true, 200)?, "label": s(op, "label", &q, true, 200)? }));
                    }
                    o.insert("options".into(), Value::Array(out));
                }
                o.insert("kind".into(), json!(kind));
            }
            "form" => {
                let a = s(n, "action", &p, true, 60)?.unwrap_or_default();
                if !valid_action(&a) {
                    return fail(&p, "invalid action");
                }
                o.insert("action".into(), json!(a));
                put!("submit", text!("submit", true, 80));
                let c = children(self)?;
                o.insert("children".into(), c);
            }
            "image" => {
                let src = s(n, "src", &p, true, 200)?.unwrap_or_default();
                let lower = src.to_lowercase();
                if !super::package::safe_path(&src)
                    || ![".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"]
                        .iter()
                        .any(|e| lower.ends_with(e))
                {
                    return fail(&p, "src: an image of the archive (img/logo.png)");
                }
                o.insert("src".into(), json!(src));
                put!("alt", text!("alt", true, 200));
                if let Some(h) = number(n, "height", &p)? {
                    o.insert("height".into(), json!(h.clamp(16.0, 600.0)));
                }
            }
            "link" => {
                let to = s(n, "to", &p, true, 300)?.unwrap_or_default();
                if !valid_route(&to) {
                    return fail(&p, "to: a page of the app (/app/overview, /app/room/12…)");
                }
                o.insert("to".into(), json!(to));
                put!("label", text!("label", true, 120));
                put!("icon", pick!("icon", ICONS));
            }
            "divider" => {}
            "spacer" => put!(
                "size",
                pick!("size", ["small", "medium", "large"]).or(Some(json!("medium")))
            ),
            "progress" => {
                put!(
                    "value",
                    Some(
                        number(n, "value", &p)?
                            .map(|v| json!(v.clamp(0.0, 1.0)))
                            .unwrap_or(Value::Null)
                    )
                );
                put!("label", text!("label", false, 120));
                put!("tone", pick!("tone", TONES));
            }
            _ => unreachable!(),
        }
        Ok(Value::Object(o))
    }
}

fn data(v: Option<&Value>, path: &str) -> Result<Option<Value>, String> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(m)) => {
            let mut out = Map::new();
            for (k, x) in m.iter().take(20) {
                if !valid_name(k) {
                    return fail(path, &format!("invalid key {k}"));
                }
                let t = match x {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    o => o.to_string(),
                };
                out.insert(k.clone(), json!(t.chars().take(500).collect::<String>()));
            }
            Ok(Some(Value::Object(out)))
        }
        _ => fail(path, "data: an object of texts"),
    }
}

// ── Dessin ──────────────────────────────────────────────────────────────

/// Ce qu'une vue donne à ses composants : ses champs (partagés), ses actions, ses images.
#[derive(Clone)]
pub struct Ctx {
    pub values: Rc<RefCell<Map<String, Value>>>,
    pub action: Rc<dyn Fn(&str, Map<String, Value>)>,
    pub image: Rc<dyn Fn(&str) -> Option<Vec<u8>>>,
    pub navigate: Rc<dyn Fn(&str)>,
}

fn st(n: &Value, k: &str) -> Option<String> {
    n.get(k).and_then(|v| v.as_str()).map(str::to_string)
}

fn gap(n: &Value) -> i32 {
    match n.get("gap").and_then(|v| v.as_str()) {
        Some("none") => 0,
        Some("small") => 6,
        Some("large") => 20,
        _ => 12,
    }
}

/// Les composants dans `into`.
pub fn render(nodes: &[Value], into: &VBoxLayout, ctx: &Ctx) {
    for n in nodes {
        if let Some(w) = node(n, ctx) {
            into.add_widget(&w);
        }
    }
}

fn data_of(n: &Value) -> Map<String, Value> {
    n.get("data")
        .and_then(|d| d.as_object())
        .cloned()
        .unwrap_or_default()
}

fn value_text(v: &Value, temperature: bool) -> String {
    match v {
        Value::Null => "—".into(),
        Value::Number(x) => {
            let f = x.as_f64().unwrap_or(0.0);
            if temperature {
                format::t(Some(f))
            } else if f.fract() == 0.0 {
                format::num(f, 0)
            } else {
                format::num(f, 2)
                    .trim_end_matches('0')
                    .trim_end_matches(|c| c == ',' || c == '.')
                    .to_string()
            }
        }
        Value::Bool(b) => {
            if *b {
                "✓".into()
            } else {
                "—".into()
            }
        }
        Value::String(s) => s.clone(),
        o => o.to_string(),
    }
}

fn node(n: &Value, ctx: &Ctx) -> Option<crate::app::Any> {
    let ty = n.get("type")?.as_str()?;
    let children = |into: &VBoxLayout| {
        if let Some(c) = n.get("children").and_then(|c| c.as_array()) {
            render(c, into, ctx);
        }
    };
    Some(match ty {
        "text" => {
            let style = match st(n, "style").as_deref() {
                Some("title") => TextStyle::Title,
                Some("subtitle") => TextStyle::Heading,
                Some("caption") | Some("muted") => TextStyle::Caption,
                Some("mono") => TextStyle::Monospace,
                Some("strong") => TextStyle::Heading,
                _ => TextStyle::Body,
            };
            let l = Label::styled(&st(n, "text").unwrap_or_default(), style);
            l.set_word_wrap(true);
            let t = tone(st(n, "tone").as_deref());
            if st(n, "style").as_deref() == Some("muted") {
                l.set_tone(Tone::Dim);
            } else if t != Tone::Neutral {
                l.set_tone(t);
            }
            match st(n, "icon") {
                Some(i) => {
                    let h = HBoxLayout::with_spacing(6);
                    let ic = Icon::sized(icon(&i), 16);
                    ic.set_valign(Align::Center);
                    ic.set_tone(t);
                    h.add_widget(&ic);
                    h.add_widget(&l);
                    any(&h)
                }
                None => any(&l),
            }
        }
        "row" => {
            if n.get("wrap") == Some(&json!(true)) {
                let f = FlowLayout::new();
                f.set_spacing(gap(n));
                f.set_item_width(160);
                if let Some(c) = n.get("children").and_then(|c| c.as_array()) {
                    for x in c {
                        if let Some(w) = node(x, ctx) {
                            f.add_widget(&w);
                        }
                    }
                }
                any(&f)
            } else {
                let h = HBoxLayout::with_spacing(gap(n));
                if let Some(c) = n.get("children").and_then(|c| c.as_array()) {
                    for x in c {
                        if let Some(w) = node(x, ctx) {
                            if st(n, "align").as_deref() == Some("center") {
                                w.set_valign(Align::Center);
                            }
                            h.add_widget(&w);
                        }
                    }
                }
                any(&h)
            }
        }
        "column" => {
            let v = VBoxLayout::with_spacing(gap(n));
            children(&v);
            any(&v)
        }
        "grid" => {
            let g = GridLayout::new();
            g.set_class("stats", true);
            let cols = n
                .get("columns")
                .and_then(|c| c.as_i64())
                .unwrap_or(2)
                .max(1) as i32;
            if let Some(c) = n.get("children").and_then(|c| c.as_array()) {
                for (i, x) in c.iter().enumerate() {
                    if let Some(w) = node(x, ctx) {
                        w.set_hexpand(true);
                        g.add_widget(&w, i as i32 / cols, i as i32 % cols);
                    }
                }
            }
            any(&g)
        }
        "card" => {
            let card = Card::new();
            card.set_class("panel", true);
            let v = VBoxLayout::with_spacing(12);
            if st(n, "title").is_some() || st(n, "icon").is_some() {
                let head = HBoxLayout::new();
                head.set_class("card-head", true);
                if let Some(i) = st(n, "icon") {
                    let ic = Icon::new(icon(&i));
                    ic.set_class("section-icon", true);
                    head.add_widget(&ic);
                }
                let t = VBoxLayout::with_spacing(2);
                if let Some(title) = st(n, "title") {
                    t.add_widget(&ui::text(&title, "panel-title"));
                }
                if let Some(sub) = st(n, "subtitle") {
                    t.add_widget(&ui::dim(&sub));
                }
                head.add_widget(&t);
                v.add_widget(&head);
            }
            children(&v);
            card.set_layout(&v);
            any(&card)
        }
        "stat" => {
            let card = Card::new();
            card.set_class("stat", true);
            let v = VBoxLayout::new();
            let lab = HBoxLayout::new();
            lab.set_class("stat-label", true);
            if let Some(i) = st(n, "icon") {
                lab.add_widget(&Icon::new(icon(&i)));
            }
            lab.add_widget(&ui::dim(&st(n, "label").unwrap_or_default()));
            v.add_widget(&lab);
            let temperature = n.get("temperature") == Some(&json!(true));
            let unit = if temperature {
                format::symbol().to_string()
            } else {
                st(n, "unit").unwrap_or_default()
            };
            let text = value_text(n.get("value").unwrap_or(&Value::Null), temperature);
            let val = Label::new(&if unit.is_empty() || text == "—" {
                text
            } else {
                format!("{text} {unit}")
            });
            val.set_class("stat-value", true);
            let t = tone(st(n, "tone").as_deref());
            if t != Tone::Neutral {
                val.set_tone(t);
            }
            v.add_widget(&val);
            if let Some(h) = st(n, "hint") {
                v.add_widget(&ui::dim(&h));
            }
            card.set_layout(&v);
            card.set_minimum_size(140, -1);
            any(&card)
        }
        "badge" => {
            let b = Badge::new(
                &st(n, "text").unwrap_or_default(),
                tone(st(n, "tone").as_deref()),
            );
            b.set_halign(Align::Start);
            any(&b)
        }
        "notice" => {
            let t = match st(n, "tone").as_deref() {
                Some("good") => Tone::Success,
                Some("warn") => Tone::Warning,
                Some("bad") => Tone::Error,
                _ => Tone::Accent,
            };
            any(&ui::message(
                &st(n, "title").unwrap_or_default(),
                &st(n, "text").unwrap_or_default(),
                t,
            ))
        }
        "table" => {
            let g = GridLayout::new();
            g.set_class("data-table", true);
            let cols = n
                .get("columns")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            for (j, c) in cols.iter().enumerate() {
                let h = ui::dim(c["label"].as_str().unwrap_or_default());
                g.add_widget(&h, 0, j as i32);
            }
            let rows = n
                .get("rows")
                .and_then(|r| r.as_array())
                .cloned()
                .unwrap_or_default();
            if rows.is_empty() {
                g.add_widget_span(
                    &ui::dim(&st(n, "empty").unwrap_or_else(|| "—".into())),
                    1,
                    0,
                    1,
                    cols.len().max(1) as i32,
                );
            }
            for (i, r) in rows.iter().enumerate() {
                for (j, c) in cols.iter().enumerate() {
                    let k = c["key"].as_str().unwrap_or_default();
                    let l = Label::styled(
                        &value_text(r.get(k).unwrap_or(&Value::Null), false),
                        if j == 0 { TextStyle::Strong } else { TextStyle::Body },
                    );
                    if c.get("align").and_then(|a| a.as_str()) == Some("end") {
                        l.set_halign(Align::End);
                    }
                    g.add_widget(&l, i as i32 + 1, j as i32);
                }
            }
            any(&g)
        }
        "list" => {
            let v = VBoxLayout::with_spacing(4);
            let items = n
                .get("items")
                .and_then(|r| r.as_array())
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                v.add_widget(&ui::dim(&st(n, "empty").unwrap_or_else(|| "—".into())));
            }
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    v.add_widget(&Separator::new());
                }
                let r = HBoxLayout::new();
                r.set_class("list-row", true);
                if let Some(ic) = st(it, "icon") {
                    r.add_widget(&Icon::new(icon(&ic)));
                }
                let t = VBoxLayout::new();
                let tl = Label::new(&st(it, "title").unwrap_or_default());
                tl.set_class("row-title", true);
                t.add_widget(&tl);
                if let Some(sub) = st(it, "subtitle") {
                    t.add_widget(&ui::dim(&sub));
                }
                r.add_widget(&t);
                if let Some(val) = st(it, "value") {
                    r.add_widget(&Badge::new(&val, Tone::Neutral));
                }
                if let Some(a) = st(it, "action") {
                    let go = Icon::new(StandardIcon::ChevronRight);
                    go.set_class("go", true);
                    r.add_widget(&go);
                    let (ctx, d) = (ctx.clone(), data_of(it));
                    r.on_click(move || (ctx.action)(&a, d.clone()));
                }
                v.add_widget(&r);
            }
            any(&v)
        }
        "chart" => any(&mini_chart(n)),
        "button" => {
            let b = match st(n, "icon") {
                Some(i) => PushButton::with_icon(icon(&i), &st(n, "label").unwrap_or_default()),
                None => PushButton::new(&st(n, "label").unwrap_or_default()),
            };
            b.set_style(match st(n, "style").as_deref() {
                Some("secondary") => ButtonStyle::Standard,
                Some("danger") => ButtonStyle::Destructive,
                Some("text") => ButtonStyle::Flat,
                _ => ButtonStyle::Accent,
            });
            b.set_halign(Align::Start);
            b.set_enabled(n.get("disabled") != Some(&json!(true)));
            let a = st(n, "action").unwrap_or_default();
            let (ctx, d) = (ctx.clone(), data_of(n));
            b.clicked().connect(move |_| (ctx.action)(&a, d.clone()));
            any(&b)
        }
        "field" => field(n, ctx),
        "form" => {
            let v = VBoxLayout::with_spacing(12);
            children(&v);
            let b = PushButton::new(&st(n, "submit").unwrap_or_default());
            b.set_style(ButtonStyle::Accent);
            b.set_halign(Align::Start);
            let a = st(n, "action").unwrap_or_default();
            let ctx2 = ctx.clone();
            b.clicked().connect(move |_| (ctx2.action)(&a, Map::new()));
            v.add_widget(&b);
            any(&v)
        }
        "image" => {
            let src = st(n, "src").unwrap_or_default();
            let h = n.get("height").and_then(|v| v.as_f64()).unwrap_or(160.0) as u32;
            let bytes = (ctx.image)(&src)?;
            let (w, hh, px) = ui::decode(&bytes, h.max(16) * 2)?;
            let iv = ImageView::new();
            iv.set_rgba(w, hh, px);
            iv.set_minimum_size(-1, h as i32);
            iv.set_tool_tip(&st(n, "alt").unwrap_or_default());
            any(&iv)
        }
        "link" => {
            let label = st(n, "label").unwrap_or_default();
            let b = match st(n, "icon") {
                Some(i) => PushButton::with_icon(icon(&i), &label),
                None => PushButton::new(&label),
            };
            b.set_style(ButtonStyle::Flat);
            b.set_halign(Align::Start);
            b.set_foreground(Some(theme::accent_shown()));
            let to = st(n, "to").unwrap_or_default();
            let nav = ctx.navigate.clone();
            b.clicked().connect(move |_| nav(&to));
            any(&b)
        }
        "divider" => any(&Separator::new()),
        "spacer" => {
            let v = VBoxLayout::new();
            let h = match st(n, "size").as_deref() {
                Some("small") => 6,
                Some("large") => 28,
                _ => 14,
            };
            v.set_minimum_size(1, h);
            any(&v)
        }
        "progress" => {
            let v = VBoxLayout::with_spacing(4);
            if let Some(l) = st(n, "label") {
                v.add_widget(&ui::dim(&l));
            }
            let p = ProgressBar::new();
            p.set_range(0.0, 1.0);
            p.set_value(n.get("value").and_then(|x| x.as_f64()).unwrap_or(0.0));
            let t = tone(st(n, "tone").as_deref());
            if t != Tone::Neutral {
                p.set_tone(t);
            }
            v.add_widget(&p);
            any(&v)
        }
        _ => return None,
    })
}

fn field(n: &Value, ctx: &Ctx) -> crate::app::Any {
    let name = st(n, "name").unwrap_or_default();
    let label = st(n, "label").unwrap_or_default();
    let hint = st(n, "hint").unwrap_or_default();
    let change = st(n, "change");
    // Sa valeur : celle déjà tapée dans la vue, sinon celle donnée
    let initial = {
        let mut v = ctx.values.borrow_mut();
        v.entry(name.clone())
            .or_insert_with(|| n.get("value").cloned().unwrap_or(Value::Null))
            .clone()
    };
    let set = {
        let ctx = ctx.clone();
        let name = name.clone();
        Rc::new(move |v: Value, fire: bool| {
            ctx.values.borrow_mut().insert(name.clone(), v);
            if fire {
                if let Some(c) = &change {
                    (ctx.action)(c, Map::new());
                }
            }
        })
    };
    match st(n, "kind").as_deref() {
        Some("switch") => {
            let sw = Switch::new(initial.as_bool().unwrap_or(false));
            let s2 = set.clone();
            sw.toggled().connect(move |on| s2(json!(*on), true));
            any(&ui::setting_row(&label, &hint, &sw))
        }
        Some("select") => {
            let opts: Vec<(String, String)> = n
                .get("options")
                .and_then(|o| o.as_array())
                .map(|a| {
                    a.iter()
                        .map(|o| {
                            (
                                o["value"].as_str().unwrap_or_default().to_string(),
                                o["label"].as_str().unwrap_or_default().to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let labels: Vec<&str> = opts.iter().map(|(_, l)| l.as_str()).collect();
            let cb = ComboBox::new(&labels);
            let cur = initial
                .as_str()
                .map(str::to_string)
                .or_else(|| initial.as_f64().map(|f| f.to_string()));
            cb.set_current_index(
                opts.iter()
                    .position(|(v, _)| Some(v) == cur.as_ref())
                    .or(if opts.is_empty() { None } else { Some(0) }),
            );
            let s2 = set.clone();
            cb.current_index_changed().connect(move |i| {
                if let Some(i) = i {
                    if let Some((v, _)) = opts.get(*i) {
                        s2(json!(v), true);
                    }
                }
            });
            any(&ui::field(&label, &cb, &hint))
        }
        Some("textarea") => {
            let t = TextEdit::new();
            t.set_plain_text(initial.as_str().unwrap_or_default());
            t.set_minimum_size(-1, 90);
            let s2 = set.clone();
            t.text_changed().connect(move |s| s2(json!(s), false));
            any(&ui::field(&label, &t, &hint))
        }
        kind => {
            let e = LineEdit::new();
            e.set_placeholder_text(&st(n, "placeholder").unwrap_or_default());
            e.set_text(match &initial {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                o => o.to_string(),
            });
            let number = kind == Some("number");
            let s2 = set.clone();
            e.text_changed().connect(move |s| {
                let v = if number {
                    s.trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .map(|f| json!(f))
                        .unwrap_or(Value::Null)
                } else {
                    json!(s)
                };
                s2(v, false)
            });
            let s3 = set.clone();
            let e2 = e.clone();
            e.return_pressed().connect(move |_| {
                let s = e2.text();
                let v = if number {
                    s.trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .map(|f| json!(f))
                        .unwrap_or(Value::Null)
                } else {
                    json!(s)
                };
                s3(v, true)
            });
            any(&ui::field(&label, &e, &hint))
        }
    }
}

// ── Courbes ─────────────────────────────────────────────────────────────

/// Une courbe ou des barres, comme celles du client Angular (`plugin-tree.ts`) :
/// valeurs mini et maxi à gauche, premier et dernier instant dessous.
fn mini_chart(n: &Value) -> Canvas {
    let height = n.get("height").and_then(|h| h.as_f64()).unwrap_or(180.0);
    let bar = n.get("kind").and_then(|k| k.as_str()) == Some("bar");
    let temperature = n.get("temperature") == Some(&json!(true));
    let unit = if temperature {
        format::symbol().to_string()
    } else {
        st(n, "unit").unwrap_or_default()
    };
    let series: Vec<(String, Option<String>, Vec<(Value, Option<f64>)>)> = n
        .get("series")
        .and_then(|s| s.as_array())
        .map(|a| {
            a.iter()
                .map(|s| {
                    let pts = s["points"]
                        .as_array()
                        .map(|p| {
                            p.iter()
                                .map(|x| {
                                    (
                                        x["x"].clone(),
                                        x["y"].as_f64().map(|y| {
                                            if temperature {
                                                format::from_celsius(y)
                                            } else {
                                                y
                                            }
                                        }),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (
                        s["name"].as_str().unwrap_or_default().to_string(),
                        s["tone"].as_str().map(str::to_string),
                        pts,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    // L'axe des x : des dates, des nombres, sinon des libellés dans l'ordre
    let all: Vec<&Value> = series
        .iter()
        .flat_map(|s| s.2.iter().map(|p| &p.0))
        .collect();
    let dates = !all.is_empty()
        && all
            .iter()
            .all(|x| x.as_str().and_then(format::parse_str).is_some());
    let numbers = !all.is_empty() && all.iter().all(|x| x.is_number());
    let mut labels: Vec<String> = Vec::new();
    if !dates && !numbers {
        for x in &all {
            let s = x
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| x.to_string());
            if !labels.contains(&s) {
                labels.push(s);
            }
        }
    }
    let x_of = {
        let labels = labels.clone();
        move |x: &Value| -> f64 {
            if dates {
                x.as_str()
                    .and_then(format::parse_str)
                    .map(|d| d.timestamp_millis() as f64)
                    .unwrap_or(0.0)
            } else if numbers {
                x.as_f64().unwrap_or(0.0)
            } else {
                let s = x
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| x.to_string());
                labels.iter().position(|l| *l == s).unwrap_or(0) as f64
            }
        }
    };
    let canvas = Canvas::new();
    canvas.set_minimum_size(200, height as i32);
    canvas.set_hexpand(true);
    canvas.on_draw(move |w, h| {
        let dark = theme::dark();
        let mut d = Drawing::new();
        let ink = chart::subtle(dark);
        let xs: Vec<f64> = series
            .iter()
            .flat_map(|s| s.2.iter().map(|p| x_of(&p.0)))
            .collect();
        let ys: Vec<f64> = series
            .iter()
            .flat_map(|s| s.2.iter().filter_map(|p| p.1))
            .collect();
        if ys.is_empty() {
            d.text(
                w / 2.0,
                h / 2.0,
                "—",
                13.0,
                ink,
                TextAlign::Center,
                TextBaseline::Middle,
            );
            return d;
        }
        let (x0, mut x1) = (
            xs.iter().cloned().fold(f64::MAX, f64::min),
            xs.iter().cloned().fold(f64::MIN, f64::max),
        );
        let (mut y0, mut y1) = (
            ys.iter().cloned().fold(f64::MAX, f64::min),
            ys.iter().cloned().fold(f64::MIN, f64::max),
        );
        if bar {
            y0 = y0.min(0.0);
        }
        if (y1 - y0).abs() < 1e-9 {
            y0 -= 1.0;
            y1 += 1.0;
        }
        if (x1 - x0).abs() < 1e-9 {
            x1 = x0 + 1.0;
        }
        let pad = (y1 - y0) * 0.08;
        let (lo, hi) = (if bar && y0 == 0.0 { y0 } else { y0 - pad }, y1 + pad);
        let legend = series.len() > 1;
        let bottom = 22.0 + if legend { 18.0 } else { 0.0 };
        let plot = Rect::new(4.0, 6.0, w - 8.0, (h - 6.0 - bottom).max(10.0));
        let px = |x: f64| plot.x + (x - x0) / (x1 - x0) * plot.width;
        let py = |y: f64| plot.y + plot.height - (y - lo) / (hi - lo) * plot.height;
        let mut base = Path::new();
        base.move_to(plot.x, plot.y + plot.height)
            .line_to(plot.x + plot.width, plot.y + plot.height);
        d.stroke(base, Stroke::new(1.0, ink.with_alpha(80)));
        let color = |i: usize, t: &Option<String>| match t.as_deref() {
            Some("good") => Color::hex("#2e9d5b"),
            Some("warn") => Color::hex("#d98a00"),
            Some("bad") => Color::hex("#c0392b"),
            Some("info") => theme::accent_shown(),
            _ => chart::series_color(i, dark),
        };
        if bar {
            let mut slots: Vec<f64> = xs.clone();
            slots.sort_by(|a, b| a.partial_cmp(b).unwrap());
            slots.dedup();
            let n_slots = slots.len().max(1) as f64;
            let width = plot.width / n_slots / series.len().max(1) as f64 * 0.8;
            for (i, (_, t, pts)) in series.iter().enumerate() {
                for (x, y) in pts {
                    let Some(y) = y else { continue };
                    let slot = slots.iter().position(|s| *s == x_of(x)).unwrap_or(0) as f64;
                    let left = plot.x
                        + slot / n_slots * plot.width
                        + plot.width / n_slots * 0.1
                        + i as f64 * width;
                    let (top, bottom) = (py(y.max(0.0)), py(y.min(0.0)));
                    d.rect(
                        Rect::new(left, top, width.max(1.0), (bottom - top).max(1.0)),
                        color(i, t),
                    );
                }
            }
        } else {
            for (i, (_, t, pts)) in series.iter().enumerate() {
                let mut sorted: Vec<(f64, Option<f64>)> =
                    pts.iter().map(|(x, y)| (x_of(x), *y)).collect();
                sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let line = Path::polyline(
                    sorted
                        .iter()
                        .map(|(x, y)| y.map(|y| nativeui::Point::new(px(*x), py(y)))),
                );
                d.stroke(line, Stroke::new(2.0, color(i, t)));
            }
        }
        let fy = |y: f64| {
            let s = if y.fract().abs() < 1e-9 {
                format::num(y, 0)
            } else {
                format::num(y, 1)
            };
            if unit.is_empty() {
                s
            } else {
                format!("{s} {unit}")
            }
        };
        d.text(
            plot.x + 2.0,
            plot.y,
            fy(y1),
            11.0,
            ink,
            TextAlign::Start,
            TextBaseline::Top,
        );
        d.text(
            plot.x + 2.0,
            plot.y + plot.height - 2.0,
            fy(if bar && y0 == 0.0 { 0.0 } else { y0 }),
            11.0,
            ink,
            TextAlign::Start,
            TextBaseline::Bottom,
        );
        let fx = |x: f64| -> String {
            if dates {
                let dt = chrono::Local.timestamp_millis_opt(x as i64).single();
                match dt {
                    Some(dt) if x1 - x0 > 2.0 * 86_400_000.0 => format::ddmm(dt),
                    Some(dt) => format::hhmm(dt),
                    None => String::new(),
                }
            } else if numbers {
                format::num(x, 0)
            } else {
                labels.get(x as usize).cloned().unwrap_or_default()
            }
        };
        let ay = plot.y + plot.height + 6.0;
        d.text(
            plot.x,
            ay,
            fx(x0),
            11.0,
            ink,
            TextAlign::Start,
            TextBaseline::Top,
        );
        d.text(
            plot.x + plot.width,
            ay,
            fx(x1),
            11.0,
            ink,
            TextAlign::End,
            TextBaseline::Top,
        );
        if legend {
            let mut lx = plot.x;
            let ly = h - 9.0;
            for (i, (name, t, _)) in series.iter().enumerate() {
                d.rect(Rect::new(lx, ly - 4.0, 9.0, 9.0), color(i, t));
                d.text(
                    lx + 14.0,
                    ly,
                    name.as_str(),
                    11.0,
                    ink,
                    TextAlign::Start,
                    TextBaseline::Middle,
                );
                lx += 24.0 + name.chars().count() as f64 * 6.5;
            }
        }
        d
    });
    canvas
}

use chrono::TimeZone;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_rules_as_the_angular_client() {
        let t = check(&json!([{ "type": "card", "title": "A", "extra": 1, "children": [{ "type": "stat", "label": "Dehors", "value": 4.5, "temperature": true }] }])).unwrap();
        assert_eq!(t[0]["children"][0]["value"], json!(4.5));
        assert!(t[0].get("extra").is_none());
        assert!(check(&json!({ "type": "script" })).is_err());
        assert!(check(&json!({ "type": "button", "label": "x", "action": "a b" })).is_err());
        assert!(check(&json!({ "type": "image", "src": "../x.png", "alt": "x" })).is_err());
        assert!(check(&json!({ "type": "link", "label": "x", "to": "https://evil.example" })).is_err());
        assert!(check(&json!({ "type": "link", "label": "x", "to": "/app/room/12" })).is_ok());
        let deep = (0..20).fold(json!({ "type": "text", "text": "x" }), |acc, _| json!({ "type": "column", "children": [acc] }));
        assert!(check(&deep).is_err());
    }
}
