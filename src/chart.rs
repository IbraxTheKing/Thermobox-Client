//! Courbes dessinées avec l'API 2D du système (Direct2D, cairo, Core
//! Graphics) — l'équivalent de `ui/chart.ts` (uPlot) et des petites courbes
//! des cartes de salles (`core/curves.ts`).

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{Local, TimeZone};
use nativeui::prelude::*;

use crate::api::models::Point as ApiPoint;
use crate::format;
use crate::i18n::tr;
use crate::theme;

/// Un point (instant en ms, valeur en °C).
pub type Pt = (i64, f64);

pub fn points_of(list: &[ApiPoint]) -> Vec<Pt> {
    list.iter()
        .filter_map(|p| {
            let v = p.value?;
            let d = format::parse_str(p.date.as_deref()?)?;
            Some((d.timestamp_millis(), v))
        })
        .collect()
}

#[derive(Clone)]
pub struct Series {
    pub name: String,
    pub color: Color,
    pub points: Vec<Pt>,
    pub width: f64,
    pub dashed: bool,
    /// Consigne : en escalier.
    pub step: bool,
    pub area: bool,
}

impl Series {
    pub fn line(name: &str, color: Color, points: Vec<Pt>) -> Self {
        Self { name: name.into(), color, points, width: 2.0, dashed: false, step: false, area: false }
    }
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }
}

struct State {
    series: Vec<Series>,
    hover: Option<f64>,
    range: Option<(i64, i64)>,
    empty: String,
    plot: Rect,
    scale: Option<Scale>,
    /// Unité des valeurs (`None` : températures en °C, affichées dans l'unité choisie).
    unit: Option<String>,
    y_min: Option<f64>,
}

#[derive(Clone, Copy)]
struct Scale {
    x0: i64,
    x1: i64,
    y0: f64,
    y1: f64,
    plot: Rect,
}

impl Scale {
    fn x(&self, t: i64) -> f64 {
        self.plot.x + (t - self.x0) as f64 / ((self.x1 - self.x0).max(1)) as f64 * self.plot.width
    }
    fn y(&self, v: f64) -> f64 {
        self.plot.y + self.plot.height - (v - self.y0) / (self.y1 - self.y0).max(1e-9) * self.plot.height
    }
    fn t(&self, x: f64) -> i64 {
        self.x0 + ((x - self.plot.x) / self.plot.width.max(1.0) * (self.x1 - self.x0) as f64) as i64
    }
}

/// Graphique de courbes avec axes, grille et bulle au survol.
#[derive(Clone)]
pub struct LineChart {
    pub canvas: Canvas,
    state: Rc<RefCell<State>>,
}

impl LineChart {
    pub fn new(height: i32) -> Self {
        let canvas = Canvas::new();
        canvas.set_cursor(CursorShape::Default);
        canvas.set_minimum_size(200, height);
        canvas.set_hexpand(true);
        let state = Rc::new(RefCell::new(State {
            series: Vec::new(),
            hover: None,
            range: None,
            empty: tr("Pas de mesure sur cette période."),
            plot: Rect::default(),
            scale: None,
            unit: None,
            y_min: None,
        }));
        let st = state.clone();
        canvas.on_draw(move |w, h| draw(&mut st.borrow_mut(), w, h));
        let (st, cv) = (state.clone(), canvas.clone());
        canvas.pointer().connect(move |e| {
            let mut s = st.borrow_mut();
            let before = s.hover;
            s.hover = match e.phase {
                PointerPhase::Leave | PointerPhase::Cancel => None,
                _ if s.plot.contains(nativeui::Point::new(e.x as f64, (e.y as f64).max(s.plot.y))) => Some(e.x as f64),
                _ => None,
            };
            let changed = before != s.hover;
            drop(s);
            if changed {
                cv.update();
            }
        });
        Self { canvas, state }
    }

    pub fn set_series(&self, series: Vec<Series>) {
        self.state.borrow_mut().series = series;
        self.canvas.update();
    }

    /// Période affichée (ms), même sans mesure au début ou à la fin.
    pub fn set_range(&self, r: Option<(i64, i64)>) {
        self.state.borrow_mut().range = r;
        self.canvas.update();
    }

    /// Valeurs d'une autre grandeur que la température (%, Mo, ms…).
    pub fn set_unit(&self, unit: &str, y_min: Option<f64>) {
        let mut s = self.state.borrow_mut();
        s.unit = Some(unit.to_string());
        s.y_min = y_min;
    }

    pub fn set_empty_text(&self, t: &str) {
        self.state.borrow_mut().empty = t.into();
    }

    pub fn redraw(&self) {
        self.canvas.update();
    }
}

impl Widget for LineChart {
    fn widget_id(&self) -> WidgetId {
        self.canvas.widget_id()
    }
}

pub fn ink(dark: bool) -> Color {
    if dark {
        Color::hex("#e6e6e6")
    } else {
        Color::hex("#1f1f1f")
    }
}

pub fn subtle(dark: bool) -> Color {
    ink(dark).with_alpha(if dark { 140 } else { 150 })
}

fn grid(dark: bool) -> Color {
    ink(dark).with_alpha(if dark { 30 } else { 26 })
}

/// Pas « rond » pour environ `n` graduations.
fn nice_step(span: f64, n: f64) -> f64 {
    let raw = span / n;
    let p = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if raw <= m * p {
            return m * p;
        }
    }
    10.0 * p
}

fn draw(s: &mut State, w: f64, h: f64) -> Drawing {
    let dark = theme::dark();
    let mut d = Drawing::new();
    let all: Vec<Pt> = s.series.iter().flat_map(|x| x.points.iter().copied()).collect();
    if all.is_empty() || w < 40.0 || h < 40.0 {
        s.scale = None;
        d.text(w / 2.0, h / 2.0, s.empty.as_str(), 13.0, subtle(dark), TextAlign::Center, TextBaseline::Middle);
        return d;
    }
    let (mut x0, mut x1) = s.range.unwrap_or((i64::MAX, i64::MIN));
    if s.range.is_none() {
        for (t, _) in &all {
            x0 = x0.min(*t);
            x1 = x1.max(*t);
        }
    }
    if x1 <= x0 {
        x1 = x0 + 3_600_000;
    }
    let generic = s.unit.is_some();
    let unit = s.unit.clone().unwrap_or_default();
    let conv = |v: f64| if generic { v } else { format::from_celsius(v) };
    let show = |v: f64| -> String {
        if generic {
            format!("{} {}", format::num(v, if v.abs() < 10.0 { 1 } else { 0 }), unit).trim().to_string()
        } else {
            format::with_symbol(Some(v))
        }
    };
    let (mut y0, mut y1) = (f64::MAX, f64::MIN);
    for (_, v) in &all {
        y0 = y0.min(conv(*v));
        y1 = y1.max(conv(*v));
    }
    let pad = ((y1 - y0) * 0.12).max(if generic { (y1.abs() * 0.1).max(1.0) } else { 0.6 });
    y0 -= pad;
    y1 += pad;
    if let Some(m) = s.y_min {
        y0 = y0.max(m);
    }
    let step = nice_step(y1 - y0, (h / 48.0).clamp(3.0, 7.0));
    y0 = (y0 / step).floor() * step;
    y1 = (y1 / step).ceil() * step;

    let plot = Rect::new(48.0, 10.0, (w - 60.0).max(10.0), (h - 36.0).max(10.0));
    s.plot = plot;
    let sc = Scale { x0, x1, y0, y1, plot };
    s.scale = Some(sc);

    // Grille horizontale et graduations
    let mut v = y0;
    while v <= y1 + 1e-9 {
        let y = sc.y(v);
        let mut p = Path::new();
        p.move_to(plot.x, y).line_to(plot.x + plot.width, y);
        d.stroke(p, Stroke::new(1.0, grid(dark)));
        let digits = if step < 1.0 { 1 } else { 0 };
        let label = if generic { format!("{}{}", format::num(v, digits), if unit.chars().count() <= 2 { unit.as_str() } else { "" }) } else { format!("{}°", format::num(v, digits)) };
        d.text(plot.x - 8.0, y, label, 11.0, subtle(dark), TextAlign::End, TextBaseline::Middle);
        v += step;
    }
    // Graduations du temps
    let span = (x1 - x0) as f64;
    let hour = 3_600_000.0;
    let candidates = [10_000.0, 30_000.0, 60_000.0, 300_000.0, 600_000.0, 900_000.0, 1_800_000.0, hour, 2.0 * hour, 3.0 * hour, 6.0 * hour, 12.0 * hour, 24.0 * hour, 48.0 * hour, 168.0 * hour, 336.0 * hour];
    let want = (plot.width / 90.0).max(2.0);
    let tstep = candidates.iter().copied().find(|c| span / c <= want).unwrap_or(720.0 * hour) as i64;
    let offset = Local.timestamp_millis_opt(x0).single().map(|d| d.offset().local_minus_utc() as i64 * 1000).unwrap_or(0);
    let mut t = ((x0 + offset) / tstep + 1) * tstep - offset;
    while t < x1 {
        let x = sc.x(t);
        let mut p = Path::new();
        p.move_to(x, plot.y).line_to(x, plot.y + plot.height);
        d.stroke(p, Stroke::new(1.0, grid(dark).with_alpha(14)));
        let dt = Local.timestamp_millis_opt(t).single();
        let text = match dt {
            Some(dt) if tstep < 60_000 => dt.format("%H:%M:%S").to_string(),
            Some(dt) if tstep < 24 * 3_600_000 => format::hhmm(dt),
            Some(dt) => format::ddmm(dt),
            None => String::new(),
        };
        d.text(x, plot.y + plot.height + 8.0, text, 11.0, subtle(dark), TextAlign::Center, TextBaseline::Top);
        t += tstep;
    }

    d.push_clip(Rect::new(plot.x - 2.0, plot.y - 4.0, plot.width + 4.0, plot.height + 8.0));
    for se in &s.series {
        if se.points.is_empty() {
            continue;
        }
        let pts = path_points(se, &sc, conv);
        if se.area {
            let mut a = Path::polyline(pts.iter().copied());
            if let (Some(first), Some(last)) = (pts.iter().flatten().next(), pts.iter().flatten().last()) {
                a.line_to(last.x, plot.y + plot.height).line_to(first.x, plot.y + plot.height).close();
                d.fill_paint(
                    a,
                    Paint::Linear {
                        from: nativeui::Point::new(0.0, plot.y),
                        to: nativeui::Point::new(0.0, plot.y + plot.height),
                        stops: vec![(0.0, se.color.with_alpha(70)), (1.0, se.color.with_alpha(0))],
                    },
                );
            }
        }
        let mut st = Stroke::new(se.width, se.color);
        if se.dashed {
            st = st.dashed(&[6.0, 4.0]);
        }
        d.stroke(Path::polyline(pts), st);
    }
    d.pop_clip();

    // Survol : ligne verticale, points et bulle
    if let Some(hx) = s.hover {
        let t = sc.t(hx);
        let mut rows: Vec<(Color, String)> = Vec::new();
        let mut p = Path::new();
        p.move_to(hx, plot.y).line_to(hx, plot.y + plot.height);
        d.stroke(p, Stroke::new(1.0, subtle(dark)));
        for se in &s.series {
            if let Some((pt, v)) = nearest(&se.points, t, se.step) {
                if (pt - t).abs() as f64 > span / 20.0 && !se.step {
                    continue;
                }
                let y = sc.y(conv(v));
                let x = if se.step { hx } else { sc.x(pt) };
                d.fill(Path::circle(x, y, 4.0), se.color);
                d.stroke(Path::circle(x, y, 4.0), Stroke::new(1.5, if dark { Color::hex("#202020") } else { Color::hex("#ffffff") }));
                rows.push((se.color, format!("{}  {}", se.name, show(v))));
            }
        }
        if !rows.is_empty() {
            let when = Local.timestamp_millis_opt(t).single().map(|d| format::ddmm_hhmm(Some(d))).unwrap_or_default();
            let bw = 30.0 + rows.iter().map(|(_, r)| r.chars().count()).max().unwrap_or(10).max(when.chars().count()) as f64 * 6.6;
            let bh = 26.0 + rows.len() as f64 * 18.0;
            let mut bx = hx + 12.0;
            if bx + bw > w - 4.0 {
                bx = (hx - 12.0 - bw).max(4.0);
            }
            let by = plot.y + 6.0;
            let bg = if dark { Color::hex("#2b2b2b") } else { Color::hex("#ffffff") };
            d.fill_and_stroke(Path::rounded_rect(Rect::new(bx, by, bw, bh), 8.0), bg.with_alpha(240), Stroke::new(1.0, grid(dark)));
            d.text_weighted(bx + 10.0, by + 8.0, when, 11.0, FontWeight::Semibold, subtle(dark), TextAlign::Start, TextBaseline::Top);
            for (i, (c, r)) in rows.into_iter().enumerate() {
                let y = by + 26.0 + i as f64 * 18.0;
                d.fill(Path::circle(bx + 14.0, y + 6.0, 4.0), c);
                d.text(bx + 24.0, y, r, 12.0, ink(dark), TextAlign::Start, TextBaseline::Top);
            }
        }
    }
    d
}

fn nearest(points: &[Pt], t: i64, step: bool) -> Option<Pt> {
    if points.is_empty() {
        return None;
    }
    if step {
        // La valeur en vigueur à l'instant t
        return points.iter().rev().find(|(pt, _)| *pt <= t).copied().or(None);
    }
    let i = points.partition_point(|(pt, _)| *pt < t);
    let a = i.checked_sub(1).and_then(|j| points.get(j));
    let b = points.get(i);
    match (a, b) {
        (Some(a), Some(b)) => Some(if (t - a.0).abs() <= (b.0 - t).abs() { *a } else { *b }),
        (Some(a), None) => Some(*a),
        (None, Some(b)) => Some(*b),
        _ => None,
    }
}

/// Points du tracé ; un trou (`None`) là où les mesures s'interrompent.
fn path_points(se: &Series, sc: &Scale, conv: impl Fn(f64) -> f64) -> Vec<Option<nativeui::Point>> {
    let mut out: Vec<Option<nativeui::Point>> = Vec::with_capacity(se.points.len() * if se.step { 2 } else { 1 } + 1);
    let gaps: Vec<i64> = se.points.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let mut sorted = gaps.clone();
    sorted.sort_unstable();
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0);
    let limit = (median * 6).max(30 * 60_000);
    for (i, (t, v)) in se.points.iter().enumerate() {
        let p = nativeui::Point::new(sc.x(*t), sc.y(conv(*v)));
        if se.step {
            if let Some(Some(prev)) = out.last().copied() {
                out.push(Some(nativeui::Point::new(p.x, prev.y)));
            }
            out.push(Some(p));
        } else {
            if i > 0 && gaps[i - 1] > limit {
                out.push(None);
            }
            out.push(Some(p));
        }
    }
    if se.step {
        if let Some(Some(last)) = out.last().copied() {
            out.push(Some(nativeui::Point::new(sc.x(sc.x1), last.y)));
        }
    }
    out
}

// ── Petites courbes des cartes ──────────────────────────────────────────

/// Courbe d'une carte de salle sur `(w, h)`, adoucie ; aire sous la courbe
/// en dégradé si `area`.
pub fn sparkline(d: &mut Drawing, r: Rect, points: &[Pt], color: Color, area: bool, width: f64) {
    if points.len() < 2 {
        return;
    }
    let (t0, t1) = (points[0].0, points[points.len() - 1].0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for (_, v) in points {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    let span = (hi - lo).max(1.0);
    let mid = (hi + lo) / 2.0;
    let (lo, hi) = (mid - span / 2.0, mid + span / 2.0);
    let pts: Vec<nativeui::Point> = points
        .iter()
        .map(|(t, v)| {
            nativeui::Point::new(
                r.x + (t - t0) as f64 / (t1 - t0).max(1) as f64 * r.width,
                r.y + r.height - (v - lo) / (hi - lo) * r.height * 0.8 - r.height * 0.1,
            )
        })
        .collect();
    let line = Path::smooth(&pts);
    if area {
        let mut a = Path::smooth(&pts);
        a.line_to(r.x + r.width, r.y + r.height).line_to(r.x, r.y + r.height).close();
        d.fill_paint(
            a,
            Paint::Linear {
                from: nativeui::Point::new(0.0, r.y),
                to: nativeui::Point::new(0.0, r.y + r.height),
                stops: vec![(0.0, color.with_alpha(90)), (1.0, color.with_alpha(0))],
            },
        );
    }
    d.stroke(line, Stroke::new(width, color));
}

/// Réduit une série à `n` points (moyennes par tranche) pour une carte.
pub fn thin(points: &[Pt], n: usize) -> Vec<Pt> {
    if points.len() <= n {
        return points.to_vec();
    }
    let chunk = points.len() as f64 / n as f64;
    (0..n)
        .filter_map(|i| {
            let a = (i as f64 * chunk) as usize;
            let b = (((i + 1) as f64 * chunk) as usize).min(points.len());
            let s = &points[a..b];
            if s.is_empty() {
                return None;
            }
            let t = s.iter().map(|p| p.0).sum::<i64>() / s.len() as i64;
            let v = s.iter().map(|p| p.1).sum::<f64>() / s.len() as f64;
            Some((t, v))
        })
        .collect()
}

/// Minimum, maximum, moyenne d'une courbe.
pub struct Stats {
    pub min: f64,
    pub max: f64,
    pub average: f64,
}

pub fn stats(points: &[Pt]) -> Option<Stats> {
    if points.is_empty() {
        return None;
    }
    let min = points.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let max = points.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    // Moyenne pondérée par le temps (les mesures ne sont pas régulières).
    let mut sum = 0.0;
    let mut weight = 0.0;
    for w in points.windows(2) {
        let dt = (w[1].0 - w[0].0) as f64;
        sum += (w[0].1 + w[1].1) / 2.0 * dt;
        weight += dt;
    }
    let average = if weight > 0.0 { sum / weight } else { points[0].1 };
    Some(Stats { min, max, average })
}

/// Part du temps passée à moins de 0,5 °C de la consigne.
pub fn in_target(points: &[Pt], setpoint: Option<f64>) -> Option<f64> {
    let sp = setpoint?;
    if points.len() < 2 {
        return None;
    }
    let mut ok = 0.0;
    let mut all = 0.0;
    for w in points.windows(2) {
        let dt = (w[1].0 - w[0].0) as f64;
        all += dt;
        if (w[0].1 - sp).abs() <= crate::colors::TARGET_THRESHOLD {
            ok += dt;
        }
    }
    (all > 0.0).then(|| ok / all)
}

/// Variation sur la dernière heure.
pub fn variation(points: &[Pt]) -> Option<f64> {
    let last = points.last()?;
    let from = last.0 - 3_600_000;
    let first = points.iter().find(|p| p.0 >= from)?;
    if first.0 == last.0 {
        return None;
    }
    Some(last.1 - first.1)
}

// ── Couleurs des séries (`styles/tokens.css`) ───────────────────────────

pub fn series_color(i: usize, dark: bool) -> Color {
    const LIGHT: [&str; 8] = ["#2f6b58", "#c27a2c", "#3d6cb4", "#8a5bb0", "#b0473a", "#2e8ca0", "#8c7a2a", "#6b7570"];
    const DARK: [&str; 8] = ["#8fcdb2", "#e8a86a", "#8fb2e6", "#c9a6e6", "#f2a092", "#7fcbd8", "#d9c77a", "#a8b2ad"];
    Color::hex(if dark { DARK[i % 8] } else { LIGHT[i % 8] })
}

pub fn average_color(dark: bool) -> Color {
    Color::hex(if dark { "#e4ebe7" } else { "#23302b" })
}

pub fn setpoint_color(dark: bool) -> Color {
    Color::hex(if dark { "#c3b5ec" } else { "#6b5a9a" })
}

/// Série de consigne (en escalier, pointillés).
pub fn setpoint_series(points: Vec<Pt>, dark: bool) -> Series {
    Series {
        name: crate::i18n::tr("Consigne"),
        color: setpoint_color(dark),
        points,
        width: 1.5,
        dashed: true,
        step: true,
        area: false,
    }
}
