//! Gérer (administrateurs et gestionnaires) : salles, boîtiers, comptes et
//! groupes. Un appui long sélectionne plusieurs lignes ; une barre flottante
//! propose alors ce qu'on peut en faire.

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

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("manage", move |_| {
        let m = Manage::build(&n);
        let m2 = m.clone();
        // De retour d'une fiche : à jour, et la même ligne se touche à nouveau
        Screen::new(tr("Gérer"), &m.root).on_appear(move || m2.refresh()).on_back({
            let m = m.clone();
            move || m.unselect()
        })
    });
    crate::room::register(&nav);
    people::register(&nav);
    let _ = nav.push("manage");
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

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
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
    view: Cell<View>,
    /// Une ligne affichée : son identifiant et son contenu sans sélection.
    rows: RefCell<Vec<(i64, ListItem)>>,
    pub selected: RefCell<HashSet<i64>>,
    bars: [(View, Card); 2],
    add: PushButton,
    pub people: people::People,
}

impl Manage {
    fn build(nav: &Navigator) -> Rc<Self> {
        let root = Overlay::new();
        let column = VBoxLayout::with_spacing(12);
        let top = VBoxLayout::with_spacing(8);
        kit::clear_of_bars(&top, Margins { left: 16, top: if crate::app::IOS { 8 } else { 0 }, right: 16, bottom: 0 }, true, false);
        let head = Headline::new(&tr("Gérer"), "");
        top.add_widget(&head.root);
        column.add_widget(&top);
        let list = ListWidget::new();
        list.set_accessible_name(&tr("Gérer"));
        list.set_vexpand(true);
        list.add_native_class("edge-to-edge");
        list.set_margins(Margins { left: 16, top: 0, right: 16, bottom: 0 });
        column.add_widget(&list);
        root.add_widget(&column);

        let tool = |icon, text: &str, style| {
            let b = ui::icon_button(icon, text);
            b.set_style(style);
            b
        };
        let rooms = [
            tool(StandardIcon::Thermometer, &tr("Changer la consigne"), ButtonStyle::Accent),
            tool(StandardIcon::Move, &tr("Déplacer"), ButtonStyle::Flat),
            tool(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Flat),
            tool(StandardIcon::Close, &tr("Annuler la sélection"), ButtonStyle::Flat),
        ];
        let users = [
            tool(StandardIcon::Shield, &tr("Rôle"), ButtonStyle::Accent),
            tool(StandardIcon::Users, &tr("Groupes"), ButtonStyle::Flat),
            tool(StandardIcon::Eye, &tr("Accès"), ButtonStyle::Flat),
            tool(StandardIcon::Close, &tr("Annuler la sélection"), ButtonStyle::Flat),
        ];
        let bars = [(View::Rooms, kit::floating(&rooms)), (View::Users, kit::floating(&users))];
        bars.iter().for_each(|b| {
            root.add_widget(&b.1);
        });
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
            view: Cell::new(View::Rooms),
            rows: RefCell::default(),
            selected: RefCell::default(),
            bars,
            add,
            people: people::People::default(),
        });
        let mut views = vec![(View::Rooms, tr("Salles")), (View::Devices, tr("Boîtiers"))];
        let admin = app().session().is_some_and(|s| s.admin());
        views.push((View::Users, tr("Comptes")));
        if admin {
            views.push((View::Groups, tr("Groupes")));
        }
        let m = me.clone();
        top.add_widget(&kit::choice(&views, &View::Rooms, move |v| {
            m.view.set(v);
            m.selected.borrow_mut().clear();
            m.refresh();
        }));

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
            let _ = m.nav.push(match m.view.get() {
                View::Rooms | View::Devices => "new",
                View::Users => "user/new",
                View::Groups => "group/new",
            });
        });
        for (i, f) in [bulk_setpoint as fn(&Rc<Manage>), bulk_move, bulk_delete, |m| {
            m.unselect();
        }]
        .into_iter()
        .enumerate()
        {
            let m = me.clone();
            rooms[i].clicked().connect(move |_| f(&m));
        }
        for (i, f) in [people::bulk_role as fn(&Rc<Manage>), people::bulk_groups, people::bulk_access, |m| {
            m.unselect();
        }]
        .into_iter()
        .enumerate()
        {
            let m = me.clone();
            users[i].clicked().connect(move |_| f(&m));
        }
        let m = me.clone();
        own(&me.root, app().tree_changed.connect(move |_| m.fill()));
        me.fill();
        me
    }

    /// Relit les comptes s'ils sont affichés, et redessine la liste.
    pub fn refresh(self: &Rc<Self>) {
        self.list.set_current_row(None);
        if matches!(self.view.get(), View::Users | View::Groups) {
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
        let rows = match self.view.get() {
            View::Rooms => rooms(),
            View::Devices => devices(),
            View::Users => self.people.user_rows(),
            View::Groups => self.people.group_rows(),
        };
        *self.rows.borrow_mut() = rows;
        self.show();
    }

    fn show(self: &Rc<Self>) {
        let sel = self.selected.borrow().clone();
        let (view, rows) = (self.view.get(), self.rows.borrow());
        let accent = theme::accent_shown();
        let items: Vec<ListItem> = rows
            .iter()
            .map(|(id, x)| if sel.contains(id) { ListItem { icon: Some(StandardIcon::Success), tint: Some(accent), ..x.clone() } } else { x.clone() })
            .collect();
        if self.list.items() != items {
            self.list.set_items(items);
        }
        let n = sel.len();
        if n > 0 {
            self.head.set(&tr1("{0} choisi(s)", n), &tr("Touche d'autres lignes pour les ajouter."));
        } else {
            self.head.set(
                &tr("Gérer"),
                &match view {
                    View::Rooms => tr1("{0} bâtiments, étages et salles", rows.len()),
                    View::Devices => tr1("{0} boîtiers", rows.len()),
                    View::Users => tr1("{0} compte(s)", rows.len()),
                    View::Groups => tr1("{0} groupe(s)", rows.len()),
                },
            );
        }
        for (v, b) in &self.bars {
            b.set_visible(n > 0 && (*v == view || (*v == View::Rooms && view == View::Devices)));
        }
        self.add.set_visible(n == 0 && view != View::Devices);
        // La dernière ligne reste lisible au-dessus de la barre
        self.list.set_margins(Margins { left: 16, top: 0, right: 16, bottom: if n > 0 { 84 } else { 0 } });
        let me = self.clone();
        let mut l: Vec<Act> = Vec::new();
        if view == View::Users {
            l.push(act(StandardIcon::Import, &tr("Importer des utilisateurs"), move || people::import(&me)));
        }
        let me = self.clone();
        l.push(more(StandardIcon::SelectAll, &tr("Tout sélectionner"), move || {
            if me.view.get() != View::Groups {
                *me.selected.borrow_mut() = me.rows.borrow().iter().map(|r| r.0).collect();
                me.show();
            }
        }));
        app().set_actions("manage", l);
    }

    fn pick(self: &Rc<Self>, i: usize) {
        let Some(id) = self.rows.borrow().get(i).map(|r| r.0) else { return };
        if self.view.get() == View::Groups {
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
        let _ = self.nav.push(&match self.view.get() {
            View::Rooms => format!("element/{id}"),
            View::Devices => format!("room/{id}"),
            View::Users => format!("user/{id}"),
            View::Groups => format!("group/{id}"),
        });
    }
}

fn rooms() -> Vec<(i64, ListItem)> {
    let Some(tree) = app().tree() else { return Vec::new() };
    let ix = Index::new(&tree);
    fn walk(ix: &Index, parent: Option<i64>, depth: u32, out: &mut Vec<(i64, ListItem)>) {
        for n in ix.children(parent).into_iter().filter(|n| n.kind != RoomKind::Device) {
            let mut about = vec![n.kind.label()];
            if let Some(s) = n.setpoint_value() {
                about.push(tr1("consigne {0}°", format::t(Some(s))));
            }
            if n.kind == RoomKind::Room && n.devices > 0 {
                about.push(tr1("{0} boîtier(s)", n.devices));
            }
            out.push((n.id, ListItem { title: n.name(), subtitle: Some(about.join(", ")), icon: Some(n.kind.icon()), indent: depth, ..Default::default() }));
            walk(ix, Some(n.id), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(&ix, None, 0, &mut out);
    out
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

fn bulk_setpoint(m: &Rc<Manage>) {
    let Some(tree) = app().tree() else { return };
    let ids: Vec<i64> = m.selected.borrow().iter().copied().filter(|id| tree.nodes.iter().any(|n| n.id == *id && n.kind != RoomKind::Device)).collect();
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
