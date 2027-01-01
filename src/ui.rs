//! Briques d'interface communes — l'équivalent de `ui/` (tb-panel,
//! tb-message, tb-field, dialogues de confirmation…), faites de widgets
//! natifs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::app::app;
use crate::i18n::{tr, tr1};
use crate::store;

/// Raccourcis de Retour et de Suivant, et comment les écrire : ceux du système.
#[cfg(target_os = "macos")]
pub const BACK_KEYS: (&str, &str) = ("Primary+[", "⌘[");
#[cfg(target_os = "macos")]
pub const FORWARD_KEYS: (&str, &str) = ("Primary+]", "⌘]");
#[cfg(not(target_os = "macos"))]
pub const BACK_KEYS: (&str, &str) = ("Alt+Left", "Alt+←");
#[cfg(not(target_os = "macos"))]
pub const FORWARD_KEYS: (&str, &str) = ("Alt+Right", "Alt+→");

/// Racine d'une page : une colonne défilante de largeur de lecture.
pub struct PageRoot {
    pub scroll: ScrollArea,
    pub body: VBoxLayout,
}

/// Un widget dont on ne connaît que l'identifiant.
#[derive(Clone, Copy)]
pub struct Any(pub WidgetId);

impl Widget for Any {
    fn widget_id(&self) -> WidgetId {
        self.0
    }
}

pub fn any(w: &impl Widget) -> Any {
    Any(w.widget_id())
}

/// Racine d'une page sans vue `.nuiv` (classes `page` / `page-body` du
/// style) ; les pages décrites par une vue ont la même structure.
pub fn page_root(max_width: i32) -> PageRoot {
    let scroll = ScrollArea::new();
    scroll.set_class("page", true);
    let body = VBoxLayout::new();
    body.set_class("page-body", true);
    // La colonne de lecture centrée dans une boîte pleine largeur : posée
    // directement dans la zone défilante, WinUI la centrait sur une
    // largeur fausse (contenu décalé à droite et coupé).
    let outer = VBoxLayout::new();
    outer.set_hexpand(true);
    outer.add_widget(&body);
    if max_width > 0 {
        body.set_class("narrow", true);
        body.set_maximum_width(max_width);
    }
    scroll.set_widget(&outer);
    PageRoot { scroll, body }
}

// ── Listes refaites à chaque changement ─────────────────────────────────

/// Ce qui vient d'arriver dans la liste `list`, par rapport à la dernière fois
/// (rien la première fois) : ces lignes-là entrent avec [`enter`], les autres
/// ne bougent pas.
pub fn arrivals(list: &'static str, keys: impl IntoIterator<Item = String>) -> HashSet<String> {
    thread_local! {
        static SEEN: RefCell<HashMap<&'static str, HashSet<String>>> = RefCell::default();
    }
    let now: HashSet<String> = keys.into_iter().collect();
    let before = SEEN.with(|s| s.borrow_mut().insert(list, now.clone()));
    before.map(|b| now.difference(&b).cloned().collect()).unwrap_or_default()
}

/// Une ligne ou une carte ajoutée apparaît.
pub fn enter(w: &impl Widget) {
    Animation::new(w).duration(durations::NORMAL).easing(Easing::Decelerate).opacity(0.0, 1.0).translate((0.0, -8.0), (0.0, 0.0)).start();
}

/// Une ligne ou une carte supprimée s'efface, puis `then` refait la liste.
pub fn leave(w: Any, then: impl FnOnce() + 'static) {
    Animation::new(&w).duration(durations::FAST).easing(Easing::Accelerate).opacity(1.0, 0.0).on_finished(then).start();
}

/// Texte d'une classe du style (`dim`, `lead`, `eyebrow`…).
pub fn text(text: &str, class: &str) -> Label {
    let l = Label::new(text);
    l.set_class(class, true);
    l
}

pub fn label(text: &str, style: TextStyle) -> Label {
    Label::styled(text, style)
}

/// Texte secondaire (classe `dim` : légende, ton atténué, retour à la ligne).
pub fn dim(t: &str) -> Label {
    text(t, "dim")
}

pub fn wrap(text: &str) -> Label {
    let l = Label::new(text);
    l.set_word_wrap(true);
    l
}

/// Titre de section suivi de son contenu, dans une carte (classe `panel`).
pub fn panel(title: &str) -> (Any, VBoxLayout) {
    let card = Card::new();
    card.set_class("panel", true);
    let v = VBoxLayout::new();
    if !title.is_empty() {
        v.add_widget(&text(title, "panel-title"));
    }
    card.set_layout(&v);
    (any(&card), v)
}

/// Titre de section hors carte (classe `section`).
pub fn section_title(title: &str) -> Label {
    text(title, "section")
}

/// Ligne « libellé (aide) ……… contrôle », façon réglages (`setting-row`).
pub fn setting_row(title: &str, hint: &str, control: &impl Widget) -> HBoxLayout {
    let row = HBoxLayout::new();
    row.set_class("setting-row", true);
    let t = VBoxLayout::new();
    t.add_widget(&Label::new(title));
    if !hint.is_empty() {
        t.add_widget(&dim(hint));
    }
    row.add_widget(&t);
    control.set_valign(Align::Center);
    row.add_widget(control);
    row
}

/// Champ de formulaire : libellé au-dessus, aide en dessous (`field`).
pub fn field(title: &str, control: &impl Widget, hint: &str) -> VBoxLayout {
    let v = VBoxLayout::new();
    v.set_class("field", true);
    v.add_widget(&text(title, "field-title"));
    control.set_hexpand(true);
    v.add_widget(control);
    if !hint.is_empty() {
        v.add_widget(&dim(hint));
    }
    v
}

/// Message (tb-message) : information, avertissement, erreur.
pub fn message(title: &str, text: &str, tone: Tone) -> InfoBar {
    let m = InfoBar::new(title, text, tone);
    m.set_closable(false);
    m
}

/// État vide d'une liste (`empty-state`).
pub fn empty_state(icon: StandardIcon, title: &str, t: &str) -> VBoxLayout {
    let v = VBoxLayout::new();
    v.set_class("empty-state", true);
    v.add_widget(&Icon::new(icon));
    v.add_widget(&text(title, "empty-title"));
    if !t.is_empty() {
        v.add_widget(&dim(t));
    }
    v
}

/// Chargement en cours (`loading`).
pub fn loading(t: &str) -> HBoxLayout {
    let h = HBoxLayout::new();
    h.set_class("loading", true);
    let s = Spinner::new();
    s.set_active(true);
    h.add_widget(&s);
    h.add_widget(&dim(t));
    h
}

pub fn button(icon: StandardIcon, text: &str, style: ButtonStyle) -> PushButton {
    let b = PushButton::with_icon(icon, text);
    b.set_style(style);
    b
}

pub fn icon_button(icon: StandardIcon, tip: &str) -> PushButton {
    let b = PushButton::with_icon(icon, "");
    b.set_style(ButtonStyle::Flat);
    b.set_tool_tip(tip);
    b.set_accessible_name(tip);
    b
}

// ── Dialogues ───────────────────────────────────────────────────────────

/// Confirmation (ContentDialog sous Windows).
pub fn confirm(title: &str, text: &str, ok: &str, destructive: bool, on_ok: impl Fn() + 'static) {
    let d = Dialog::new(&app().win, title);
    let v = VBoxLayout::with_spacing(8);
    v.add_widget(&wrap(text));
    d.set_content(&v);
    d.add_button("ok", ok, if destructive { ButtonRole::Destructive } else { ButtonRole::Default });
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    d.set_width(420);
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r == "ok" {
            on_ok();
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

/// Saisie d'un texte.
pub fn prompt(title: &str, field_title: &str, initial: &str, ok: &str, on_ok: impl Fn(String) + 'static) {
    let d = Dialog::new(&app().win, title);
    let v = VBoxLayout::with_spacing(8);
    let e = LineEdit::new();
    e.set_text(initial);
    v.add_widget(&field(field_title, &e, ""));
    d.set_content(&v);
    d.add_button("ok", ok, ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    d.set_button_enabled("ok", !initial.trim().is_empty());
    d.set_width(420);
    let dd = d.clone();
    e.text_changed().connect(move |t| dd.set_button_enabled("ok", !t.trim().is_empty()));
    let on_ok = Rc::new(on_ok);
    let (dd, ee, f) = (d.clone(), e.clone(), on_ok.clone());
    d.response().connect(move |r| {
        if r == "ok" {
            let t = ee.text();
            if t.trim().is_empty() {
                return;
            }
            dd.close();
            f(t.trim().to_string());
        } else {
            dd.close();
        }
    });
    let (dd, ee, f) = (d.clone(), e.clone(), on_ok);
    e.return_pressed().connect(move |_| {
        let t = ee.text();
        if !t.trim().is_empty() {
            dd.close();
            f(t.trim().to_string());
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
    e.set_focus();
}

/// Certificat inconnu (serveur auto-signé) : lui faire confiance en
/// vérifiant son empreinte, comme l'app Tauri.
pub fn trust_dialog(host: &str, fingerprint: &str, after: impl Fn() + 'static) {
    let d = Dialog::new(&app().win, &tr("Certificat inconnu"));
    let v = VBoxLayout::with_spacing(10);
    v.add_widget(&wrap(&tr1(
        "Le certificat de {0} n'est pas signé par une autorité reconnue par ce système. S'il s'agit bien de ton serveur (certificat auto-signé), compare son empreinte avec celle donnée par ton administrateur.",
        host,
    )));
    v.add_widget(&Label::styled(&tr("Empreinte SHA-256"), TextStyle::Strong));
    let fp = Label::styled(fingerprint, TextStyle::Monospace);
    fp.set_word_wrap(true);
    v.add_widget(&fp);
    d.set_content(&v);
    d.add_button("trust", &tr("Faire confiance"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    d.set_width(520);
    let (dd, host, fpv) = (d.clone(), host.to_string(), fingerprint.to_string());
    d.response().connect(move |r| {
        dd.close();
        if r == "trust" {
            let mut pins = store::load_pins();
            pins.insert(host.clone(), fpv.clone());
            store::save_pins(&pins);
            crate::api::tls::set_pins(&pins);
            app().toast(&tr("Certificat enregistré"), Tone::Success);
            after();
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

/// Les raccourcis clavier (F1).
pub fn shortcuts_dialog() {
    let d = Dialog::new(&app().win, &tr("Raccourcis clavier"));
    let g = GridLayout::new();
    g.set_horizontal_spacing(24);
    g.set_vertical_spacing(8);
    let primary = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    let alt = if cfg!(target_os = "macos") { "⌥" } else { "Alt+" };
    let rows: Vec<(String, String)> = vec![
        (format!("{alt}1 … {alt}5"), tr("Aller à une rubrique")),
        (format!("{primary}F"), tr("Rechercher une salle")),
        (format!("{primary}R / F5"), tr("Actualiser")),
        (BACK_KEYS.1.into(), tr("Page précédente")),
        (FORWARD_KEYS.1.into(), tr("Page suivante")),
        (format!("{primary},"), tr("Préférences")),
        (format!("{primary}B"), tr("Afficher ou masquer le menu")),
        ("F1".into(), tr("Raccourcis clavier")),
    ];
    for (i, (k, what)) in rows.iter().enumerate() {
        g.add_widget(&Label::styled(k, TextStyle::Monospace), i as i32, 0);
        g.add_widget(&Label::new(what), i as i32, 1);
    }
    d.set_content(&g);
    d.add_button("ok", &tr("Fermer"), ButtonRole::Default);
    let dd = d.clone();
    d.response().connect(move |_| dd.close());
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

// ── Images ──────────────────────────────────────────────────────────────

/// Décode une image (PNG, JPEG…) en RGBA, réduite à `max` px de côté.
pub fn decode(bytes: &[u8], max: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Recadrée au carré (photos de salle, logos).
pub fn decode_square(bytes: &[u8], size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let side = img.width().min(img.height());
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let img = img.thumbnail(size, size);
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Recadrée au format `w`×`h`.
pub fn decode_cover(bytes: &[u8], w: u32, h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let ratio = w as f64 / h as f64;
    let (iw, ih) = (img.width() as f64, img.height() as f64);
    let (cw, ch) = if iw / ih > ratio { (ih * ratio, ih) } else { (iw, iw / ratio) };
    let img = img.crop_imm(((iw - cw) / 2.0) as u32, ((ih - ch) / 2.0) as u32, cw as u32, ch as u32);
    let img = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

// Cache des images déjà téléchargées (photos de salles, logos).
thread_local! {
    static IMAGES: RefCell<std::collections::HashMap<String, Rc<(u32, u32, Vec<u8>)>>> = RefCell::new(Default::default());
}

pub fn cached_image(key: &str) -> Option<Rc<(u32, u32, Vec<u8>)>> {
    IMAGES.with(|m| m.borrow().get(key).cloned())
}

pub fn cache_image(key: &str, img: (u32, u32, Vec<u8>)) -> Rc<(u32, u32, Vec<u8>)> {
    let r = Rc::new(img);
    IMAGES.with(|m| m.borrow_mut().insert(key.to_string(), r.clone()));
    r
}

/// Photo d'une salle (version = `Node::image`), mise en cache.
pub fn room_photo(id: i64, version: i64, w: u32, h: u32, done: impl FnOnce(Rc<(u32, u32, Vec<u8>)>) + 'static) {
    let key = format!("room:{id}:{version}:{w}x{h}");
    if let Some(img) = cached_image(&key) {
        done(img);
        return;
    }
    crate::app::request(
        move |a| {
            a.get_bytes(&format!("/rooms/{id}/image"), &[("v", version.to_string())])
                .map(|b| decode_cover(&b, w, h))
        },
        move |r| {
            if let Ok(Some(img)) = r {
                done(cache_image(&key, img));
            }
        },
    );
}

/// Photo d'une salle pour une carte : recadrée, en noir et blanc (cases du
/// panneau) ou un peu désaturée (tuiles), comme le client Tauri.
pub fn room_photo_styled(id: i64, version: i64, w: u32, h: u32, gray: bool, done: impl FnOnce(Rc<(u32, u32, Vec<u8>)>) + 'static) {
    let key = format!("room:{id}:{version}:{w}x{h}:{}", if gray { "g" } else { "s" });
    if let Some(img) = cached_image(&key) {
        done(img);
        return;
    }
    crate::app::request(
        move |a| {
            a.get_bytes(&format!("/rooms/{id}/image"), &[("v", version.to_string())]).map(|b| {
                decode_cover(&b, w, h).map(|(w, h, mut px)| {
                    for p in px.chunks_exact_mut(4) {
                        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                        let k = if gray { 0.0 } else { 0.85 };
                        // Noir et blanc : contraste 0,9, luminosité 1,05.
                        let f = |c: f32| {
                            let v = l + (c - l) * k;
                            let v = if gray { ((v - 128.0) * 0.9 + 128.0) * 1.05 } else { v };
                            v.clamp(0.0, 255.0) as u8
                        };
                        p[0] = f(r);
                        p[1] = f(g);
                        p[2] = f(b);
                    }
                    (w, h, px)
                })
            })
        },
        move |r| {
            if let Ok(Some(img)) = r {
                done(cache_image(&key, img));
            }
        },
    );
}

/// Logo d'un serveur.
pub fn server_logo(base: &str, size: u32, done: impl FnOnce(Rc<(u32, u32, Vec<u8>)>) + 'static) {
    let key = format!("logo:{base}:{size}");
    if let Some(img) = cached_image(&key) {
        done(img);
        return;
    }
    let b = base.to_string();
    crate::app::spawn(
        move || crate::api::server_logo(&b, size * 2).ok().and_then(|bytes| decode(&bytes, size * 2)),
        move |r| {
            if let Some(img) = r {
                done(cache_image(&key, img));
            }
        },
    );
}

pub fn image_view(img: &(u32, u32, Vec<u8>), w: i32, h: i32) -> ImageView {
    let v = ImageView::new();
    v.set_rgba(img.0, img.1, img.2.clone());
    v.set_minimum_size(w, h);
    v
}

/// Avatar rond avec une initiale (dessiné).
pub fn avatar(text: &str, size: i32, color: Color) -> Canvas {
    let c = Canvas::new();
    c.set_cursor(CursorShape::Default);
    c.set_minimum_size(size, size);
    c.set_hexpand(false);
    c.set_vexpand(false);
    let t = text.to_string();
    c.on_draw(move |w, h| {
        let mut d = Drawing::new();
        let r = w.min(h) / 2.0;
        d.fill(Path::circle(w / 2.0, h / 2.0, r), color);
        let fg = if color.luminance() > 0.5 { Color::hex("#1b1b1b") } else { Color::hex("#ffffff") };
        d.text_weighted(
            w / 2.0,
            h / 2.0,
            t.as_str(),
            r * 0.95,
            FontWeight::Semibold,
            fg,
            TextAlign::Center,
            TextBaseline::Middle,
        );
        d
    });
    c
}

// ── Menus ───────────────────────────────────────────────────────────────

const SEPARATOR: &str = "\u{0}sep";

/// Entrée de menu.
pub fn item(id: &str, title: &str) -> MenuItem {
    MenuItem::new(id, title)
}

/// Choix d'un groupe (coché s'il est le choix courant).
pub fn radio(id: &str, title: &str, on: bool) -> MenuItem {
    MenuItem::new(id, title).checked(on)
}

/// Titre de section (entrée inactive).
pub fn header(title: &str) -> MenuItem {
    MenuItem::new("", title).disabled()
}

pub fn sep() -> MenuItem {
    MenuItem::new(SEPARATOR, "")
}

/// Menu natif à partir d'une liste d'entrées (`sep()` : séparateur).
pub fn menu(items: Vec<MenuItem>) -> MenuModel {
    let mut m = MenuModel::new("");
    for i in items {
        m = if i.id == SEPARATOR { m.separator() } else { m.item(i) };
    }
    m
}

/// Oublie les images en cache dont la clé commence par `prefix`.
pub fn forget_images(prefix: &str) {
    IMAGES.with(|m| m.borrow_mut().retain(|k, _| !k.starts_with(prefix)));
}

/// Bandeau du client Tauri (tb-message) : carte bordée, icône, titre en
/// couleur, texte, action en lien à droite. `Tone::Accent` : fond teinté
/// de l'accent ; sinon fond de carte.
#[derive(Clone)]
pub struct Banner {
    pub root: Card,
    icon: Icon,
    title: Label,
    text: Label,
    pub action: PushButton,
    /// Second bouton (« Plus tard »), caché par défaut.
    pub dismiss: PushButton,
    tone: std::rc::Rc<std::cell::Cell<Tone>>,
}

impl Banner {
    pub fn new(icon: StandardIcon, title: &str, text: &str, tone: Tone) -> Self {
        let root = Card::new();
        root.set_corner_radius(8);
        root.set_padding_margins(Margins { left: 18, top: 14, right: 18, bottom: 14 });
        let row = HBoxLayout::with_spacing(14);
        let icon = Icon::sized(icon, 16);
        icon.set_valign(Align::Center);
        row.add_widget(&icon);
        let col = VBoxLayout::with_spacing(2);
        let title = Label::styled(title, TextStyle::Strong);
        title.set_word_wrap(true);
        let text = Label::new(text);
        text.set_word_wrap(true);
        col.add_widget(&title);
        col.add_widget(&text);
        col.set_hexpand(true);
        row.add_widget(&col);
        let action = PushButton::new("");
        action.set_style(ButtonStyle::Link);
        action.set_valign(Align::Center);
        action.set_visible(false);
        row.add_widget(&action);
        let dismiss = PushButton::new("");
        dismiss.set_style(ButtonStyle::Link);
        dismiss.set_valign(Align::Center);
        dismiss.set_visible(false);
        row.add_widget(&dismiss);
        root.set_layout(&row);
        let b = Self { root, icon, title, text, action, dismiss, tone: std::rc::Rc::new(std::cell::Cell::new(tone)) };
        b.paint();
        b
    }

    pub fn set_title(&self, t: &str) {
        self.title.set_text(t);
    }
    pub fn set_text(&self, t: &str) {
        self.text.set_text(t);
        self.text.set_visible(!t.is_empty());
    }
    pub fn set_action(&self, label: &str) {
        self.action.set_text(label);
        self.action.set_visible(!label.is_empty());
    }
    pub fn set_dismiss(&self, label: &str) {
        self.dismiss.set_text(label);
        self.dismiss.set_visible(!label.is_empty());
    }
    pub fn set_visible(&self, v: bool) {
        self.root.set_visible(v);
    }

    /// Couleurs du thème courant (à rappeler après un changement de thème).
    pub fn paint(&self) {
        let dark = crate::theme::dark();
        let card = if dark { Color::hex("#2b2b2b") } else { Color::hex("#fbfbfb") };
        let hair = if dark { Color::hex("#3d3d3d") } else { Color::hex("#e5e5e5") };
        let accent = crate::theme::accent_shown();
        let (bg, border, ink) = match self.tone.get() {
            Tone::Accent => (
                card.mix(accent, if dark { 0.22 } else { 0.18 }),
                card.mix(accent, 0.35),
                crate::colors::tint_strong(accent, dark),
            ),
            Tone::Warning => {
                let w = if dark { Color::hex("#e0a93a") } else { Color::hex("#8a5300") };
                (card, hair, w)
            }
            Tone::Error => {
                let e = if dark { Color::hex("#ff99a4") } else { Color::hex("#c42b1c") };
                (card, hair, e)
            }
            _ => (card, hair, if dark { Color::hex("#ffffff") } else { Color::hex("#1b1b1b") }),
        };
        self.root.set_tint(Some(bg));
        self.root.set_border(Some((border, 1)));
        self.title.set_foreground(Some(ink));
        self.text.set_foreground(Some(ink.with_alpha(220)));
        self.icon.set_foreground(Some(ink));
        self.action.set_foreground(Some(ink));
        self.dismiss.set_foreground(Some(ink));
    }
}
