//! Gérer (administrateurs et gestionnaires), un niveau par écran : l'accueil
//! mène aux boîtiers, aux comptes, aux groupes et à chaque bâtiment ; on
//! entre ensuite dans un étage, puis une salle, et le retour remonte. Toutes
//! les lignes ont la même forme. Un appui long en sélectionne plusieurs ; une
//! barre flottante propose alors ce qu'on peut en faire.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, Navigator, ReturnKey, Screen};
use serde_json::{json, Value};

use crate::api::models::{ElementRequest, Node, RoomKind, SetpointSending};
use crate::app::{act, app, call, more, own, Act};
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, field, page, Headline};
use crate::model::Index;
use crate::people;
use crate::{format, theme, ui};

/// Résultats montrés pendant une recherche.
const FOUND: usize = 30;

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("manage", move |_| {
        let (root, h) = Home::build(&n);
        Screen::new(tr("Gérer"), &root).on_appear(move || h.refresh())
    });
    for (route, view) in [("level", View::Rooms), ("devices", View::Devices), ("users", View::Users), ("groups", View::Groups)] {
        let n = nav.clone();
        nav.register(route, move |id| {
            let m = Manage::build(&n, view, id.parse().ok());
            let (m2, m3) = (m.clone(), m.clone());
            // De retour d'une fiche : à jour, et la même ligne se touche à nouveau
            Screen::new(m.title(), &m.root).on_appear(move || m2.refresh()).on_back(move || m3.unselect())
        });
    }
    crate::room::register(&nav);
    people::register(&nav);
    let _ = nav.push("manage");
    if let Some(r) = std::env::args().skip_while(|a| a != "--manage").nth(1) {
        let _ = nav.push(&r);
    }
    nav
}

/// Les formulaires d'un élément, ouverts aussi depuis une salle.
pub fn register_forms(nav: &Navigator) {
    let n = nav.clone();
    nav.register("element", move |id| {
        let id = id.parse().ok();
        Screen::new(tr("Modifier"), &element(&n, id, None))
    });
    let n = nav.clone();
    nav.register("new", move |parent| Screen::new(tr("Ajouter"), &element(&n, None, parent.parse().ok())));
}

// ── Accueil ─────────────────────────────────────────────────────────────

struct Home {
    nav: Navigator,
    rows: VBoxLayout,
    search: RefCell<String>,
    people: people::People,
}

impl Home {
    fn build(nav: &Navigator) -> (ScrollArea, Rc<Self>) {
        let (root, body) = page(&tr("Gérer"), "");
        let search = LineEdit::search();
        search.set_placeholder_text(&tr("Rechercher une salle, un boîtier…"));
        search.set_accessible_name(&tr("Rechercher"));
        search.set_keyboard(KeyboardInput::Text, ReturnKey::Search);
        body.add_widget(&search);
        let rows = VBoxLayout::with_spacing(12);
        body.add_widget(&rows);
        let me = Rc::new(Home { nav: nav.clone(), rows, search: RefCell::default(), people: people::People::default() });
        let m = me.clone();
        search.text_changed().connect(move |t| {
            *m.search.borrow_mut() = t.trim().to_lowercase();
            m.fill();
        });
        let m = me.clone();
        own(&root, app().tree_changed.connect(move |_| m.fill()));
        app().set_actions("manage", vec![act(StandardIcon::Add, &tr("Ajouter"), {
            let n = nav.clone();
            move || {
                let _ = n.push("new");
            }
        })]);
        me.fill();
        (root, me)
    }

    fn refresh(self: &Rc<Self>) {
        let m = self.clone();
        self.people.load(move || m.fill());
    }

    fn go(&self, g: &mut kit::Group, icon: StandardIcon, title: &str, detail: &str, route: String) {
        let n = self.nav.clone();
        g.go(icon, title, detail, move || {
            let _ = n.push(&route);
        });
    }

    fn fill(self: &Rc<Self>) {
        self.rows.clear();
        let tree = app().tree().unwrap_or_default();
        let ix = Index::new(&tree);
        let q = self.search.borrow().clone();
        let mut g = kit::Group::new();
        if !q.is_empty() {
            let mut l: Vec<&Node> = tree.nodes.iter().filter(|n| n.name().to_lowercase().contains(&q)).collect();
            l.sort_by(|a, b| crate::model::kind_rank(a.kind).cmp(&crate::model::kind_rank(b.kind)).then_with(|| format::cmp_names(&a.name(), &b.name())));
            for n in l.iter().take(FOUND) {
                let place = ix.path_text(n.id);
                let detail = if place.is_empty() { n.kind.label() } else { format!("{}, {place}", n.kind.label()) };
                self.go(&mut g, n.kind.icon(), &n.name(), &detail, route_of(n));
            }
            if l.is_empty() {
                g.info(StandardIcon::Search, &tr("Aucun élément ne correspond"), "");
            }
            self.rows.add_widget(&g.build());
            if l.len() > FOUND {
                self.rows.add_widget(&ui::dim(&tr1("Encore {0} : précise la recherche.", l.len() - FOUND)));
            }
            return;
        }
        let count = tree.nodes.iter().filter(|n| n.kind == RoomKind::Device).count();
        let mut detail = tr1("{0} boîtier(s)", count);
        if ix.unattached_devices() > 0 {
            detail = format!("{detail}, {}", tr1("{0} non rattaché(s)", ix.unattached_devices()));
        }
        self.go(&mut g, StandardIcon::Wifi, &tr("Boîtiers"), &detail, "devices".into());
        // Avant la réponse du serveur : la même hauteur de ligne
        let known = |n: Option<usize>, text: &str| n.map_or("…".into(), |n| tr1(text, n));
        let (users, groups) = self.people.counts();
        self.go(&mut g, StandardIcon::User, &tr("Comptes"), &known(users, "{0} compte(s)"), "users".into());
        if app().session().is_some_and(|s| s.admin()) {
            self.go(&mut g, StandardIcon::Users, &tr("Groupes"), &known(groups, "{0} groupe(s)"), "groups".into());
        }
        self.rows.add_widget(&g.build());

        self.rows.add_widget(&kit::section(&tr("Bâtiments")));
        let mut g = kit::Group::new();
        for n in ix.children(None).into_iter().filter(|n| n.kind != RoomKind::Device) {
            self.go(&mut g, n.kind.icon(), &n.name(), &about(&ix, n), route_of(n));
        }
        if g.is_empty() {
            let n = self.nav.clone();
            g.go(StandardIcon::Add, &tr("Ajouter un bâtiment"), &tr("Aucun bâtiment pour le moment."), move || {
                let _ = n.push("new");
            });
        }
        self.rows.add_widget(&g.build());
    }
}

/// L'écran d'un élément : ce qu'il contient, ou la page d'un boîtier.
fn route_of(n: &Node) -> String {
    if n.kind == RoomKind::Device { format!("room/{}", n.id) } else { format!("level/{}", n.id) }
}

/// Ce qu'un élément contient, sa température et sa consigne.
fn about(ix: &Index, n: &Node) -> String {
    let mut l = Vec::new();
    match n.kind {
        RoomKind::Building | RoomKind::Floor => l.push(tr1("{0} salle(s)", ix.rooms_under(n.id).len())),
        RoomKind::Room => l.push(tr1("{0} boîtier(s)", n.devices)),
        RoomKind::Device => {}
    }
    if n.temperature.is_some() {
        l.push(format::with_symbol(n.temperature));
    }
    if let Some(s) = n.setpoint_value() {
        l.push(tr1("consigne {0}°", format::t(Some(s))));
    }
    l.join(", ")
}

// ── Une liste ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    /// Ce que contient un bâtiment, un étage ou une salle.
    Rooms,
    Devices,
    Users,
    Groups,
}

pub struct Manage {
    pub root: Overlay,
    pub nav: Navigator,
    head: Headline,
    list: ListWidget,
    empty: Label,
    view: View,
    /// L'élément dont on voit le contenu.
    inside: Option<i64>,
    /// Une ligne affichée : son identifiant et son contenu sans sélection.
    rows: RefCell<Vec<(i64, ListItem)>>,
    pub selected: RefCell<HashSet<i64>>,
    bar: Option<Card>,
    add: PushButton,
    pub people: people::People,
}

impl Manage {
    fn build(nav: &Navigator, view: View, inside: Option<i64>) -> Rc<Self> {
        let root = Overlay::new();
        let column = VBoxLayout::with_spacing(12);
        let top = VBoxLayout::with_spacing(8);
        kit::clear_of_bars(&top, Margins { left: 16, top: if crate::app::IOS { 8 } else { 0 }, right: 16, bottom: 0 }, true, false);
        let head = Headline::new("", "");
        top.add_widget(&head.root);
        let empty = ui::dim("");
        empty.set_visible(false);
        top.add_widget(&empty);
        column.add_widget(&top);
        let list = ListWidget::new();
        list.set_vexpand(true);
        list.add_native_class("edge-to-edge");
        list.set_margins(Margins { left: 16, top: 0, right: 16, bottom: 0 });
        column.add_widget(&list);
        root.add_widget(&column);

        type Tool = (StandardIcon, String, fn(&Rc<Manage>));
        let mut tools: Vec<Tool> = match view {
            View::Rooms | View::Devices => {
                let mut l: Vec<Tool> = vec![(StandardIcon::Move, tr("Déplacer"), bulk_move), (StandardIcon::Delete, tr("Supprimer"), bulk_delete)];
                // Un boîtier suit sa salle
                if view == View::Rooms {
                    l.insert(0, (StandardIcon::Thermometer, tr("Changer la consigne"), |m| setpoint(m, m.selected.borrow().iter().copied().collect())));
                }
                l
            }
            View::Users => vec![
                (StandardIcon::Shield, tr("Rôle"), people::bulk_role),
                (StandardIcon::Users, tr("Groupes"), people::bulk_groups),
                (StandardIcon::Eye, tr("Accès"), people::bulk_access),
            ],
            View::Groups => Vec::new(),
        };
        if !tools.is_empty() {
            tools.push((StandardIcon::Close, tr("Annuler la sélection"), |m| {
                m.unselect();
            }));
        }
        let buttons: Vec<PushButton> = tools
            .iter()
            .enumerate()
            .map(|(i, (icon, text, _))| {
                let b = ui::icon_button(*icon, text);
                b.set_style(if i == 0 { ButtonStyle::Accent } else { ButtonStyle::Flat });
                b
            })
            .collect();
        let bar = (!buttons.is_empty()).then(|| kit::floating(&buttons));
        if let Some(b) = &bar {
            root.add_widget(b);
        }
        let add = ui::icon_button(StandardIcon::Add, &tr("Ajouter"));
        add.set_style(ButtonStyle::Accent);
        add.add_native_class("fab");
        add.set_alignment(Align::End, Align::End);
        kit::clear_of_bars(&add, Margins { left: 0, top: 0, right: 16, bottom: 12 }, false, true);
        if crate::app::IOS {
            add.set_minimum_size(58, 58);
        }
        root.add_widget(&add);

        let me = Rc::new(Manage {
            root,
            nav: nav.clone(),
            head,
            list,
            empty,
            view,
            inside,
            rows: RefCell::default(),
            selected: RefCell::default(),
            bar,
            add,
            people: people::People::default(),
        });
        me.list.set_accessible_name(&me.title());
        let m = me.clone();
        me.list.current_row_changed().connect(move |i| {
            if let Some(i) = i {
                m.touched(*i);
            }
        });
        let m = me.clone();
        me.list.context_menu_requested().connect(move |(row, _, _)| {
            if let Some(i) = row {
                m.pick(*i);
            }
        });
        let m = me.clone();
        me.add.clicked().connect(move |_| {
            let _ = m.nav.push(&match (m.view, m.inside) {
                (View::Users, _) => "user/new".to_string(),
                (View::Groups, _) => "group/new".into(),
                (_, Some(id)) => format!("new/{id}"),
                _ => "new".into(),
            });
        });
        for (b, (_, _, f)) in buttons.iter().zip(tools) {
            let m = me.clone();
            b.clicked().connect(move |_| f(&m));
        }
        let m = me.clone();
        own(&me.root, app().tree_changed.connect(move |_| m.fill()));
        me.fill();
        me
    }

    fn node(&self) -> Option<Node> {
        let id = self.inside?;
        app().tree()?.nodes.iter().find(|n| n.id == id).cloned()
    }

    fn title(&self) -> String {
        match self.view {
            View::Rooms => self.node().map(|n| n.name()).unwrap_or_default(),
            View::Devices => tr("Boîtiers"),
            View::Users => tr("Comptes"),
            View::Groups => tr("Groupes"),
        }
    }

    fn route(&self) -> String {
        match self.view {
            View::Rooms => format!("level/{}", self.inside.unwrap_or(0)),
            View::Devices => "devices".into(),
            View::Users => "users".into(),
            View::Groups => "groups".into(),
        }
    }

    /// Relit les comptes s'ils sont affichés, et redessine la liste.
    pub fn refresh(self: &Rc<Self>) {
        self.list.set_current_row(None);
        if matches!(self.view, View::Users | View::Groups) {
            let m = self.clone();
            self.people.load(move || m.fill());
        }
        self.fill();
    }

    /// Vrai si une sélection a été abandonnée (le retour s'arrête là).
    pub fn unselect(self: &Rc<Self>) -> bool {
        if self.selected.borrow().is_empty() {
            return false;
        }
        self.selected.borrow_mut().clear();
        self.fill();
        true
    }

    fn fill(self: &Rc<Self>) {
        let rows = match self.view {
            View::Rooms => {
                // Supprimé depuis sa fiche : son écran n'a plus lieu d'être
                if self.node().is_none() {
                    if app().tree().is_some() && self.nav.route().as_deref() == Some(&self.route()) {
                        self.nav.back();
                    }
                    return;
                }
                inside(self.inside)
            }
            View::Devices => devices(),
            View::Users => self.people.user_rows(),
            View::Groups => self.people.group_rows(),
        };
        self.selected.borrow_mut().retain(|id| rows.iter().any(|r| r.0 == *id));
        *self.rows.borrow_mut() = rows;
        self.show();
    }

    fn show(self: &Rc<Self>) {
        let sel = self.selected.borrow().clone();
        let (view, rows) = (self.view, self.rows.borrow());
        let accent = theme::accent_shown();
        let items: Vec<ListItem> = rows
            .iter()
            .map(|(id, x)| if sel.contains(id) { ListItem { icon: Some(StandardIcon::Success), tint: Some(accent), ..x.clone() } } else { x.clone() })
            .collect();
        if self.list.items() != items {
            self.list.set_items(items);
        }
        let n = sel.len();
        let node = self.node();
        if n > 0 {
            self.head.set(&tr1("{0} choisi(s)", n), &tr("Touche d'autres lignes pour les ajouter."));
        } else {
            self.head.set(
                &self.title(),
                &match (view, &node) {
                    (View::Rooms, Some(x)) => {
                        let tree = app().tree().unwrap_or_default();
                        match Index::new(&tree).path_text(x.id) {
                            p if p.is_empty() => x.kind.label(),
                            p => format!("{}, {p}", x.kind.label()),
                        }
                    }
                    (View::Devices, _) => tr1("{0} boîtier(s)", rows.len()),
                    (View::Users, _) if self.people.counts().0.is_some() => tr1("{0} compte(s)", rows.len()),
                    (View::Groups, _) if self.people.counts().1.is_some() => tr1("{0} groupe(s)", rows.len()),
                    _ => tr("Chargement…"),
                },
            );
        }
        let room = node.as_ref().is_some_and(|x| x.kind == RoomKind::Room);
        self.empty.set_text(if room { tr("Aucun boîtier dans cette salle.") } else { tr("Rien ici pour le moment.") });
        self.empty.set_visible(rows.is_empty() && matches!(view, View::Rooms | View::Devices));
        if let Some(b) = &self.bar {
            b.set_visible(n > 0);
        }
        self.add.set_visible(n == 0 && view != View::Devices && !room);
        // La dernière ligne reste lisible au-dessus de la barre
        self.list.set_margins(Margins { left: 16, top: 0, right: 16, bottom: if n > 0 { 84 } else { 0 } });
        app().set_actions(&self.route(), self.actions());
    }

    fn actions(self: &Rc<Self>) -> Vec<Act> {
        let mut l: Vec<Act> = Vec::new();
        if let (View::Rooms, Some(id)) = (self.view, self.inside) {
            let go = |route: String| {
                let n = self.nav.clone();
                move || {
                    let _ = n.push(&route);
                }
            };
            l.push(act(StandardIcon::Edit, &tr("Modifier"), go(format!("element/{id}"))));
            let me = self.clone();
            l.push(more(StandardIcon::Thermometer, &tr("Changer la consigne"), move || setpoint(&me, vec![id])));
            l.push(more(StandardIcon::Chart, &tr("Voir la page"), go(format!("room/{id}"))));
        }
        if self.view == View::Users {
            let me = self.clone();
            l.push(act(StandardIcon::Import, &tr("Importer des utilisateurs"), move || people::import(&me)));
            if crate::invitations::available() {
                let n = self.nav.clone();
                l.push(act(StandardIcon::Mail, &tr("Inviter"), move || {
                    let _ = n.push("invitations");
                }));
            }
        }
        if self.view != View::Groups {
            let me = self.clone();
            l.push(more(StandardIcon::SelectAll, &tr("Tout sélectionner"), move || {
                *me.selected.borrow_mut() = me.rows.borrow().iter().map(|r| r.0).collect();
                me.show();
            }));
        }
        l
    }

    fn pick(self: &Rc<Self>, i: usize) {
        let Some(id) = self.rows.borrow().get(i).map(|r| r.0) else { return };
        if self.view == View::Groups {
            return;
        }
        {
            let mut s = self.selected.borrow_mut();
            if !s.remove(&id) {
                s.insert(id);
            }
        }
        self.show();
    }

    fn touched(self: &Rc<Self>, i: usize) {
        if !self.selected.borrow().is_empty() {
            self.list.set_current_row(None);
            return self.pick(i);
        }
        let Some(id) = self.rows.borrow().get(i).map(|r| r.0) else { return };
        let route = match self.view {
            View::Rooms => app().tree().and_then(|t| t.nodes.iter().find(|n| n.id == id).map(route_of)),
            View::Devices => Some(format!("room/{id}")),
            View::Users => Some(format!("user/{id}")),
            View::Groups => Some(format!("group/{id}")),
        };
        if let Some(r) = route {
            let _ = self.nav.push(&r);
        }
    }
}

/// Le contenu direct d'un élément.
fn inside(id: Option<i64>) -> Vec<(i64, ListItem)> {
    let Some(tree) = app().tree() else { return Vec::new() };
    let ix = Index::new(&tree);
    ix.children(id)
        .into_iter()
        .map(|n| {
            let about = about(&ix, n);
            let about = if about.is_empty() { tr("Aucune mesure") } else { about };
            (n.id, ListItem { title: n.name(), subtitle: Some(about), icon: Some(n.kind.icon()), ..Default::default() })
        })
        .collect()
}

/// Les boîtiers, ceux qui ne sont rattachés à rien d'abord.
fn devices() -> Vec<(i64, ListItem)> {
    let Some(tree) = app().tree() else { return Vec::new() };
    let ix = Index::new(&tree);
    let mut l: Vec<&Node> = tree.nodes.iter().filter(|n| n.kind == RoomKind::Device).collect();
    l.sort_by(|a, b| a.parent_id.is_some().cmp(&b.parent_id.is_some()).then_with(|| format::cmp_names(&ix.path_text(a.id), &ix.path_text(b.id))).then_with(|| format::cmp_names(&a.name(), &b.name())));
    l.iter()
        .map(|n| {
            let path = if n.parent_id.is_none() { tr("Non rattaché") } else { ix.path_text(n.id) };
            let about = match n.temperature {
                Some(t) => format!("{path}, {}", format::with_symbol(Some(t))),
                None => path,
            };
            (n.id, ListItem { title: n.name(), subtitle: Some(about), icon: Some(StandardIcon::Wifi), ..Default::default() })
        })
        .collect()
}

// ── Actions sur la sélection ────────────────────────────────────────────

fn setpoint(m: &Rc<Manage>, ids: Vec<i64>) {
    let Some(tree) = app().tree() else { return };
    let ids: Vec<i64> = ids.into_iter().filter(|id| tree.nodes.iter().any(|n| n.id == *id && n.kind != RoomKind::Device)).collect();
    if ids.is_empty() {
        return app().toast(&tr("Les boîtiers suivent leur salle : choisis un bâtiment, un étage ou une salle."), Tone::Warning);
    }
    let v = VBoxLayout::with_spacing(12);
    let (lo, hi) = app().limits.borrow().as_ref().map(|l| (l.setpoint.min, l.setpoint.max)).unwrap_or((5.0, 30.0));
    let value = NumberField::new(format::for_input(lo), format::for_input(hi), format::setpoint_step());
    value.set_digits(1);
    value.set_value(format::for_input(20.0));
    field(&v, &tr2("{0} ({1})", tr("Consigne"), format::symbol()), &value);
    let force = Rc::new(Cell::new(false));
    let f = force.clone();
    let mut g = kit::Group::new();
    g.switch(None, &tr("Remplacer aussi celles des éléments contenus"), "", false, move |on| f.set(on));
    v.add_widget(&g.build());
    let m = m.clone();
    kit::dialog(&tr1("Consigne pour {0} élément(s)", ids.len()), &v, &tr("Envoyer"), move || {
        let (ids, force, m) = (ids.clone(), force.get(), m.clone());
        let celsius = (format::input_to_celsius(value.value()) * 10.0).round() / 10.0;
        call(
            move |a| {
                let (mut devices, mut fails) = (0, Vec::new());
                for id in &ids {
                    let r: SetpointSending = a.put(&format!("/climate/{id}/setpoint"), &json!({ "value": celsius, "force": force }))?;
                    devices += r.devices.len();
                    fails.extend(r.failures.into_iter().filter_map(|f| f.name));
                }
                Ok((ids.len(), devices, fails))
            },
            move |(n, devices, fails)| {
                let mut t = format!("{}, {}", tr2("Consigne de {0} pour {1} élément(s)", format::with_symbol(Some(celsius)), n), tr1("envoyée à {0} boîtier(s)", devices));
                if !fails.is_empty() {
                    t += &format!(". {}", tr1("Non transmise à : {0}", fails.join(", ")));
                }
                app().toast(&t, if fails.is_empty() { Tone::Success } else { Tone::Warning });
                m.unselect();
                app().reload_tree();
            },
        );
        true
    });
}

fn bulk_move(m: &Rc<Manage>) {
    let Some(tree) = app().tree() else { return };
    let ix = Index::new(&tree);
    let ids: Vec<i64> = m.selected.borrow().iter().copied().collect();
    let kinds: HashSet<RoomKind> = ids.iter().filter_map(|i| ix.get(*i)).map(|n| n.kind).collect();
    let mut places: Vec<(Option<i64>, String)> = tree
        .nodes
        .iter()
        .filter(|t| !ids.contains(&t.id) && kinds.iter().all(|k| k.parents().contains(&t.kind)))
        .map(|t| (Some(t.id), full(&ix, t)))
        .collect();
    places.sort_by(|a, b| format::cmp_names(&a.1, &b.1));
    places.insert(0, (None, tr("Aucun (à la racine)")));
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&if places.len() == 1 { tr("Aucun emplacement ne convient à toute la sélection.") } else { tr("Ce qu'ils contiennent les suit.") }));
    let to = Rc::new(Cell::new(None));
    let t = to.clone();
    field(&v, &tr("Dans"), &kit::combo(&places, &None, move |x| t.set(x)));
    let m = m.clone();
    kit::dialog(&tr1("Déplacer {0} élément(s)", ids.len()), &v, &tr("Déplacer"), move || {
        let (ids, to, m) = (ids.clone(), to.get(), m.clone());
        call(
            move |a| {
                for id in &ids {
                    a.put::<_, Node>(&format!("/hierarchy/elements/{id}/parent"), &json!({ "parentId": to }))?;
                }
                Ok(ids.len())
            },
            move |n| {
                app().toast(&tr1("{0} élément(s) déplacé(s)", n), Tone::Success);
                m.unselect();
                app().reload_tree();
            },
        );
        true
    });
}

fn bulk_delete(m: &Rc<Manage>) {
    let ids: Vec<i64> = m.selected.borrow().iter().copied().collect();
    let m = m.clone();
    ui::confirm(
        &tr1("Supprimer {0} élément(s) ?", ids.len()),
        &tr("Ce qu'ils contiennent devient non rattaché ; les mesures des boîtiers supprimés le sont aussi."),
        &tr("Supprimer"),
        true,
        move || {
            let (ids, m) = (ids.clone(), m.clone());
            call(
                move |a| {
                    for id in &ids {
                        a.delete::<Value>(&format!("/rooms/{id}"))?;
                    }
                    Ok(ids.len())
                },
                move |n| {
                    app().toast(&tr1("{0} élément(s) supprimé(s)", n), Tone::Neutral);
                    m.unselect();
                    app().reload_tree();
                },
            )
        },
    );
}

fn full(ix: &Index, n: &Node) -> String {
    match ix.path_text(n.id) {
        p if p.is_empty() => n.name(),
        p => format!("{p} › {}", n.name()),
    }
}

// ── Fiche d'un élément ──────────────────────────────────────────────────

/// Modifier un élément, ou en ajouter un (dans `inside`, s'il est donné).
fn element(nav: &Navigator, id: Option<i64>, inside: Option<i64>) -> ScrollArea {
    let tree = app().tree().unwrap_or_default();
    let ix = Index::new(&tree);
    let node = id.and_then(|i| ix.get(i)).cloned();
    let (root, body) = page(&node.as_ref().map(Node::name).unwrap_or_else(|| tr("Ajouter")), &node.as_ref().map(|n| n.kind.label()).unwrap_or_default());
    let v = VBoxLayout::with_spacing(16);
    body.add_widget(&v);
    let within = inside.and_then(|i| ix.get(i)).map(|n| n.kind);
    let kinds: Vec<RoomKind> = match (&node, within) {
        (Some(n), _) => vec![n.kind],
        (None, Some(k)) => k.children().iter().copied().filter(|k| *k != RoomKind::Device).collect(),
        _ => vec![RoomKind::Building, RoomKind::Floor, RoomKind::Room],
    };
    let kind = Rc::new(Cell::new(*kinds.last().unwrap_or(&RoomKind::Room)));
    let name = LineEdit::new();
    let parent = ComboBox::new(&[]);
    let parents = Rc::new(RefCell::new(Vec::<Option<i64>>::new()));
    let fill = {
        let (parent, parents, tree, kind) = (parent.clone(), parents.clone(), tree.clone(), kind.clone());
        let now = node.as_ref().map(|n| n.parent_id).unwrap_or(inside);
        Rc::new(move || {
            let ix = Index::new(&tree);
            let allowed = kind.get().parents();
            let mut l: Vec<(String, Option<i64>)> = tree.nodes.iter().filter(|n| allowed.contains(&n.kind) && Some(n.id) != id).map(|n| (full(&ix, n), Some(n.id))).collect();
            l.sort_by(|a, b| format::cmp_names(&a.0, &b.0));
            l.insert(0, (tr("Aucun (à la racine)"), None));
            parent.set_items(&l.iter().map(|x| x.0.as_str()).collect::<Vec<_>>());
            parent.set_current_index(Some(l.iter().position(|x| x.1 == now).unwrap_or(0)));
            *parents.borrow_mut() = l.into_iter().map(|x| x.1).collect();
        })
    };
    if node.is_none() && kinds.len() > 1 {
        let (k, f) = (kind.clone(), fill.clone());
        let l: Vec<(RoomKind, String)> = kinds.iter().map(|k| (*k, k.label())).collect();
        v.add_widget(&kit::choice(&l, &kind.get(), move |x| {
            k.set(x);
            f();
        }));
    }
    name.set_text(node.as_ref().map(Node::name).unwrap_or_default());
    name.set_keyboard(KeyboardInput::Text, ReturnKey::Done);
    field(&v, &tr("Nom"), &name);
    fill();
    field(&v, &tr("Dans"), &parent);
    let save = kit::main_button(&tr("Enregistrer"));
    v.add_widget(&save);
    let n = nav.clone();
    save.clicked().connect(move |_| {
        let text = name.text().trim().to_string();
        if text.is_empty() {
            return app().toast(&tr("Donne-lui un nom"), Tone::Warning);
        }
        let p = parent.current_index().and_then(|i| parents.borrow().get(i).copied()).flatten();
        let (k, n) = (kind.get(), n.clone());
        call(
            move |a| match id {
                Some(id) => a.put::<_, Node>(&format!("/hierarchy/elements/{id}"), &json!({ "name": text, "parentId": p })),
                None => a.post::<_, Node>("/hierarchy/elements", &ElementRequest { kind: k, name: text, parent_id: p }),
            },
            move |_| {
                app().toast(&tr("Enregistré"), Tone::Success);
                app().reload_tree();
                n.back();
            },
        );
    });
    let Some(node) = node else { return root };
    let mut g = kit::Group::new();
    if node.kind != RoomKind::Device {
        let (n, id) = (nav.clone(), node.id);
        g.go(StandardIcon::Chart, &tr("Voir la page"), &tr("Température, consigne et courbe"), move || {
            let _ = n.push(&format!("room/{id}"));
        });
        if node.kind != RoomKind::Room {
            let (n, id) = (nav.clone(), node.id);
            g.go(StandardIcon::Add, &tr("Ajouter dedans"), "", move || {
                let _ = n.push(&format!("new/{id}"));
            });
        }
    }
    let n = nav.clone();
    g.go(StandardIcon::Delete, &tr("Supprimer"), &tr("Son historique est supprimé ; ce qu'il contient est gardé."), move || {
        let (n, id) = (n.clone(), node.id);
        ui::confirm(&tr1("Supprimer {0} ?", node.name()), &tr("Son historique est supprimé ; ce qu'il contient est gardé mais n'est plus rattaché."), &tr("Supprimer"), true, move || {
            let n = n.clone();
            call(move |a| a.delete::<Value>(&format!("/rooms/{id}")), move |_| {
                app().toast(&tr("Supprimé"), Tone::Neutral);
                app().reload_tree();
                n.back();
            });
        });
    });
    body.add_widget(&g.build());
    root
}
