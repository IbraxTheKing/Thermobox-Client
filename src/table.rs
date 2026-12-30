//! La liste commune de Gérer : salles, boîtiers, utilisateurs, groupes.
//!
//! Toutes les lignes ont la même forme, quel que soit leur contenu :
//!
//! ```text
//! [✓] icône  Nom (détail dessous)  étiquette | colonnes fixes | action  …
//! ```
//!
//! Les textes trop longs se coupent par « … » (le texte entier en info-bulle) ;
//! l'action et le menu sont donc toujours au même endroit. Le clic droit ouvre
//! le même menu que « … ». Quand la fenêtre se resserre, les colonnes
//! secondaires laissent leur place au nom.

use std::cell::{Cell as Slot, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::app::Any;
use crate::i18n::{tr, tr1, tr2};
use crate::ui;

/// Lignes par page.
pub const PER_PAGE: usize = 50;

const ROW: i32 = 52;
const GAP: i32 = 12;
const CHECK: i32 = 24;
const ICON: i32 = 20;
const ACTION: i32 = 36;

type Act = Rc<dyn Fn()>;

pub struct Column {
    title: String,
    width: i32,
    /// Montrée au-dessus de cette largeur de fenêtre.
    above: i32,
}

pub fn column(title: &str, width: i32) -> Column {
    Column { title: title.into(), width, above: 0 }
}

impl Column {
    /// Cachée quand la fenêtre a cette largeur ou moins ([`WIDE`], [`MEDIUM`]).
    pub fn above(mut self, width: i32) -> Self {
        self.above = width;
        self
    }

    fn shown(&self) -> bool {
        self.above == 0 || LIMIT.with(|l| l.get()) > self.above
    }
}

/// Largeurs de fenêtre sous lesquelles des colonnes se cachent.
pub const WIDE: i32 = 1100;
pub const MEDIUM: i32 = 960;

thread_local! {
    /// Largeur que la fenêtre ne dépasse pas.
    static LIMIT: Slot<i32> = const { Slot::new(i32::MAX) };
}

/// Suit la largeur de la fenêtre ; `changed` redessine la liste. Une fois
/// suffit : les pages refaites (langue, thème) gardent les mêmes seuils.
pub fn follow(window: &MainWindow, changed: impl Fn() + Clone + 'static) {
    thread_local!(static DONE: Slot<bool> = const { Slot::new(false) });
    if DONE.with(|d| d.replace(true)) {
        return;
    }
    for (width, wider) in [(WIDE, i32::MAX), (MEDIUM, WIDE)] {
        let f = changed.clone();
        window.add_breakpoint(width, move |narrow| {
            LIMIT.with(|l| l.set(if narrow { width } else { wider }));
            f();
        });
    }
}

/// Contenu d'une colonne : un texte et, dessous, un détail.
#[derive(Default)]
pub struct Cell {
    pub text: String,
    pub detail: String,
    /// Couleur de la pastille devant le détail (état d'une salle).
    pub tone: Option<Tone>,
}

pub fn cell(text: impl Into<String>, detail: impl Into<String>) -> Cell {
    Cell { text: text.into(), detail: detail.into(), tone: None }
}

pub struct Item {
    id: &'static str,
    text: String,
    icon: StandardIcon,
    enabled: bool,
    run: Act,
}

pub fn item(id: &'static str, icon: StandardIcon, text: &str, run: impl Fn() + 'static) -> Item {
    Item { id, text: text.into(), icon, enabled: true, run: Rc::new(run) }
}

impl Item {
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}

#[derive(Default)]
pub struct Row {
    pub id: i64,
    pub icon: Option<StandardIcon>,
    pub title: String,
    pub detail: String,
    pub badge: Option<(String, Tone)>,
    pub cells: Vec<Cell>,
    /// Peut être cochée.
    pub check: bool,
    /// Vient d'arriver : elle apparaît en douceur.
    pub new: bool,
    /// L'action la plus courante, en bouton ; reprise en tête du menu.
    pub main: Option<Item>,
    /// Les autres ; `None` : un trait.
    pub menu: Vec<Option<Item>>,
    /// Clic sur le nom.
    pub open: Option<Act>,
}

/// Texte d'une largeur donnée, ou qui prend la place restante (0).
fn cut(text: &str, width: i32, style: TextStyle, dim: bool) -> Label {
    let l = Label::styled(text, style);
    l.set_elided(true);
    if dim {
        l.set_tone(Tone::Dim);
    }
    if width > 0 {
        l.set_fixed_width(width);
        l.set_hexpand(false);
    } else {
        l.set_hexpand(true);
    }
    l.set_halign(Align::Fill);
    if !text.is_empty() {
        l.set_tool_tip(text);
    }
    l
}

fn blank(width: i32) -> VBoxLayout {
    let v = VBoxLayout::new();
    v.set_fixed_width(width);
    v.set_hexpand(false);
    v
}

fn line() -> HBoxLayout {
    let h = HBoxLayout::with_spacing(GAP);
    h.set_margins(Margins { left: 14, top: 0, right: 8, bottom: 0 });
    h.set_hexpand(true);
    h
}

/// La liste, page `page` ; `changed` est appelé quand une case change, `turn`
/// quand on change de page.
pub fn table(
    columns: &[Column],
    rows: Vec<Row>,
    first_title: &str,
    selection: &Rc<RefCell<BTreeSet<i64>>>,
    page: usize,
    changed: impl Fn() + 'static,
    turn: impl Fn(usize) + 'static,
) -> Any {
    let changed: Act = Rc::new(changed);
    let card = Card::new();
    card.set_class("table", true);
    let v = VBoxLayout::with_spacing(0);
    let ids: Vec<i64> = rows.iter().filter(|r| r.check).map(|r| r.id).collect();
    let count = rows.len();
    let pages = count.div_ceil(PER_PAGE).max(1);
    let page = page.min(pages - 1);

    // En-tête
    let head = line();
    head.set_minimum_size(0, 40);
    let all = CheckBox::new("", !ids.is_empty() && ids.iter().all(|i| selection.borrow().contains(i)));
    all.set_fixed_width(CHECK);
    all.set_hexpand(false);
    all.set_valign(Align::Center);
    all.set_enabled(!ids.is_empty());
    all.set_tool_tip(&tr("Tout sélectionner"));
    all.set_accessible_name(&tr("Tout sélectionner"));
    let (s, c) = (selection.clone(), changed.clone());
    all.toggled().connect(move |on| {
        for i in &ids {
            if *on {
                s.borrow_mut().insert(*i);
            } else {
                s.borrow_mut().remove(i);
            }
        }
        c();
    });
    head.add_widget(&all);
    head.add_widget(&blank(ICON));
    let title = cut(first_title, 0, TextStyle::Caption, true);
    title.set_tool_tip("");
    title.set_valign(Align::Center);
    head.add_widget(&title);
    for c in columns.iter().filter(|c| c.shown()) {
        let l = cut(&c.title, c.width, TextStyle::Caption, true);
        l.set_tool_tip("");
        l.set_valign(Align::Center);
        head.add_widget(&l);
    }
    head.add_widget(&blank(2 * ACTION + 2));
    v.add_widget(&head);

    for r in rows.into_iter().skip(page * PER_PAGE).take(PER_PAGE) {
        v.add_widget(&Separator::new());
        v.add_widget(&row(columns, r, selection, &changed));
    }
    card.set_layout(&v);
    if pages == 1 {
        return ui::any(&card);
    }
    let turn = Rc::new(turn);
    let out = VBoxLayout::with_spacing(10);
    out.add_widget(&card);
    let pager = HBoxLayout::with_spacing(8);
    pager.set_halign(Align::Center);
    let step = |icon, tip: &str, to: Option<usize>| {
        let b = ui::icon_button(icon, tip);
        b.set_enabled(to.is_some());
        let t = turn.clone();
        b.clicked().connect(move |_| to.into_iter().for_each(|p| t(p)));
        b
    };
    pager.add_widget(&step(StandardIcon::ChevronLeft, &tr("Page précédente"), page.checked_sub(1)));
    let l = Label::new(&tr2("Page {0} sur {1}", page + 1, pages));
    l.set_valign(Align::Center);
    pager.add_widget(&l);
    pager.add_widget(&step(StandardIcon::ChevronRight, &tr("Page suivante"), Some(page + 1).filter(|p| *p < pages)));
    out.add_widget(&pager);
    ui::any(&out)
}

fn row(columns: &[Column], r: Row, selection: &Rc<RefCell<BTreeSet<i64>>>, changed: &Act) -> HBoxLayout {
    let h = line();
    h.set_minimum_size(0, ROW);
    let check = CheckBox::new("", selection.borrow().contains(&r.id));
    check.set_fixed_width(CHECK);
    check.set_hexpand(false);
    check.set_valign(Align::Center);
    check.set_enabled(r.check);
    check.set_accessible_name(&tr1("Sélectionner {0}", &r.title));
    let (s, c, id) = (selection.clone(), changed.clone(), r.id);
    check.toggled().connect(move |on| {
        if *on {
            s.borrow_mut().insert(id);
        } else {
            s.borrow_mut().remove(&id);
        }
        c();
    });
    h.add_widget(&check);

    match r.icon {
        Some(i) => {
            let i = Icon::sized(i, 18);
            i.set_fixed_width(ICON);
            i.set_tone(Tone::Dim);
            i.set_valign(Align::Center);
            h.add_widget(&i);
        }
        None => {
            h.add_widget(&blank(ICON));
        }
    }

    let name = VBoxLayout::with_spacing(1);
    name.set_hexpand(true);
    name.set_valign(Align::Center);
    name.add_widget(&cut(&r.title, 0, TextStyle::Strong, false));
    if !r.detail.is_empty() {
        name.add_widget(&cut(&r.detail, 0, TextStyle::Caption, true));
    }
    if let Some(f) = r.open {
        name.on_click(move || f());
    }
    h.add_widget(&name);
    if let Some((t, tone)) = &r.badge {
        let b = Badge::new(t, *tone);
        b.set_hexpand(false);
        b.set_valign(Align::Center);
        h.add_widget(&b);
    }

    for (c, x) in columns.iter().zip(&r.cells).filter(|(c, _)| c.shown()) {
        let v = VBoxLayout::with_spacing(1);
        v.set_fixed_width(c.width);
        v.set_hexpand(false);
        v.set_valign(Align::Center);
        v.add_widget(&cut(&x.text, c.width, TextStyle::Body, false));
        if !x.detail.is_empty() {
            let d = cut(&x.detail, c.width, TextStyle::Caption, x.tone.is_none());
            if let Some(t) = x.tone {
                d.set_tone(t);
            }
            v.add_widget(&d);
        }
        h.add_widget(&v);
    }

    // Toujours deux places, même vides
    let acts = HBoxLayout::with_spacing(2);
    acts.set_fixed_width(2 * ACTION + 2);
    acts.set_hexpand(false);
    acts.set_valign(Align::Center);
    let main = r.main.as_ref().map(|m| {
        let b = ui::icon_button(m.icon, &m.text);
        b.set_accessible_name(&format!("{} : {}", m.text, r.title));
        b.set_enabled(m.enabled);
        b.set_minimum_size(ACTION, ACTION);
        let f = m.run.clone();
        b.clicked().connect(move |_| f());
        b
    });
    match &main {
        Some(b) => acts.add_widget(b),
        None => acts.add_widget(&blank(ACTION)),
    };
    let entries: Vec<Option<Item>> = r.main.into_iter().map(Some).chain(r.menu).collect();
    if entries.is_empty() {
        acts.add_widget(&blank(ACTION));
    } else {
        let model = ui::menu(
            entries
                .iter()
                .map(|e| match e {
                    Some(i) => MenuItem { icon: Some(i.icon), enabled: i.enabled, ..MenuItem::new(i.id, &i.text) },
                    None => ui::sep(),
                })
                .collect(),
        );
        let runs: Rc<Vec<(&'static str, Act)>> = Rc::new(entries.into_iter().flatten().map(|i| (i.id, i.run)).collect());
        let run = move |id: &str| {
            if let Some((_, f)) = runs.iter().find(|(i, _)| *i == id) {
                f();
            }
        };
        let more = ui::icon_button(StandardIcon::More, &tr("Autres actions"));
        more.set_accessible_name(&tr1("Autres actions : {0}", &r.title));
        more.set_minimum_size(ACTION, ACTION);
        let (m, b) = (model.clone(), more.clone());
        more.clicked().connect(move |_| b.popup_menu(m.clone()));
        more.on_menu(run.clone());
        acts.add_widget(&more);
        h.set_context_menu(Some(model));
        h.on_menu(run);
    }
    h.add_widget(&acts);
    if r.new {
        ui::enter(&h);
    }
    h
}
