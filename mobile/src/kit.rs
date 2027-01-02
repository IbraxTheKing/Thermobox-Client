//! Briques des écrans de téléphone, dans le style Material 3 Expressive :
//! grand titre, listes groupées, titres de section, formulaires, listes à
//! cocher. Les formes et les mouvements viennent de NativeUI (Android).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::RoomKind;
use crate::app::{app, own, IOS};
use crate::i18n::tr;
use crate::model::Index;
use crate::ui;

/// Grand titre et sa ligne de détail ; la barre du haut reprend le titre
/// quand il a défilé.
#[derive(Clone)]
pub struct Headline {
    pub root: VBoxLayout,
    title: Label,
    sub: Label,
}

impl Headline {
    pub fn new(title: &str, sub: &str) -> Self {
        let root = VBoxLayout::with_spacing(2);
        root.set_margins(Margins { left: 4, top: 0, right: 4, bottom: 4 });
        let t = Label::styled(title, TextStyle::LargeTitle);
        t.set_word_wrap(true);
        t.add_native_class("headline");
        let s = Label::styled(sub, TextStyle::Body);
        s.set_tone(Tone::Dim);
        s.set_word_wrap(true);
        s.set_visible(!sub.is_empty());
        root.add_widget(&t);
        root.add_widget(&s);
        Self { root, title: t, sub: s }
    }

    pub fn set(&self, title: &str, sub: &str) {
        self.title.set_text(title);
        self.sub.set_text(sub);
        self.sub.set_visible(!sub.is_empty());
    }
}

/// Page qui défile, avec son grand titre.
pub fn page(title: &str, sub: &str) -> (ScrollArea, VBoxLayout) {
    let (root, body, _) = titled(title, sub);
    (root, body)
}

pub fn titled(title: &str, sub: &str) -> (ScrollArea, VBoxLayout, Headline) {
    let scroll = ScrollArea::new();
    let body = VBoxLayout::with_spacing(12);
    body.set_margins(Margins { left: 16, top: if IOS { 8 } else { 0 }, right: 16, bottom: 24 });
    scroll.add_native_class("edge-to-edge");
    let head = Headline::new(title, sub);
    body.add_widget(&head.root);
    // Une colonne de lecture sur tablette
    body.set_maximum_width(720);
    scroll.set_widget(&body);
    (scroll, body, head)
}

/// Titre d'une section.
pub fn section(title: &str) -> Label {
    let l = Label::styled(title, if IOS { TextStyle::Title } else { TextStyle::Heading });
    l.set_margins(Margins { left: 4, top: if IOS { 14 } else { 8 }, right: 4, bottom: 0 });
    l
}

pub fn action(b: &PushButton, wide: bool) {
    b.add_native_class("medium");
    if wide {
        b.set_hexpand(true);
        if IOS {
            // Un bouton garde sa largeur sur iOS, sauf demande.
            b.set_halign(Align::Fill);
            b.set_minimum_size(0, 52);
        }
    }
}

/// Marges `m`, plus ce que les barres d'iOS recouvrent en haut ou en bas : pour
/// ce qui ne défile pas dessous.
pub fn clear_of_bars(w: &(impl Widget + Clone + 'static), m: Margins, top: bool, bottom: bool) {
    w.set_margins(m);
    if !IOS {
        return;
    }
    let ww = w.clone();
    let place = move || {
        let s = app().info.metrics().safe_area;
        let more = |on: bool, v: f32| if on { v.ceil() as i32 } else { 0 };
        ww.set_margins(Margins { top: m.top + more(top, s.top), bottom: m.bottom + more(bottom, s.bottom), ..m });
    };
    place();
    own(w, app().info.changed().connect(move |_| place()));
}

/// Bouton principal d'un écran : 56 dp, toute la largeur.
pub fn main_button(text: &str) -> PushButton {
    let b = PushButton::new(text);
    b.set_style(ButtonStyle::Accent);
    action(&b, true);
    b
}

// ── Listes groupées ─────────────────────────────────────────────────────

/// Lignes liées : un bloc par ligne, coins ronds aux deux bouts.
pub struct Group {
    rows: Vec<Card>,
}

impl Group {
    pub fn new() -> Self {
        Self { rows: Vec::new() }
    }

    /// Une ligne faite d'un contenu quelconque.
    pub fn push(&mut self, content: &impl Widget) -> Card {
        let c = Card::new();
        if IOS {
            c.set_corner_radius(crate::glass::RADIUS);
        }
        c.set_padding_margins(Margins { left: 20, top: 8, right: 16, bottom: 8 });
        let v = VBoxLayout::new();
        v.add_widget(content);
        c.set_layout(&v);
        self.rows.push(c.clone());
        c
    }

    fn line(&mut self, icon: Option<StandardIcon>, title: &str, detail: &str, end: Option<ui::Any>) -> Card {
        let r = HBoxLayout::with_spacing(16);
        r.set_minimum_size(0, if detail.is_empty() { 40 } else { 52 });
        if let Some(i) = icon {
            let i = Icon::sized(i, 24);
            i.set_tone(Tone::Dim);
            i.set_valign(Align::Center);
            r.add_widget(&i);
        }
        let t = VBoxLayout::with_spacing(0);
        t.set_hexpand(true);
        t.set_valign(Align::Center);
        let l = Label::styled(title, TextStyle::Heading);
        l.set_word_wrap(true);
        t.add_widget(&l);
        if !detail.is_empty() {
            let d = Label::styled(detail, TextStyle::Body);
            d.set_tone(Tone::Dim);
            d.set_word_wrap(true);
            t.add_widget(&d);
        }
        r.add_widget(&t);
        if let Some(e) = end {
            e.set_valign(Align::Center);
            r.add_widget(&e);
        }
        self.push(&r)
    }

    /// Information, sans suite.
    pub fn info(&mut self, icon: StandardIcon, title: &str, detail: &str) -> Card {
        self.line(Some(icon), title, detail, None)
    }

    /// Ligne qui mène quelque part.
    pub fn go(&mut self, icon: StandardIcon, title: &str, detail: &str, f: impl Fn() + 'static) -> Card {
        let c = Icon::sized(StandardIcon::ChevronRight, 20);
        c.set_tone(Tone::Dim);
        let row = self.line(Some(icon), title, detail, Some(ui::any(&c)));
        row.on_click(f);
        row
    }

    /// Ligne avec un contrôle à droite.
    pub fn with(&mut self, icon: Option<StandardIcon>, title: &str, detail: &str, end: &impl Widget) -> Card {
        self.line(icon, title, detail, Some(ui::any(end)))
    }

    /// Interrupteur.
    pub fn switch(&mut self, icon: Option<StandardIcon>, title: &str, detail: &str, on: bool, f: impl Fn(bool) + 'static) -> Switch {
        let s = Switch::new(on);
        s.set_accessible_name(title);
        s.toggled().connect(move |on| f(*on));
        self.with(icon, title, detail, &s);
        s
    }

    /// Case à cocher : toute la ligne la change.
    pub fn check(&mut self, title: &str, detail: &str, indent: i32, on: bool, f: impl Fn(bool) + 'static) -> CheckBox {
        let c = CheckBox::new("", on);
        c.set_accessible_name(title);
        c.toggled().connect(move |on| f(*on));
        let row = self.line(None, title, detail, Some(ui::any(&c)));
        row.set_padding_margins(Margins { left: 20 + indent * 20, top: 4, right: 16, bottom: 4 });
        let cc = c.clone();
        row.on_click(move || cc.set_checked(!cc.is_checked()));
        c
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn build(self) -> VBoxLayout {
        // iOS : une seule carte, un trait entre les lignes
        let v = VBoxLayout::with_spacing(if IOS { 1 } else { 3 });
        let last = self.rows.len().saturating_sub(1);
        for (i, r) in self.rows.iter().enumerate() {
            match (i == 0, i == last) {
                (true, true) => {}
                (true, _) => r.add_native_class("group-first"),
                (_, true) => r.add_native_class("group-last"),
                _ => r.add_native_class("group-middle"),
            }
            v.add_widget(r);
        }
        v
    }
}

/// Bloc rond, pour un graphique ou un petit formulaire.
pub fn block() -> (Card, VBoxLayout) {
    let c = Card::new();
    if IOS {
        c.set_corner_radius(crate::glass::RADIUS);
    }
    c.set_padding_margins(Margins { left: 20, top: 20, right: 20, bottom: 20 });
    let v = VBoxLayout::with_spacing(12);
    c.set_layout(&v);
    (c, v)
}

// ── Listes à cocher ─────────────────────────────────────────────────────

pub type Chosen = Rc<RefCell<HashSet<i64>>>;

/// Bâtiments, étages et salles à cocher (accès, portée d'une règle).
pub fn elements(chosen: &Chosen) -> VBoxLayout {
    let mut g = Group::new();
    if let Some(tree) = app().tree() {
        let ix = Index::new(&tree);
        fn walk(ix: &Index, parent: Option<i64>, depth: i32, g: &mut Group, chosen: &Chosen) {
            for n in ix.children(parent).into_iter().filter(|n| n.kind != RoomKind::Device) {
                let (c, id) = (chosen.clone(), n.id);
                let on = chosen.borrow().contains(&id);
                g.check(&n.name(), &n.kind.label(), depth, on, move |on| toggle(&c, id, on));
                walk(ix, Some(n.id), depth + 1, g, chosen);
            }
        }
        walk(&ix, None, 0, &mut g, chosen);
    }
    if g.is_empty() {
        g.info(StandardIcon::Building, &tr("Aucun bâtiment pour le moment."), "");
    }
    g.build()
}

pub fn toggle(c: &Chosen, id: i64, on: bool) {
    if on {
        c.borrow_mut().insert(id);
    } else {
        c.borrow_mut().remove(&id);
    }
}

pub fn chosen(ids: impl IntoIterator<Item = i64>) -> Chosen {
    Rc::new(RefCell::new(ids.into_iter().collect()))
}

/// Choix dans une liste déroulante ; `f` reçoit la clé choisie.
pub fn combo<T: Clone + PartialEq + 'static>(items: &[(T, String)], now: &T, f: impl Fn(T) + 'static) -> ComboBox {
    let c = ComboBox::new(&items.iter().map(|x| x.1.as_str()).collect::<Vec<_>>());
    c.set_current_index(items.iter().position(|x| x.0 == *now));
    let keys: Vec<T> = items.iter().map(|x| x.0.clone()).collect();
    c.current_index_changed().connect(move |i| {
        if let Some(k) = i.and_then(|i| keys.get(i)) {
            f(k.clone());
        }
    });
    c
}

/// Groupe de boutons liés ; `f` reçoit la clé choisie.
pub fn choice<T: Clone + PartialEq + 'static>(items: &[(T, String)], now: &T, f: impl Fn(T) + 'static) -> SegmentedControl {
    let c = SegmentedControl::new(&items.iter().map(|x| x.1.as_str()).collect::<Vec<_>>());
    c.set_current_index(Some(items.iter().position(|x| x.0 == *now).unwrap_or(0)));
    c.set_halign(Align::Fill);
    let keys: Vec<T> = items.iter().map(|x| x.0.clone()).collect();
    c.current_index_changed().connect(move |i| {
        if let Some(k) = i.and_then(|i| keys.get(i)) {
            f(k.clone());
        }
    });
    c
}

/// Champ et son étiquette, dans un formulaire.
pub fn field(v: &VBoxLayout, title: &str, control: &impl Widget) {
    crate::labelled(v, title, control);
}

/// Barre d'actions flottante, au-dessus d'une liste.
pub fn floating(buttons: &[PushButton]) -> Card {
    let bar = if IOS { crate::glass::surface(32) } else { Card::new() };
    bar.set_corner_radius(32);
    bar.set_padding_margins(Margins { left: 8, top: 8, right: 8, bottom: 8 });
    let h = HBoxLayout::with_spacing(4);
    buttons.iter().for_each(|b| {
        h.add_widget(b);
    });
    bar.set_layout(&h);
    bar.set_alignment(Align::Center, Align::End);
    clear_of_bars(&bar, Margins { left: 0, top: 0, right: 0, bottom: 12 }, false, true);
    bar.set_visible(false);
    bar
}

/// Contenu qui défile dans un dialogue. Android lui donne sa hauteur ;
/// ailleurs elle est à dire.
pub fn scrolled(w: &impl Widget) -> ScrollArea {
    let s = ScrollArea::new();
    s.set_widget(w);
    if !cfg!(target_os = "android") {
        s.set_minimum_size(280, 320);
    }
    s
}

/// Formulaire dans un dialogue qui défile ; `ok` rend vrai pour fermer.
pub fn dialog(title: &str, content: &VBoxLayout, ok_label: &str, ok: impl Fn() -> bool + 'static) -> Dialog {
    dialog_in(title, &scrolled(content), ok_label, ok)
}

/// La même chose, pour qui fait défiler son formulaire lui-même.
pub fn dialog_in(title: &str, content: &ScrollArea, ok_label: &str, ok: impl Fn() -> bool + 'static) -> Dialog {
    let d = Dialog::new(&app().win, title);
    d.set_content(content);
    d.set_width(420);
    d.add_button("ok", ok_label, ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.response().connect(move |r| {
        if r != "ok" || ok() {
            dd.close();
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
    d
}
