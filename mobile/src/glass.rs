//! Les écrans d'iPhone et d'iPad : les photos des salles, et du verre posé
//! dessus (Liquid Glass depuis iOS 26, flou du système avant).
//!
//! Seules les commandes et la grande tuile ont du vrai verre ; les étiquettes
//! des petites tuiles sont dessinées, en couleur translucide. Un effet par
//! tuile coûterait trop pour des centaines de salles.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::app::{app, own};
use crate::chart::{self, Pt};
use crate::colors::RoomState;
use crate::i18n::tr1;
use crate::model::RoomSummary;
use crate::{format, look, theme, ui};

pub const RADIUS: i32 = 26;
/// Hauteur de l'en-tête d'une salle sur un téléphone.
const HERO: i32 = 540;
const DISC: i32 = 248;

fn hex(light: &str, dark: &str) -> Color {
    Color::hex(if theme::dark() { dark } else { light })
}

/// Texte posé sur le verre.
fn ink() -> Color {
    hex("#17221C", "#F2F7F4")
}

fn dim() -> Color {
    hex("#3C4A42", "#C9D4CD")
}

/// Teinte qui garde le texte lisible, quelle que soit la photo dessous.
fn veil() -> Color {
    if theme::dark() { Color::hex("#101613").with_alpha(184) } else { Color::hex("#FFFFFF").with_alpha(204) }
}

/// Une surface de verre.
pub fn surface(radius: i32) -> Card {
    let c = Card::new();
    c.set_padding(0);
    c.set_corner_radius(radius);
    c.set_background(Some(if theme::dark() { Color::hex("#101613").with_alpha(110) } else { Color::hex("#FFFFFF").with_alpha(120) }));
    c.set_material(Material::Glass);
    c
}

/// Photo d'une salle, qui remplit `holder` dès qu'elle est là.
pub fn photo(holder: &VBoxLayout, id: i64, version: i64, w: i32, h: i32, radius: i32) {
    let (holder, scale) = (holder.clone(), 1.5);
    let px = |v: i32| (v as f64 * scale) as u32;
    ui::room_photo(id, version, px(w), px(h), move |img| {
        if !nativeui_core::Context::current().exists(holder.widget_id()) {
            return;
        }
        let i = ImageView::new();
        i.set_rgba(img.0, img.1, img.2.clone());
        i.add_native_class("cover");
        i.set_corner_radius(radius);
        i.set_hexpand(true);
        i.set_vexpand(true);
        i.set_accessible_hidden(true);
        holder.clear();
        holder.add_widget(&i);
    });
}

/// Le dessin d'une tuile (`canvas`) sur sa photo.
pub fn tile(r: &RoomSummary, canvas: &Canvas, w: i32, h: i32, wide: bool) -> Overlay {
    let o = Overlay::new();
    let back = VBoxLayout::new();
    back.set_hexpand(true);
    back.set_vexpand(true);
    // En attendant la photo
    back.set_background(Some(look::room(r).background));
    back.set_corner_radius(RADIUS);
    o.add_widget(&back);
    if let Some(v) = r.room.image {
        photo(&back, r.room.id, v, w, h, RADIUS);
    }
    if wide {
        let bar = surface(20);
        bar.set_minimum_size(0, 76);
        bar.set_valign(Align::End);
        bar.set_margins(Margins::all(10));
        o.add_widget(&bar);
    }
    o.add_widget(canvas);
    o
}

/// Étiquettes d'une tuile avec photo : température en haut, nom et état en
/// bas ; tout sur la barre de verre pour la grande.
pub fn draw_tile(r: &RoomSummary, trend: Option<&[Pt]>, w: f64, h: f64, wide: bool) -> Drawing {
    let mut d = Drawing::new();
    let name = r.room.name();
    let temp = format!("{}°", format::t(r.room.temperature));
    let state = format!("{}{}", look::sign(r.state), look::label(r.state));
    let detail = look::state(r.state).detail;
    if wide {
        let (x, y) = (28.0, h - 48.0);
        d.push_clip(Rect::new(0.0, 0.0, w * 0.58, h));
        d.text_weighted(x, y - 11.0, name, 17.0, FontWeight::Semibold, ink(), TextAlign::Start, TextBaseline::Middle);
        let line = match r.room.setpoint_value() {
            Some(s) => format!("{state}, {}°", format::t(Some(s))),
            None => state,
        };
        d.text_weighted(x, y + 12.0, line, 13.0, FontWeight::Regular, detail, TextAlign::Start, TextBaseline::Middle);
        d.pop_clip();
        d.text_weighted(w - 28.0, y, temp, 40.0, FontWeight::Bold, ink(), TextAlign::End, TextBaseline::Middle);
        // La place d'une courbe entre les deux : un iPad
        if let Some(t) = trend.filter(|_| w > 560.0) {
            chart::sparkline(&mut d, Rect::new(w * 0.58, y - 20.0, w * 0.42 - 170.0, 40.0), t, detail, false, 3.0);
        }
        return d;
    }
    let pad = 8.0;
    let small = w < 140.0;
    let size = if small { 17.0 } else { 23.0 };
    let pill = temp.chars().count() as f64 * size * 0.56 + 22.0;
    let tall = size + 15.0;
    d.fill(Path::rounded_rect(Rect::new(pad, pad, pill, tall), tall / 2.0), veil());
    d.text_weighted(pad + pill / 2.0, pad + tall / 2.0, temp, size, FontWeight::Bold, ink(), TextAlign::Center, TextBaseline::Middle);
    let strip = if small { 34.0 } else { 50.0 };
    let y = h - pad - strip;
    d.fill(Path::rounded_rect(Rect::new(pad, y, w - 2.0 * pad, strip), 18.0), veil());
    d.push_clip(Rect::new(0.0, 0.0, w - pad - 10.0, h));
    if small {
        d.text_weighted(pad + 10.0, y + strip / 2.0, name, 12.0, FontWeight::Semibold, ink(), TextAlign::Start, TextBaseline::Middle);
    } else {
        d.text_weighted(pad + 13.0, y + 17.0, name, 14.5, FontWeight::Semibold, ink(), TextAlign::Start, TextBaseline::Middle);
        d.text_weighted(pad + 13.0, y + 35.0, state, 12.0, FontWeight::Regular, detail, TextAlign::Start, TextBaseline::Middle);
    }
    d.pop_clip();
    d
}

// ── Une salle ───────────────────────────────────────────────────────────

/// Page d'une salle : la photo jusqu'aux bords de l'écran, les commandes en
/// verre dessus, le reste en dessous ; à côté sur un iPad large.
pub struct RoomLayout {
    pub root: HBoxLayout,
    /// La photo.
    pub back: VBoxLayout,
    /// Nom, cadran, commandes.
    pub front: VBoxLayout,
    pub body: VBoxLayout,
}

fn side_by_side() -> bool {
    app().info.metrics().width >= 840.0
}

pub fn room_layout() -> RoomLayout {
    let root = HBoxLayout::with_spacing(0);
    let hero = Overlay::new();
    let back = VBoxLayout::new();
    back.set_hexpand(true);
    back.set_vexpand(true);
    let front = VBoxLayout::with_spacing(14);
    front.set_alignment(Align::Center, Align::End);
    front.set_maximum_width(420);
    hero.add_widget(&back);
    hero.add_widget(&front);
    let side = VBoxLayout::new();
    let scroll = ScrollArea::new();
    scroll.add_native_class("edge-to-edge");
    scroll.add_native_class("bleed-top");
    let column = VBoxLayout::with_spacing(0);
    let top = VBoxLayout::new();
    let body = VBoxLayout::with_spacing(12);
    body.set_maximum_width(720);
    column.add_widget(&top);
    column.add_widget(&body);
    scroll.set_widget(&column);
    scroll.set_hexpand(true);
    scroll.set_vexpand(true);
    root.add_widget(&side);
    root.add_widget(&scroll);

    let at_side = Cell::new(None);
    let (h, f, b) = (hero.clone(), front.clone(), body.clone());
    let place = move || {
        let m = app().info.metrics();
        let wide = side_by_side();
        let bottom = if wide { m.safe_area.bottom.ceil() as i32 + 24 } else { 20 };
        let top_inset = m.safe_area.top.ceil() as i32;
        f.set_margins(Margins { left: 16, top: top_inset + 8, right: 16, bottom });
        b.set_margins(Margins { left: 16, top: if wide { top_inset + 8 } else { 16 }, right: 16, bottom: 24 });
        f.set_alignment(Align::Center, if wide { Align::Center } else { Align::End });
        h.set_minimum_size(if wide { (m.width * 0.42) as i32 } else { 0 }, if wide { 0 } else { HERO });
        if at_side.replace(Some(wide)) == Some(wide) {
            return;
        }
        match at_side.get() {
            Some(true) => {
                top.remove_widget(&h);
                side.add_widget(&h);
            }
            _ => {
                side.remove_widget(&h);
                top.add_widget(&h);
            }
        }
        h.set_vexpand(wide);
        side.set_visible(wide);
        top.set_visible(!wide);
    };
    place();
    own(&root, app().info.changed().connect(move |_| place()));
    RoomLayout { root, back, front, body }
}

/// Fond de la page : la photo, sinon la couleur de l'état de la salle.
pub fn backdrop(back: &VBoxLayout, id: i64, version: Option<i64>, state: RoomState) {
    back.set_background(Some(look::state(state).background));
    match version {
        Some(v) => {
            let m = app().info.metrics();
            let (w, h) = if side_by_side() { ((m.width * 0.42) as i32, m.height as i32) } else { (m.width as i32, HERO) };
            photo(back, id, v, w.max(200), h.max(200), 0);
        }
        None => back.clear(),
    }
}

/// Nom et chemin, sur une capsule.
pub fn title(name: &str, path: &str) -> Card {
    let c = surface(24);
    c.set_padding_margins(Margins { left: 22, top: 9, right: 22, bottom: 10 });
    c.set_halign(Align::Center);
    let v = VBoxLayout::with_spacing(0);
    let n = Label::styled(name, TextStyle::Heading);
    n.set_foreground(Some(ink()));
    n.set_halign(Align::Center);
    n.set_accessible_role(nativeui::AccessibleRole::Heading(1));
    v.add_widget(&n);
    let p = Label::styled(path, TextStyle::Caption);
    p.set_foreground(Some(dim()));
    p.set_halign(Align::Center);
    v.add_widget(&p);
    c.set_layout(&v);
    c
}

/// Le cadran sur son disque.
pub fn disc(canvas: &Canvas) -> Card {
    let c = surface(DISC / 2);
    c.set_halign(Align::Center);
    canvas.set_minimum_size(DISC, DISC);
    let v = VBoxLayout::new();
    v.add_widget(canvas);
    c.set_layout(&v);
    c
}

/// Arc de 270° lisse, un bouton blanc sur la consigne, la mesure au milieu.
pub fn draw_dial(w: f64, h: f64, temp: Option<f64>, setpoint: Option<f64>, state: RoomState, lo: f64, hi: f64) -> Drawing {
    use std::f64::consts::PI;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let r = w.min(h) / 2.0 - 24.0;
    let (from, sweep) = (0.75 * PI, 1.5 * PI);
    let part = |v: f64| ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
    let at = |v: f64, r: f64| {
        let a = from + sweep * part(v);
        (cx + r * a.cos(), cy + r * a.sin())
    };
    let accent = theme::accent_shown();
    let detail = look::state(state).detail;
    let mut d = Drawing::new();
    let mut round = |start: f64, len: f64, c: Color| {
        let mut p = Path::new();
        p.arc(cx, cy, r, start, len);
        d.stroke(p, Stroke::new(12.0, c));
        for a in [start, start + len] {
            d.fill(Path::circle(cx + r * a.cos(), cy + r * a.sin(), 6.0), c);
        }
    };
    // Les bouts ronds d'une piste translucide se verraient : piste opaque.
    round(from, sweep, hex("#D3DDD6", "#34403A"));
    if let Some(s) = setpoint {
        round(from, sweep * part(s), accent);
    }
    if let Some(t) = temp {
        let (x, y) = at(t, r);
        d.fill(Path::circle(x, y, 5.0), detail);
    }
    if let Some(s) = setpoint {
        let (x, y) = at(s, r);
        d.fill(Path::circle(x, y, 13.0), accent);
        d.fill(Path::circle(x, y, 10.0), Color::hex("#FFFFFF"));
    }
    d.text_weighted(cx, cy - r * 0.44, format!("{}{}", look::sign(state), look::label(state)), 14.0, FontWeight::Semibold, detail, TextAlign::Center, TextBaseline::Middle);
    d.text_weighted(cx, cy, format!("{}°", format::t(temp)), 56.0, FontWeight::Bold, ink(), TextAlign::Center, TextBaseline::Middle);
    let under = match setpoint {
        Some(s) => tr1("consigne {0}°", format::t(Some(s))),
        None => crate::i18n::tr("sans consigne"),
    };
    d.text_weighted(cx, cy + r * 0.46, under, 15.0, FontWeight::Regular, dim(), TextAlign::Center, TextBaseline::Middle);
    d
}

/// « Régler sur… » : du verre dessous, pour rester lisible sur une photo tant
/// qu'il n'y a rien à envoyer.
pub fn send_button(b: &PushButton) -> Card {
    b.set_minimum_size(0, 58);
    let c = surface(29);
    c.set_hexpand(true);
    let v = VBoxLayout::new();
    v.add_widget(b);
    c.set_layout(&v);
    c
}

/// − et + : ronds, en verre.
pub fn round_button(b: &PushButton) {
    b.set_style(ButtonStyle::Glass);
    b.set_minimum_size(58, 58);
}

// ── Mesures ─────────────────────────────────────────────────────────────

/// Repère d'une courbe : sa couleur, et la photo de la salle s'il y en a une.
pub fn swatch(r: &RoomSummary, color: Color) -> HBoxLayout {
    let row = HBoxLayout::with_spacing(12);
    row.set_valign(Align::Center);
    row.set_hexpand(false);
    let bar = Canvas::new();
    bar.set_minimum_size(5, 36);
    bar.set_hexpand(false);
    bar.set_vexpand(false);
    bar.set_valign(Align::Center);
    bar.set_accessible_hidden(true);
    bar.on_draw(move |w, h| {
        let mut d = Drawing::new();
        d.fill(Path::rounded_rect(Rect::new(0.0, 0.0, w, h), w / 2.0), color);
        d
    });
    row.add_widget(&bar);
    if let Some(v) = r.room.image {
        let thumb = VBoxLayout::new();
        thumb.set_minimum_size(46, 46);
        thumb.set_hexpand(false);
        thumb.set_vexpand(false);
        thumb.set_valign(Align::Center);
        thumb.set_corner_radius(14);
        thumb.set_background(Some(look::state(r.state).background));
        photo(&thumb, r.room.id, v, 46, 46, 14);
        row.add_widget(&thumb);
    }
    row
}

// ── Recherche ───────────────────────────────────────────────────────────

thread_local! {
    static SEARCH: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Ce que fait le bouton de recherche à côté des onglets.
pub fn on_search(f: impl Fn() + 'static) {
    SEARCH.set(Some(Rc::new(f)));
}

pub fn search() {
    let f = SEARCH.with_borrow(Clone::clone);
    if let Some(f) = f {
        f();
    }
}
