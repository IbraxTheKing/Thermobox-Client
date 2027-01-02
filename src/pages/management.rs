//! Gérer : les salles et les boîtiers et, pour un administrateur, les
//! utilisateurs (rôle, accès, groupes, mot de passe provisoire, import d'un
//! fichier) et les groupes. Les quatre listes ont la même forme (`table.rs`).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{
    Access, Group, GroupRequest, ImportCheck, ImportOptions, ImportResult, ImportSession, Node, ProvisionalPassword, RoomKind,
    SetpointSending, User, UserChanges, UserRole,
};
use crate::app::OrToast;
use crate::app::{app, call, request, Any, Page};
use crate::colors::RoomState;
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::Index;
use crate::pages::rooms::element_dialog;
use crate::pages::room::setpoint_bounds;
use crate::table::{self, column, item, Cell, Column, Row, MEDIUM, WIDE};
use crate::ui;

/// Les quatre listes ; un gestionnaire n'a que les deux premières.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Rooms,
    Devices,
    Users,
    Groups,
}

const TABS: [Tab; 4] = [Tab::Rooms, Tab::Devices, Tab::Users, Tab::Groups];

/// Ce qu'on garde des salles et des boîtiers.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    State(RoomState),
    /// Loin de sa consigne.
    ToHandle,
    OwnSetpoint,
    Inherited,
    NoSetpoint,
    /// Boîtier rattaché à rien.
    Loose,
}

#[derive(Default)]
struct Filters {
    kind: Option<RoomKind>,
    building: Option<i64>,
    keep: Option<Keep>,
    role: Option<UserRole>,
}

pub struct Management {
    root: ScrollArea,
    _view: View,
    tabs: SegmentedControl,
    actions: HBoxLayout,
    /// Recherche et filtres (refaits quand on change d'onglet).
    top: VBoxLayout,
    /// Le nombre de lignes et les filtres, ou ce qu'on fait de la sélection :
    /// à la même place, pour que la liste ne bouge pas.
    bar: RefCell<Option<Bar>>,
    list: VBoxLayout,
    tab: std::cell::Cell<Tab>,
    search: RefCell<String>,
    filters: RefCell<Filters>,
    /// Page affichée (0 : la première).
    shown: std::cell::Cell<usize>,
    selection: Rc<RefCell<BTreeSet<i64>>>,
    user_selection: Rc<RefCell<BTreeSet<i64>>>,
    users: RefCell<Vec<User>>,
    /// Lus pour les seuls utilisateurs affichés.
    accesses: RefCell<HashMap<i64, Access>>,
    asked: RefCell<HashSet<i64>>,
    groups: RefCell<Vec<Group>>,
    loaded: std::cell::Cell<bool>,
}

struct Bar {
    filters: HBoxLayout,
    count: Label,
    chosen: HBoxLayout,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Management>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Management> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

pub fn build() {
    let view = crate::views::view(nativeui::include_ui!("ui/views/management.nuiv"));
    let root: ScrollArea = view.get("root");
    let actions: HBoxLayout = view.get("actions");
    let tabs: SegmentedControl = view.get("tabs");
    let body: VBoxLayout = view.get("body");
    let (top, list) = (VBoxLayout::with_spacing(10), VBoxLayout::with_spacing(10));
    body.add_widget(&top);
    body.add_widget(&list);
    let me = Rc::new(Management {
        root,
        _view: view,
        tabs,
        actions,
        top,
        bar: RefCell::new(None),
        list,
        tab: std::cell::Cell::new(Tab::Rooms),
        search: RefCell::default(),
        filters: RefCell::default(),
        shown: std::cell::Cell::new(0),
        selection: Rc::default(),
        user_selection: Rc::default(),
        users: RefCell::default(),
        accesses: RefCell::default(),
        asked: RefCell::default(),
        groups: RefCell::default(),
        loaded: std::cell::Cell::new(false),
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    me.tabs.current_index_changed().connect(|i| {
        let p = page();
        let t = TABS[i.unwrap_or(0).min(3)];
        if p.tab.replace(t) != t {
            p.search.borrow_mut().clear();
            *p.filters.borrow_mut() = Filters::default();
            p.shown.set(0);
            p.render();
            Animation::new(&p.list).duration(durations::FAST).opacity(0.0, 1.0).start();
        }
    });
    table::follow(&app().win, || {
        let me = page();
        if me.bar.borrow().is_some() {
            me.render_list();
        }
    });
    app().register("management", &tr("Gérer"), &me.root, me.clone());
}

fn admin() -> bool {
    app().session().is_some_and(|s| s.admin())
}

impl Page for Management {
    fn show(&self, arg: Option<i64>) {
        let names = [tr("Salles"), tr("Boîtiers"), tr("Utilisateurs"), tr("Groupes")];
        let n = if admin() { 4 } else { 2 };
        self.tabs.set_items(&names[..n].iter().map(String::as_str).collect::<Vec<_>>());
        if let Some(t) = arg {
            self.tab.set(TABS[(t.max(0) as usize).min(3)]);
        }
        let i = TABS.iter().position(|t| *t == self.tab.get()).filter(|i| *i < n).unwrap_or(0);
        self.tab.set(TABS[i]);
        self.tabs.set_current_index(Some(i));
        self.accesses.borrow_mut().clear();
        self.asked.borrow_mut().clear();
        self.render();
        if self.people() {
            self.load_access();
        }
    }
    fn refresh(&self) {
        // Salles et boîtiers suivent l'arbre.
        if !self.people() {
            if self.bar.borrow().is_none() {
                self.render();
            } else {
                self.render_list();
            }
        }
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Gérer"))
    }
}

/// Une liste de choix de largeur fixe, qui change un filtre.
fn choice<T: Copy + PartialEq + 'static>(options: Vec<(Option<T>, String)>, now: Option<T>, name: &str, set: impl Fn(&mut Filters, Option<T>) + 'static) -> ComboBox {
    let c = ComboBox::new(&options.iter().map(|o| o.1.as_str()).collect::<Vec<_>>());
    c.set_current_index(options.iter().position(|o| o.0 == now).or(Some(0)));
    c.set_fixed_width(150);
    c.set_accessible_name(name);
    c.current_index_changed().connect(move |i| {
        let p = page();
        set(&mut p.filters.borrow_mut(), i.and_then(|i| options.get(i)).and_then(|o| o.0));
        p.shown.set(0);
        p.render_list();
    });
    c
}

impl Management {
    fn people(&self) -> bool {
        matches!(self.tab.get(), Tab::Users | Tab::Groups)
    }

    /// Ce qui est coché dans l'onglet affiché.
    fn chosen(&self) -> &Rc<RefCell<BTreeSet<i64>>> {
        if self.people() {
            &self.user_selection
        } else {
            &self.selection
        }
    }

    fn unselect(&self) {
        self.chosen().borrow_mut().clear();
        self.render_list();
    }

    /// Tout l'onglet : boutons, recherche, filtres, liste.
    fn render(&self) {
        let tab = self.tab.get();
        self.actions.clear();
        self.top.clear();
        *self.bar.borrow_mut() = None;
        if admin() {
            let add = |icon, text: &str, style, f: fn()| {
                let b = ui::button(icon, text, style);
                b.clicked().connect(move |_| f());
                self.actions.add_widget(&b);
                b
            };
            match tab {
                Tab::Rooms => {
                    add(StandardIcon::Add, &tr("Nouvel élément"), ButtonStyle::Accent, || element_dialog(None, None, None));
                }
                Tab::Devices => {}
                Tab::Users => {
                    if crate::invitations::available() {
                        let b = add(StandardIcon::Mail, &tr("Inviter"), ButtonStyle::Tonal, invitations_dialog);
                        b.set_tool_tip(&tr("Donner un code à une personne qui créera elle-même son compte"));
                    }
                    let b = add(StandardIcon::Import, &tr("Importer"), ButtonStyle::Tonal, import_dialog);
                    b.set_tool_tip(&tr("Importer des utilisateurs d'un fichier Excel ou CSV"));
                    add(StandardIcon::AddUser, &tr("Nouvel utilisateur"), ButtonStyle::Accent, || user_dialog(None));
                }
                Tab::Groups => {
                    add(StandardIcon::Add, &tr("Nouveau groupe"), ButtonStyle::Accent, || group_dialog(None, Vec::new()));
                }
            }
        }
        let search = LineEdit::search();
        search.set_placeholder_text(&match tab {
            Tab::Rooms => tr("Rechercher un bâtiment, un étage, une salle…"),
            Tab::Devices => tr("Rechercher un boîtier ou sa salle…"),
            Tab::Users => tr("Rechercher un utilisateur…"),
            Tab::Groups => tr("Rechercher un groupe ou un membre…"),
        });
        search.set_text(self.search.borrow().clone());
        search.text_changed().connect(|t| {
            let p = page();
            *p.search.borrow_mut() = t.clone();
            p.shown.set(0);
            p.render_list();
        });
        self.top.add_widget(&search);

        // Une ligne de hauteur constante
        let line = HBoxLayout::with_spacing(8);
        line.set_minimum_size(0, 40);
        let count = ui::text("", "dim");
        count.set_word_wrap(false);
        count.set_hexpand(true);
        count.set_valign(Align::Center);
        let filters = HBoxLayout::with_spacing(8);
        filters.set_hexpand(true);
        filters.set_valign(Align::Center);
        filters.add_widget(&count);
        let f = self.filters.borrow();
        if !self.people() {
            let tree = app().tree().unwrap_or_default();
            if tab == Tab::Rooms {
                let mut kinds = vec![(None, tr("Tous les types"))];
                kinds.extend([RoomKind::Building, RoomKind::Floor, RoomKind::Room].map(|k| (Some(k), k.label())));
                filters.add_widget(&choice(kinds, f.kind, &tr("Type"), |f, v| f.kind = v));
            }
            let mut places = vec![(None, tr("Tous les bâtiments"))];
            places.extend(Index::new(&tree).buildings().into_iter().map(|b| (Some(b.id), b.name())));
            filters.add_widget(&choice(places, f.building, &tr("Bâtiment"), |f, v| f.building = v));
            let mut keep = vec![(None, if tab == Tab::Rooms { tr("Tous les états") } else { tr("Tous les boîtiers") })];
            if tab == Tab::Rooms {
                keep.push((Some(Keep::ToHandle), tr("Loin de la consigne")));
                keep.extend([RoomState::Stable, RoomState::Heating, RoomState::TooHot, RoomState::Unknown].map(|s| (Some(Keep::State(s)), s.label())));
                keep.push((Some(Keep::OwnSetpoint), tr("Consigne propre")));
                keep.push((Some(Keep::Inherited), tr("Consigne héritée")));
                keep.push((Some(Keep::NoSetpoint), tr("Sans consigne")));
            } else {
                keep.push((Some(Keep::Loose), tr("Non rattachés")));
            }
            filters.add_widget(&choice(keep, f.keep, &tr("État"), |f, v| f.keep = v));
        } else if tab == Tab::Users {
            let mut roles = vec![(None, tr("Tous les rôles"))];
            roles.extend(UserRole::ALL.map(|r| (Some(r), r.label())));
            filters.add_widget(&choice(roles, f.role, &tr("Rôle"), |f, v| f.role = v));
        }
        drop(f);
        line.add_widget(&filters);
        let chosen = HBoxLayout::with_spacing(8);
        chosen.set_hexpand(true);
        chosen.set_valign(Align::Center);
        chosen.set_visible(false);
        line.add_widget(&chosen);
        self.top.add_widget(&line);
        *self.bar.borrow_mut() = Some(Bar { filters, count, chosen });
        self.render_list();
        if self.people() && !self.loaded.get() {
            self.load_access();
        }
    }

    /// La liste seule, et la ligne au-dessus.
    fn render_list(&self) {
        self.list.clear();
        let tab = self.tab.get();
        if (self.people() && !self.loaded.get()) || (!self.people() && app().tree().is_none()) {
            self.list.add_widget(&ui::loading(&tr("Chargement…")));
            return;
        }
        let (first, columns, rows) = match tab {
            Tab::Rooms => self.room_rows(),
            Tab::Devices => self.device_rows(),
            Tab::Users => self.user_rows(),
            Tab::Groups => self.group_rows(),
        };
        self.render_bar(rows.len());
        if rows.is_empty() {
            let (icon, title, text) = match tab {
                Tab::Rooms => (StandardIcon::Search, tr("Aucun élément ne correspond"), String::new()),
                Tab::Devices => (StandardIcon::Wifi, tr("Aucun boîtier"), String::new()),
                Tab::Users => (StandardIcon::Users, tr("Aucun utilisateur ne correspond"), String::new()),
                Tab::Groups => (StandardIcon::Users, tr("Aucun groupe"), tr("Un groupe donne les mêmes accès à plusieurs personnes.")),
            };
            self.list.add_widget(&ui::empty_state(icon, &title, &text));
            return;
        }
        let shown = self.shown.get().min((rows.len() - 1) / table::PER_PAGE);
        self.shown.set(shown);
        let ids: Vec<i64> = rows.iter().skip(shown * table::PER_PAGE).take(table::PER_PAGE).map(|r| r.id).collect();
        self.list.add_widget(&table::table(&columns, rows, &first, self.chosen(), shown, || page().render_list(), |p| {
            let me = page();
            me.shown.set(p);
            me.render_list();
            me.root.scroll_to(0.0);
        }));
        if tab == Tab::Users {
            self.load_shown_accesses(ids);
        }
    }

    fn render_bar(&self, count: usize) {
        let bar = self.bar.borrow();
        let Some(b) = bar.as_ref() else { return };
        b.count.set_text(&match self.tab.get() {
            Tab::Rooms => format::plural(count, &tr("élément"), &tr("éléments")),
            Tab::Devices => format::plural(count, &tr("boîtier"), &tr("boîtiers")),
            Tab::Users => format::plural(count, &tr("utilisateur"), &tr("utilisateurs")),
            Tab::Groups => format::plural(count, &tr("groupe"), &tr("groupes")),
        });
        // Ce qui n'existe plus n'est plus coché.
        match self.people() {
            true => {
                let ids: HashSet<i64> = self.users.borrow().iter().filter_map(|u| u.id).collect();
                self.user_selection.borrow_mut().retain(|i| ids.contains(i));
            }
            false => {
                let ids: HashSet<i64> = app().tree().map(|t| t.nodes.iter().map(|n| n.id).collect()).unwrap_or_default();
                self.selection.borrow_mut().retain(|i| ids.contains(i));
            }
        }
        let n = self.chosen().borrow().len();
        b.filters.set_visible(n == 0);
        b.chosen.set_visible(n > 0);
        b.chosen.clear();
        if n == 0 {
            return;
        }
        let l = Label::styled(&format::plural(n, &tr("sélectionné"), &tr("sélectionnés")), TextStyle::Strong);
        l.set_hexpand(true);
        l.set_valign(Align::Center);
        b.chosen.add_widget(&l);
        let add = |icon, text: &str, style, f: fn()| {
            let w = ui::button(icon, text, style);
            w.clicked().connect(move |_| f());
            b.chosen.add_widget(&w);
            w
        };
        if self.people() {
            add(StandardIcon::Badge, &tr("Rôle"), ButtonStyle::Tonal, bulk_role);
            let w = add(StandardIcon::Eye, &tr("Tout voir"), ButtonStyle::Tonal, || bulk_access(false));
            w.set_tool_tip(&tr("Ils voient tout ThermoBox"));
            let w = add(StandardIcon::EyeOff, &tr("Restreindre"), ButtonStyle::Tonal, || bulk_access(true));
            w.set_tool_tip(&tr("Ils ne voient que leurs accès et ceux de leurs groupes"));
            let w = add(StandardIcon::Users, &tr("Grouper"), ButtonStyle::Tonal, || group_dialog(None, page().user_selection.borrow().iter().copied().collect()));
            w.set_tool_tip(&tr("Nouveau groupe avec eux"));
        } else {
            if self.tab.get() == Tab::Rooms {
                add(StandardIcon::Sliders, &tr("Consigne"), ButtonStyle::Tonal, || bulk_setpoint(page().selection.borrow().iter().copied().collect()));
            }
            if admin() {
                add(StandardIcon::Move, &tr("Déplacer"), ButtonStyle::Tonal, bulk_move);
                add(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Destructive, bulk_delete);
            }
        }
        let close = ui::icon_button(StandardIcon::Close, &tr("Tout décocher"));
        close.clicked().connect(|_| page().unselect());
        b.chosen.add_widget(&close);
    }

    // ── Salles et boîtiers ──────────────────────────────────────────────

    /// Dans l'ordre du bâtiment, ce que gardent la recherche et les filtres.
    fn kept<'a>(&self, ix: &Index<'a>, devices: bool) -> Vec<&'a Node> {
        fn walk<'a>(ix: &Index<'a>, parent: Option<i64>, out: &mut Vec<&'a Node>) {
            for c in ix.children(parent) {
                out.push(c);
                walk(ix, Some(c.id), out);
            }
        }
        let mut all = Vec::new();
        walk(ix, None, &mut all);
        let f = self.filters.borrow();
        let search = self.search.borrow();
        all.retain(|n| {
            if (n.kind == RoomKind::Device) != devices || f.kind.is_some_and(|k| n.kind != k) {
                return false;
            }
            if f.building.is_some_and(|b| n.id != b && !ix.ancestors(n.id).iter().any(|x| x.id == b)) {
                return false;
            }
            let st = RoomState::of(n.temperature, n.setpoint_value());
            let sp = n.setpoint.as_ref();
            let kept = match f.keep {
                None => true,
                Some(Keep::State(s)) => st == s,
                Some(Keep::ToHandle) => n.kind == RoomKind::Room && st.off_setpoint(),
                Some(Keep::OwnSetpoint) => sp.is_some_and(|x| !x.inherited && x.value.is_some()),
                Some(Keep::Inherited) => sp.is_some_and(|x| x.inherited),
                Some(Keep::NoSetpoint) => n.setpoint_value().is_none(),
                Some(Keep::Loose) => n.parent_id.is_none(),
            };
            kept && (search.trim().is_empty() || format::matches(&format!("{} {}", n.name(), ix.path_text(n.id)), &search))
        });
        if devices {
            // Ceux qu'il reste à ranger d'abord
            all.sort_by_key(|n| n.parent_id.is_some());
        }
        all
    }

    fn room_rows(&self) -> (String, Vec<Column>, Vec<Row>) {
        let columns = vec![column(&tr("Température"), 100), column(&tr("Consigne"), 120), column(&tr("Boîtiers"), 60).above(WIDE)];
        let Some(tree) = app().tree() else { return (tr("Nom"), columns, Vec::new()) };
        let ix = Index::new(&tree);
        let admin = admin();
        let can_set = app().session().is_some_and(|s| s.manager());
        let rows = self
            .kept(&ix, false)
            .into_iter()
            .map(|n| {
                let id = n.id;
                let st = RoomState::of(n.temperature, n.setpoint_value());
                let temperature = Cell { tone: n.temperature.map(|_| st.tone()), ..table::cell(format::with_symbol(n.temperature), if n.temperature.is_some() { st.label() } else { String::new() }) };
                let setpoint = match n.setpoint.as_ref() {
                    Some(x) if x.inherited => table::cell(format::with_symbol(n.setpoint_value()), tr1("de {0}", x.source_name.clone().unwrap_or_default())),
                    Some(x) if x.value.is_some() => table::cell(format::with_symbol(n.setpoint_value()), tr("Propre")),
                    _ => table::cell("—", ""),
                };
                let devices = count_devices(&tree, id);
                let mut menu = vec![Some(item("open", StandardIcon::Chart, &tr("Voir la page"), move || app().open_room(id)))];
                if admin {
                    menu.push(None);
                    menu.push(Some(edit_item(n)));
                    if let Some(k) = n.kind.children().iter().copied().find(|k| *k != RoomKind::Device) {
                        menu.push(Some(item("add", StandardIcon::Add, &tr1("Ajouter {0}", k.with_article()), move || element_dialog(None, Some(k), Some(id)))));
                    }
                    menu.push(None);
                    menu.push(Some(delete_item(n)));
                }
                Row {
                    id,
                    icon: Some(n.kind.icon()),
                    title: n.name(),
                    detail: place(&ix, n),
                    badge: (!n.attached && n.kind != RoomKind::Building).then(|| (tr("Non rattaché"), Tone::Warning)),
                    cells: vec![temperature, setpoint, table::cell(if devices > 0 { devices.to_string() } else { "—".into() }, "")],
                    check: true,
                    main: can_set.then(|| item("setpoint", StandardIcon::Sliders, &tr("Régler la consigne"), move || bulk_setpoint(vec![id]))),
                    menu,
                    open: Some(Rc::new(move || app().open_room(id))),
                    ..Row::default()
                }
            })
            .collect();
        (tr("Nom"), columns, rows)
    }

    fn device_rows(&self) -> (String, Vec<Column>, Vec<Row>) {
        let columns = vec![column(&tr("Température"), 100), column(&tr("Dernière mesure"), 130).above(MEDIUM)];
        let Some(tree) = app().tree() else { return (tr("Boîtier"), columns, Vec::new()) };
        let ix = Index::new(&tree);
        let admin = admin();
        let rows = self
            .kept(&ix, true)
            .into_iter()
            .map(|n| {
                let id = n.id;
                let last = n.last_measurement.as_deref().and_then(format::parse_str);
                let mut menu = vec![Some(item("open", StandardIcon::Chart, &tr("Voir la page"), move || app().open_room(id)))];
                if admin {
                    menu.push(None);
                    menu.push(Some(delete_item(n)));
                }
                Row {
                    id,
                    icon: Some(n.kind.icon()),
                    title: n.name(),
                    detail: ix.path_text(id),
                    badge: n.parent_id.is_none().then(|| (tr("Non rattaché"), Tone::Warning)),
                    cells: vec![table::cell(format::with_symbol(n.temperature), ""), table::cell(last.map_or("—".into(), |d| format::ddmm_at_hhmm(Some(d))), "")],
                    check: admin,
                    main: admin.then(|| edit_item(n)),
                    menu,
                    open: Some(Rc::new(move || app().open_room(id))),
                    ..Row::default()
                }
            })
            .collect();
        (tr("Boîtier"), columns, rows)
    }

    // ── Utilisateurs et groupes ─────────────────────────────────────────

    fn load_access(&self) {
        request(
            |a| Ok((a.get::<Vec<User>>("/users", &[])?, a.get::<Vec<Group>>("/groups", &[])?)),
            |r| {
                let p = page();
                match r {
                    Ok((u, g)) => {
                        *p.users.borrow_mut() = u;
                        *p.groups.borrow_mut() = g;
                        p.accesses.borrow_mut().clear();
                        p.asked.borrow_mut().clear();
                        p.loaded.set(true);
                        if p.people() {
                            p.render_list();
                        }
                    }
                    Err(e) => app().error(&e),
                }
            },
        );
    }

    /// Les accès des utilisateurs affichés, pas encore lus : une requête chacun,
    /// donc jamais pour toute la liste.
    fn load_shown_accesses(&self, ids: Vec<i64>) {
        let ids: Vec<i64> = ids.into_iter().filter(|i| self.asked.borrow_mut().insert(*i)).collect();
        if ids.is_empty() {
            return;
        }
        request(
            move |a| Ok(ids.into_iter().filter_map(|i| a.get::<Access>(&format!("/users/{i}/access"), &[]).ok().map(|x| (i, x))).collect::<Vec<_>>()),
            |r| {
                if let Ok(l) = r {
                    let p = page();
                    p.accesses.borrow_mut().extend(l);
                    if p.tab.get() == Tab::Users {
                        p.render_list();
                    }
                }
            },
        );
    }

    fn user_rows(&self) -> (String, Vec<Column>, Vec<Row>) {
        let columns = vec![column(&tr("Rôle"), 110), column(&tr("Accès"), 140).above(MEDIUM), column(&tr("Groupes"), 140).above(WIDE)];
        let me = app().session().and_then(|s| s.user.id);
        let (search, role) = (self.search.borrow().clone(), self.filters.borrow().role);
        let new = ui::arrivals("users", self.users.borrow().iter().filter_map(|u| u.id).map(|i| i.to_string()));
        let (groups, accesses) = (self.groups.borrow(), self.accesses.borrow());
        let rows = self
            .users
            .borrow()
            .iter()
            .filter(|u| role.is_none_or(|r| u.role == Some(r)))
            .filter_map(|u| {
                let id = u.id?;
                let full = format!("{} {}", u.first_name.as_deref().unwrap_or_default(), u.last_name.as_deref().unwrap_or_default()).trim().to_string();
                let detail = [full, u.email.clone().unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                if !search.trim().is_empty() && !format::matches(&format!("{} {detail}", u.username), &search) {
                    return None;
                }
                let is_me = Some(id) == me;
                let access = match accesses.get(&id) {
                    _ if u.role == Some(UserRole::Admin) => tr("Tout ThermoBox"),
                    None => "…".into(),
                    Some(a) if !a.restricted => tr("Tout ThermoBox"),
                    Some(a) if a.elements.is_empty() => tr("Rien"),
                    Some(a) => a.elements.iter().filter_map(|e| e.name.clone()).collect::<Vec<_>>().join(", "),
                };
                let of: Vec<String> = groups.iter().filter(|g| g.members.iter().any(|m| m.id == id)).map(|g| g.name.clone()).collect();
                let (u1, u2, u3, n1, n2) = (u.clone(), u.clone(), u.clone(), u.username.clone(), u.username.clone());
                Some(Row {
                    id,
                    icon: Some(StandardIcon::User),
                    title: u.username.clone(),
                    detail,
                    badge: if is_me {
                        Some((tr("vous"), Tone::Accent))
                    } else {
                        (u.must_change_password == Some(true)).then(|| (tr("Provisoire"), Tone::Warning))
                    },
                    cells: vec![
                        table::cell(u.role.unwrap_or_default().label(), ""),
                        table::cell(access, ""),
                        table::cell(if of.is_empty() { "—".into() } else { of.join(", ") }, ""),
                    ],
                    check: !is_me,
                    new: new.contains(&id.to_string()),
                    main: Some(item("edit", StandardIcon::Edit, &tr("Modifier"), move || user_dialog(Some(u1.clone())))),
                    menu: vec![
                        Some(item("access", StandardIcon::Eye, &tr("Accès…"), move || access_dialog(u2.clone())).enabled(accesses.contains_key(&id))),
                        Some(item("groups", StandardIcon::Users, &tr("Groupes…"), move || user_groups_dialog(u3.clone()))),
                        Some(item("password", StandardIcon::Lock, &tr("Mot de passe provisoire…"), move || provisional(id, n1.clone())).enabled(!is_me)),
                        None,
                        Some(item("delete", StandardIcon::Delete, &tr("Supprimer…"), move || delete_user(id, &n2)).enabled(!is_me)),
                    ],
                    ..Row::default()
                })
            })
            .collect();
        (tr("Utilisateur"), columns, rows)
    }

    fn group_rows(&self) -> (String, Vec<Column>, Vec<Row>) {
        let columns = vec![column(&tr("Membres"), 190), column(&tr("Donne accès à"), 190).above(MEDIUM)];
        let search = self.search.borrow().clone();
        let new = ui::arrivals("groups", self.groups.borrow().iter().map(|g| g.id.to_string()));
        let rows = self
            .groups
            .borrow()
            .iter()
            .filter_map(|g| {
                let members = g.members.iter().filter_map(|m| m.username.clone()).collect::<Vec<_>>().join(", ");
                if !search.trim().is_empty() && !format::matches(&format!("{} {members}", g.name), &search) {
                    return None;
                }
                let elements = g.elements.iter().filter_map(|e| e.name.clone()).collect::<Vec<_>>().join(", ");
                let (g1, id, name) = (g.clone(), g.id, g.name.clone());
                Some(Row {
                    id,
                    icon: Some(StandardIcon::Users),
                    title: g.name.clone(),
                    detail: g.description.clone().unwrap_or_default(),
                    cells: vec![
                        table::cell(format::plural(g.members.len(), &tr("membre"), &tr("membres")), members),
                        table::cell(format::plural(g.elements.len(), &tr("élément"), &tr("éléments")), elements),
                    ],
                    new: new.contains(&id.to_string()),
                    main: Some(item("edit", StandardIcon::Edit, &tr("Modifier"), move || group_dialog(Some(g1.clone()), Vec::new()))),
                    menu: vec![None, Some(item("delete", StandardIcon::Delete, &tr("Supprimer…"), move || delete_group(id, &name)))],
                    ..Row::default()
                })
            })
            .collect();
        (tr("Groupe"), columns, rows)
    }
}

/// « Salle, Bâtiment A › Étage 1 ».
fn place(ix: &Index, n: &Node) -> String {
    match ix.path_text(n.id) {
        p if p.is_empty() => n.kind.label(),
        p => format!("{} · {p}", n.kind.label()),
    }
}

fn edit_item(n: &Node) -> table::Item {
    let n = n.clone();
    item("edit", StandardIcon::Edit, &tr("Renommer ou déplacer"), move || element_dialog(Some(n.clone()), None, None))
}

fn delete_item(n: &Node) -> table::Item {
    let (id, name) = (n.id, n.name());
    item("delete", StandardIcon::Delete, &tr("Supprimer…"), move || {
        let name = name.clone();
        ui::confirm(&tr1("Supprimer « {0} » ?", &name), &tr("Ce qu'il contient devient non rattaché."), &tr("Supprimer"), true, move || {
            let name = name.clone();
            call(
                move |a| a.delete::<serde_json::Value>(&format!("/rooms/{id}")),
                move |_| {
                    app().toast(&tr1("« {0} » supprimé(e)", &name), Tone::Neutral);
                    app().reload_tree();
                },
            )
        });
    })
}

fn delete_user(id: i64, name: &str) {
    let name = name.to_string();
    ui::confirm(&tr1("Supprimer {0} ?", &name), &tr("Le compte et ses accès sont supprimés."), &tr("Supprimer"), true, move || {
        let name = name.clone();
        call(
            move |a| a.delete::<serde_json::Value>(&format!("/users/{id}")),
            move |_| {
                app().toast(&tr1("{0} supprimé", &name), Tone::Neutral);
                page().load_access();
            },
        )
    });
}

fn delete_group(id: i64, name: &str) {
    ui::confirm(&tr1("Supprimer le groupe « {0} » ?", name), &tr("Ses membres perdent les accès qu'il leur donnait."), &tr("Supprimer"), true, move || {
        call(
            move |a| a.delete::<serde_json::Value>(&format!("/groups/{id}")),
            |_| {
                app().toast(&tr("Groupe supprimé"), Tone::Neutral);
                page().load_access();
            },
        )
    });
}

// ── Actions sur les éléments ────────────────────────────────────────────

fn send_setpoints(ids: Vec<i64>, celsius: f64, force: bool) {
    let celsius = (celsius * 10.0).round() / 10.0;
    call(
        move |a| {
            let mut n = 0usize;
            let mut fails = Vec::new();
            for id in &ids {
                match a.put::<_, SetpointSending>(&format!("/climate/{id}/setpoint"), &serde_json::json!({ "value": celsius, "force": force })) {
                    Ok(r) => {
                        n += r.devices.len();
                        fails.extend(r.failures.into_iter().map(|f| f.name.unwrap_or_default()));
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok((ids.len(), n, fails))
        },
        move |(count, devices, fails)| {
            let a = app();
            let title = tr2("Consigne de {0} {1} enregistrée", format::t(Some(celsius)), format::symbol());
            let mut text = format!("{title} — {} · {}", tr1("{0} élément(s)", count), tr1("envoyée à {0} boîtier(s)", devices));
            if !fails.is_empty() {
                text.push_str(&format!(". {}", tr1("Non transmise à : {0}", fails.join(", "))));
            }
            a.toast(&text, if fails.is_empty() { Tone::Success } else { Tone::Warning });
            a.reload_tree();
        },
    );
}

fn bulk_setpoint(ids: Vec<i64>) {
    let tree = app().tree();
    let ids: Vec<i64> = ids
        .into_iter()
        .filter(|id| tree.as_ref().and_then(|t| t.nodes.iter().find(|n| n.id == *id)).map(|n| n.kind != RoomKind::Device).unwrap_or(false))
        .collect();
    if ids.is_empty() {
        app().toast(&tr("Les boîtiers suivent leur salle : choisis un bâtiment, un étage ou une salle."), Tone::Warning);
        return;
    }
    let d = Dialog::new(&app().win, &tr("Consigne pour la sélection"));
    d.set_width(400);
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&tr("Les bâtiments, étages et salles sélectionnés la reçoivent ; les boîtiers suivent leur salle.")));
    let (lo, hi) = setpoint_bounds();
    let nf = NumberField::new(lo, hi, format::setpoint_step());
    nf.set_digits(1);
    nf.set_value(format::for_input(20.0));
    v.add_widget(&ui::field(&tr2("{0} ({1})", tr("Consigne"), format::symbol()), &nf, ""));
    let force = Switch::new(false);
    v.add_widget(&ui::setting_row(&tr("Remplacer aussi celles des éléments contenus"), "", &force));
    d.set_content(&v);
    d.add_button("send", &tr("Envoyer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r == "send" {
            send_setpoints(ids.clone(), format::input_to_celsius(nf.value()), force.is_checked());
            page().selection.borrow_mut().clear();
        }
    });
    d.show();
}

fn bulk_move() {
    let a = app();
    let Some(tree) = a.tree() else { return };
    let ix = Index::new(&tree);
    let ids: Vec<i64> = page().selection.borrow().iter().copied().collect();
    let kinds: HashSet<RoomKind> = ids.iter().filter_map(|i| ix.get(*i)).map(|n| n.kind).collect();
    let targets: Vec<&Node> = tree
        .nodes
        .iter()
        .filter(|t| !ids.contains(&t.id) && kinds.iter().all(|k| k.parents().contains(&t.kind)))
        .collect();
    let mut names = vec![tr("— Non rattaché —")];
    let mut tids: Vec<Option<i64>> = vec![None];
    for t in &targets {
        tids.push(Some(t.id));
        let path = ix.path_text(t.id);
        names.push(if path.is_empty() { t.name() } else { format!("{} ({path})", t.name()) });
    }
    let d = Dialog::new(&a.win, &tr("Déplacer la sélection"));
    d.set_width(420);
    let v = VBoxLayout::with_spacing(12);
    let combo = ComboBox::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    combo.set_current_index(Some(0));
    v.add_widget(&ui::field(&tr("Dans"), &combo, &if targets.is_empty() { tr("Aucun emplacement ne convient à toute la sélection.") } else { String::new() }));
    d.set_content(&v);
    d.add_button("move", &tr("Déplacer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r != "move" {
            return;
        }
        let target = combo.current_index().and_then(|i| tids.get(i).copied().flatten());
        let ids = ids.clone();
        call(
            move |a| {
                for id in &ids {
                    a.put::<_, Node>(&format!("/hierarchy/elements/{id}/parent"), &serde_json::json!({ "parentId": target }))?;
                }
                Ok(ids.len())
            },
            |n| {
                app().toast(&tr1("{0} élément(s) déplacé(s)", n), Tone::Success);
                page().selection.borrow_mut().clear();
                app().reload_tree();
            },
        );
    });
    d.show();
}

fn bulk_delete() {
    let ids: Vec<i64> = page().selection.borrow().iter().copied().collect();
    ui::confirm(
        &tr1("Supprimer {0} élément(s) ?", ids.len()),
        &tr("Ce qu'ils contiennent devient non rattaché ; les mesures des boîtiers supprimés le sont aussi."),
        &tr("Supprimer"),
        true,
        move || {
            let ids = ids.clone();
            call(
                move |a| {
                    for id in &ids {
                        a.delete::<serde_json::Value>(&format!("/rooms/{id}"))?;
                    }
                    Ok(ids.len())
                },
                |n| {
                    app().toast(&tr1("{0} élément(s) supprimé(s)", n), Tone::Neutral);
                    page().selection.borrow_mut().clear();
                    app().reload_tree();
                },
            )
        },
    );
}

// ── Utilisateurs ────────────────────────────────────────────────────────

fn change_role(ids: Vec<i64>, role: UserRole) {
    call(
        move |a| {
            for id in &ids {
                a.put::<_, User>(&format!("/users/{id}"), &UserChanges { role: Some(role), ..Default::default() })?;
            }
            Ok(())
        },
        move |_| {
            app().toast(&tr1("Rôle : {0}", role.label()), Tone::Success);
            page().load_access();
        },
    );
}

fn bulk_role() {
    let ids: Vec<i64> = page().user_selection.borrow().iter().copied().collect();
    let d = Dialog::new(&app().win, &tr("Rôle des utilisateurs sélectionnés"));
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&tr("Votre propre compte reste administrateur.")));
    let combo = ComboBox::new(&UserRole::ALL.iter().map(|r| r.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    combo.set_current_index(Some(2));
    v.add_widget(&ui::field(&tr("Rôle"), &combo, ""));
    d.set_content(&v);
    d.add_button("ok", &tr("Appliquer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r == "ok" {
            if let Some(role) = combo.current_index().and_then(|i| UserRole::ALL.get(i).copied()) {
                change_role(ids.clone(), role);
            }
        }
    });
    d.show();
}

fn bulk_access(restricted: bool) {
    let p = page();
    let ids: Vec<i64> = p.user_selection.borrow().iter().copied().collect();
    let acc = p.accesses.borrow().clone();
    call(
        move |a| {
            for id in &ids {
                let elements: Vec<i64> = acc.get(id).map(|x| x.elements.iter().map(|e| e.id).collect()).unwrap_or_default();
                a.put::<_, Access>(&format!("/users/{id}/access"), &serde_json::json!({ "restricted": restricted, "elements": elements }))?;
            }
            Ok(())
        },
        |_| {
            app().toast(&tr("Accès enregistrés"), Tone::Success);
            page().load_access();
        },
    );
}

/// Liste d'éléments à cocher (accès d'un utilisateur ou d'un groupe).
fn element_checklist(checked: &HashSet<i64>) -> (ScrollArea, Rc<RefCell<HashSet<i64>>>) {
    let state = Rc::new(RefCell::new(checked.clone()));
    let scroll = ScrollArea::new();
    scroll.set_minimum_size(380, 260);
    let v = VBoxLayout::with_spacing(2);
    if let Some(tree) = app().tree() {
        let ix = Index::new(&tree);
        fn walk<'a>(ix: &Index<'a>, parent: Option<i64>, depth: i32, out: &mut Vec<(&'a Node, i32)>) {
            for c in ix.children(parent) {
                if c.kind == RoomKind::Device {
                    continue;
                }
                out.push((c, depth));
                walk(ix, Some(c.id), depth + 1, out);
            }
        }
        let mut all = Vec::new();
        walk(&ix, None, 0, &mut all);
        for (n, depth) in all {
            let c = CheckBox::new(&format!("{}  ·  {}", n.name(), n.kind.label()), checked.contains(&n.id));
            c.set_margins(Margins { left: depth * 20, top: 0, right: 0, bottom: 0 });
            let (st, id) = (state.clone(), n.id);
            c.toggled().connect(move |on| {
                if *on {
                    st.borrow_mut().insert(id);
                } else {
                    st.borrow_mut().remove(&id);
                }
            });
            v.add_widget(&c);
        }
    }
    scroll.set_widget(&v);
    (scroll, state)
}

fn access_dialog(u: User) {
    let Some(id) = u.id else { return };
    let p = page();
    let acc = p.accesses.borrow().get(&id).cloned().unwrap_or_default();
    let d = Dialog::new(&app().win, &tr1("Accès de {0}", &u.username));
    d.set_width(480);
    let v = VBoxLayout::with_spacing(12);
    if u.role == Some(UserRole::Admin) {
        v.add_widget(&ui::message("", &tr("Un administrateur voit tout ThermoBox."), Tone::Neutral));
    }
    let all = Switch::new(!acc.restricted);
    v.add_widget(&ui::setting_row(&tr("Voit tout ThermoBox"), "", &all));
    v.add_widget(&ui::dim(&tr("Sinon, il voit ce qui est coché, avec tout ce que cela contient, et ce que ses groupes lui ouvrent.")));
    let checked: HashSet<i64> = acc.elements.iter().map(|e| e.id).collect();
    let (list, state) = element_checklist(&checked);
    list.set_enabled(acc.restricted);
    v.add_widget(&list);
    let lw = Any(list.widget_id());
    all.toggled().connect(move |on| lw.set_enabled(!on));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r != "save" {
            return;
        }
        let restricted = !all.is_checked();
        let elements: Vec<i64> = state.borrow().iter().copied().collect();
        call(
            move |a| a.put::<_, Access>(&format!("/users/{id}/access"), &serde_json::json!({ "restricted": restricted, "elements": elements })),
            |_| {
                app().toast(&tr("Accès enregistrés"), Tone::Success);
                page().load_access();
            },
        );
    });
    d.show();
}

fn user_groups_dialog(u: User) {
    let Some(id) = u.id else { return };
    let groups = page().groups.borrow().clone();
    if groups.is_empty() {
        group_dialog(None, vec![id]);
        return;
    }
    let d = Dialog::new(&app().win, &tr1("Groupes de {0}", &u.username));
    d.set_width(400);
    let v = VBoxLayout::with_spacing(6);
    let state: Rc<RefCell<HashSet<i64>>> = Rc::new(RefCell::new(groups.iter().filter(|g| g.members.iter().any(|m| m.id == id)).map(|g| g.id).collect()));
    for g in &groups {
        let c = CheckBox::new(&format!("{}  ·  {}", g.name, tr1("{0} membre(s)", g.members.len())), state.borrow().contains(&g.id));
        let (st, gid) = (state.clone(), g.id);
        c.toggled().connect(move |on| {
            if *on {
                st.borrow_mut().insert(gid);
            } else {
                st.borrow_mut().remove(&gid);
            }
        });
        v.add_widget(&c);
    }
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        dd.close();
        if r != "save" {
            return;
        }
        let wanted = state.borrow().clone();
        let groups = groups.clone();
        call(
            move |a| {
                for g in &groups {
                    let has = g.members.iter().any(|m| m.id == id);
                    let want = wanted.contains(&g.id);
                    if has == want {
                        continue;
                    }
                    let mut members: Vec<i64> = g.members.iter().map(|m| m.id).filter(|m| *m != id).collect();
                    if want {
                        members.push(id);
                    }
                    let req = GroupRequest {
                        name: g.name.clone(),
                        description: g.description.clone(),
                        members,
                        elements: g.elements.iter().map(|e| e.id).collect(),
                    };
                    a.put::<_, Group>(&format!("/groups/{}", g.id), &req)?;
                }
                Ok(())
            },
            |_| {
                app().toast(&tr("Groupes enregistrés"), Tone::Success);
                page().load_access();
            },
        );
    });
    d.show();
}

fn group_dialog(edit: Option<Group>, preset_members: Vec<i64>) {
    let users = page().users.borrow().clone();
    let d = Dialog::new(&app().win, &if edit.is_some() { tr("Modifier le groupe") } else { tr("Nouveau groupe") });
    d.set_width(520);
    let v = VBoxLayout::with_spacing(12);
    let name = LineEdit::new();
    let desc = LineEdit::new();
    if let Some(g) = &edit {
        name.set_text(g.name.clone());
        desc.set_text(g.description.clone().unwrap_or_default());
    }
    v.add_widget(&ui::field(&tr("Nom"), &name, ""));
    v.add_widget(&ui::field(&tr("Description (facultative)"), &desc, ""));
    v.add_widget(&Label::styled(&tr("Membres"), TextStyle::Strong));
    let members: Rc<RefCell<HashSet<i64>>> = Rc::new(RefCell::new(
        edit.as_ref().map(|g| g.members.iter().map(|m| m.id).collect()).unwrap_or_else(|| preset_members.iter().copied().collect()),
    ));
    let flow = FlowLayout::new();
    flow.set_item_width(170);
    flow.set_spacing(4);
    for u in &users {
        let Some(id) = u.id else { continue };
        let c = CheckBox::new(&u.username, members.borrow().contains(&id));
        let st = members.clone();
        c.toggled().connect(move |on| {
            if *on {
                st.borrow_mut().insert(id);
            } else {
                st.borrow_mut().remove(&id);
            }
        });
        flow.add_widget(&c);
    }
    v.add_widget(&flow);
    v.add_widget(&Label::styled(&tr("Donne accès à"), TextStyle::Strong));
    v.add_widget(&ui::dim(&tr("Ses membres voient en plus ce qui est coché, avec tout ce que cela contient (sauf ceux qui voient déjà tout).")));
    let checked: HashSet<i64> = edit.as_ref().map(|g| g.elements.iter().map(|e| e.id).collect()).unwrap_or_default();
    let (list, elements) = element_checklist(&checked);
    v.add_widget(&list);
    let focus = name.clone();
    let error = ui::message("", &tr("Nom obligatoire"), Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        if r != "save" {
            dd.close();
            return;
        }
        let n = name.text().trim().to_string();
        if n.is_empty() {
            error.set_visible(true);
            return;
        }
        dd.close();
        let req = GroupRequest {
            name: n,
            description: Some(desc.text().trim().to_string()).filter(|s| !s.is_empty()),
            members: members.borrow().iter().copied().collect(),
            elements: elements.borrow().iter().copied().collect(),
        };
        let gid = edit.as_ref().map(|g| g.id);
        call(
            move |a| match gid {
                Some(id) => a.put::<_, Group>(&format!("/groups/{id}"), &req),
                None => a.post::<_, Group>("/groups", &req),
            },
            |g| {
                app().toast(&tr1("Groupe « {0} » enregistré", &g.name), Tone::Success);
                let p = page();
                p.user_selection.borrow_mut().clear();
                p.load_access();
            },
        );
    });
    d.show();
    focus.set_focus();
}

fn user_dialog(edit: Option<User>) {
    let creating = edit.is_none();
    let me = app().session().and_then(|s| s.user.id);
    let is_me = edit.as_ref().and_then(|u| u.id) == me && me.is_some();
    let d = Dialog::new(&app().win, &if creating { tr("Nouvel utilisateur") } else { tr1("Modifier {0}", &edit.as_ref().unwrap().username) });
    d.set_width(480);
    let v = VBoxLayout::with_spacing(12);
    let username = LineEdit::new();
    let first = LineEdit::new();
    let last = LineEdit::new();
    let email = LineEdit::new();
    if let Some(u) = &edit {
        username.set_text(u.username.clone());
        first.set_text(u.first_name.clone().unwrap_or_default());
        last.set_text(u.last_name.clone().unwrap_or_default());
        email.set_text(u.email.clone().unwrap_or_default());
    }
    v.add_widget(&ui::field(&tr("Nom d'utilisateur"), &username, ""));
    let names = HBoxLayout::with_spacing(10);
    names.add_widget(&ui::field(&tr("Prénom"), &first, ""));
    names.add_widget(&ui::field(&tr("Nom"), &last, ""));
    v.add_widget(&names);
    v.add_widget(&ui::field(&tr("Adresse e-mail"), &email, ""));
    let role = ComboBox::new(&UserRole::ALL.iter().map(|r| r.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    role.set_current_index(edit.as_ref().and_then(|u| UserRole::ALL.iter().position(|r| Some(*r) == u.role)).or(Some(2)));
    role.set_enabled(!is_me);
    v.add_widget(&ui::field(&tr("Rôle"), &role, if is_me { "" } else { "" }));
    let focus = username.clone();
    let password = LineEdit::password();
    v.add_widget(&ui::field(&if creating { tr("Mot de passe") } else { tr("Nouveau mot de passe (optionnel)") }, &password, ""));
    let error = ui::message("", "", Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| {
        if r != "save" {
            dd.close();
            return;
        }
        let u = username.text().trim().to_string();
        let pw = password.text();
        let mail = email.text().trim().to_string();
        let fail = |t: String| {
            error.set_text(&t);
            error.set_visible(true);
        };
        if u.is_empty() {
            fail(tr("Nom d'utilisateur obligatoire"));
            return;
        }
        if creating && pw.chars().count() < 8 {
            fail(tr("Le mot de passe doit faire 8 caractères au moins"));
            return;
        }
        if !mail.is_empty() && !mail.contains('@') {
            fail(tr("Adresse e-mail invalide"));
            return;
        }
        let ch = UserChanges {
            username: Some(u),
            password: Some(pw).filter(|p| !p.is_empty()),
            role: if is_me { None } else { role.current_index().and_then(|i| UserRole::ALL.get(i).copied()) },
            first_name: Some(first.text().trim().to_string()),
            last_name: Some(last.text().trim().to_string()),
            email: Some(mail),
        };
        dd.close();
        let id = edit.as_ref().and_then(|u| u.id);
        call(
            move |a| match id {
                Some(id) => a.put::<_, serde_json::Value>(&format!("/users/{id}"), &ch),
                None => a.post::<_, serde_json::Value>("/users", &ch),
            },
            |_| {
                app().toast(&tr("Utilisateur enregistré"), Tone::Success);
                page().load_access();
            },
        );
    });
    d.show();
    focus.set_focus();
}

/// Mot de passe provisoire : affiché une seule fois, à transmettre.
fn provisional(id: i64, name: String) {
    let n2 = name.clone();
    ui::confirm(
        &tr1("Mot de passe provisoire pour {0} ?", &name),
        &tr("Son mot de passe actuel ne marche plus ; il choisira le sien à sa prochaine connexion."),
        &tr("Créer"),
        false,
        move || {
            let name = n2.clone();
            call(
                move |a| a.send_q::<serde_json::Value, ProvisionalPassword>("POST", &format!("/users/{id}/provisional-password"), &[], None),
                move |p| handover(vec![(name.clone(), p.password, p.expires_at)]),
            );
        },
    );
}

/// Remise des mots de passe provisoires (copie, export CSV).
fn handover(list: Vec<(String, String, Option<String>)>) {
    let d = Dialog::new(&app().win, &tr("Mot de passe provisoire"));
    d.set_width(560);
    let v = VBoxLayout::with_spacing(10);
    v.add_widget(&ui::message(&tr("À transmettre maintenant"), &tr("Ces mots de passe ne seront plus affichés. Chacun choisira le sien à sa première connexion."), Tone::Warning));
    let g = GridLayout::new();
    g.set_horizontal_spacing(18);
    g.set_vertical_spacing(6);
    for (i, (u, p, exp)) in list.iter().enumerate() {
        g.add_widget(&Label::styled(u, TextStyle::Strong), i as i32, 0);
        g.add_widget(&Label::styled(p, TextStyle::Monospace), i as i32, 1);
        let exp = exp.as_deref().and_then(format::parse_str).map(|d| tr1("expire le {0}", format::long(Some(d)))).unwrap_or_default();
        g.add_widget(&ui::dim(&exp), i as i32, 2);
    }
    let scroll = ScrollArea::new();
    scroll.set_minimum_size(480, (list.len().min(8) as i32) * 30 + 10);
    scroll.set_widget(&g);
    v.add_widget(&scroll);
    d.set_content(&v);
    d.add_button("copy", &tr("Copier"), ButtonRole::Normal);
    if list.len() > 1 {
        d.add_button("csv", &tr("Exporter (CSV)"), ButtonRole::Normal);
    }
    d.add_button("done", &tr("Terminé"), ButtonRole::Default);
    let text = list.iter().map(|(u, p, _)| format!("{u}\t{p}")).collect::<Vec<_>>().join("\n");
    let csv = std::iter::once(format!("\"{}\";\"{}\"", tr("Nom d'utilisateur"), tr("Mot de passe provisoire")))
        .chain(list.iter().map(|(u, p, _)| format!("\"{u}\";\"{p}\"")))
        .collect::<Vec<_>>()
        .join("\r\n");
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let dd = d.clone();
    d.response().connect(move |r| match r.as_str() {
        "copy" => {
            app().app.set_clipboard_text(&text).or_toast();
            app().toast(&tr("Copié"), Tone::Success);
        }
        "csv" => {
            let csv = csv.clone();
            let a = app();
            a.app.save_file(&a.win, &tr("Exporter"), "thermobox-comptes.csv", &[FileFilter::new("CSV", &["csv"])], move |p| {
                if let Some(p) = p {
                    let _ = std::fs::write(&p, format!("\u{feff}{csv}"));
                    app().toast(&tr("Fichier enregistré"), Tone::Success);
                }
            }).or_toast();
        }
        _ => {
            dd.close();
            page().load_access();
        }
    });
    d.show();
}

/// Invitations à créer un compte (serveur en mode « invitation »).
fn invitations_dialog() {
    let d = Dialog::new(&app().win, &tr("Invitations"));
    d.set_width(480);
    let host = VBoxLayout::with_spacing(12);
    crate::invitations::render(&host);
    let scroll = ScrollArea::new();
    scroll.set_minimum_size(440, 380);
    scroll.set_widget(&host);
    d.set_content(&scroll);
    d.add_button("done", &tr("Terminé"), ButtonRole::Cancel);
    let dd = d.clone();
    d.response().connect(move |_| dd.close());
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

// ── Import d'utilisateurs ───────────────────────────────────────────────

const FIELDS: [(&str, &str); 5] = [
    ("FIRST_NAME", "Prénom"),
    ("LAST_NAME", "Nom"),
    ("EMAIL", "Adresse e-mail"),
    ("USERNAME", "Nom d'utilisateur"),
    ("ROLE", "Rôle"),
];

fn import_dialog() {
    let a = app();
    a.app.pick_file(
        &a.win,
        &tr("Importer des utilisateurs"),
        &[FileFilter::new(&tr("Classeurs et CSV"), &["xlsx", "xls", "csv", "ods", "txt"])],
        |path| {
            let Some(path) = path else { return };
            let Ok(bytes) = std::fs::read(&path) else { return };
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("import.csv").to_string();
            call(
                move |a| a.send_bytes::<ImportSession>("POST", "/users/import/file", &[("name", name.clone())], &bytes, "application/octet-stream"),
                import_mapping,
            );
        },
    ).or_toast();
}

fn import_mapping(s: ImportSession) {
    let d = Dialog::new(&app().win, &tr("Importer des utilisateurs"));
    d.set_width(620);
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&tr2("{0} · {1} ligne(s)", &s.source, s.row_count)));
    v.add_widget(&Label::styled(&tr("Quelle colonne donne…"), TextStyle::Strong));
    let mut cols = vec![tr("— Aucune —")];
    cols.extend(s.columns.iter().cloned());
    let combos: Vec<(String, ComboBox)> = FIELDS
        .iter()
        .map(|(f, label)| {
            let c = ComboBox::new(&cols.iter().map(String::as_str).collect::<Vec<_>>());
            let cur = s.suggested.get(*f).and_then(|col| s.columns.iter().position(|x| x == col)).map(|i| i + 1).unwrap_or(0);
            c.set_current_index(Some(cur));
            v.add_widget(&ui::setting_row(&tr(label), "", &c));
            (f.to_string(), c)
        })
        .collect();
    let role = ComboBox::new(&UserRole::ALL.iter().map(|r| r.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    role.set_current_index(Some(2));
    v.add_widget(&ui::setting_row(&tr("Rôle par défaut"), "", &role));
    let days = NumberField::new(1.0, 90.0, 1.0);
    days.set_value(14.0);
    v.add_widget(&ui::setting_row(&tr("Validité des mots de passe provisoires (jours)"), "", &days));
    let result = VBoxLayout::with_spacing(6);
    v.add_widget(&result);
    d.set_content(&v);
    d.add_button("check", &tr("Vérifier"), ButtonRole::Normal);
    d.add_button("confirm", &tr("Créer les comptes"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    d.set_button_enabled("confirm", false);
    let sid = s.id.clone();
    let columns = s.columns.clone();
    let options = Rc::new(move || ImportOptions {
        mapping: combos
            .iter()
            .filter_map(|(f, c)| c.current_index().filter(|i| *i > 0).and_then(|i| columns.get(i - 1)).map(|col| (f.clone(), col.clone())))
            .collect(),
        default_role: role.current_index().and_then(|i| UserRole::ALL.get(i).copied()).unwrap_or_default(),
        validity_days: days.value() as u32,
    });
    let cancel_sid = sid.clone();
    let dd = d.clone();
    d.rejected().connect(move |_| {
        dd.close();
        let sid = cancel_sid.clone();
        request(move |a| a.delete::<serde_json::Value>(&format!("/users/import/{sid}")), |_| {});
    });
    let dd = d.clone();
    d.response().connect(move |r| match r.as_str() {
        "check" => {
            let o = options();
            let sid = sid.clone();
            let (res, d2) = (result.clone(), dd.clone());
            call(
                move |a| a.post::<_, ImportCheck>(&format!("/users/import/{sid}/check"), &o),
                move |c| {
                    res.clear();
                    res.add_widget(&ui::message(
                        &tr1("{0} compte(s) à créer", c.create),
                        &tr2("{0} doublon(s), {1} ligne(s) invalide(s)", c.duplicates, c.invalid),
                        if c.invalid > 0 { Tone::Warning } else { Tone::Success },
                    ));
                    for row in c.rows.iter().filter(|r| r.status != "CREATE").take(8) {
                        let who = row.username.clone().or(row.email.clone()).unwrap_or_else(|| tr1("ligne {0}", row.line));
                        res.add_widget(&ui::dim(&format!("{who} — {}", row.problems.join(", "))));
                    }
                    d2.set_button_enabled("confirm", c.create > 0);
                },
            );
        }
        "confirm" => {
            let o = options();
            let sid = sid.clone();
            dd.close();
            call(
                move |a| a.post::<_, ImportResult>(&format!("/users/import/{sid}/confirm"), &o),
                |r| {
                    app().toast(&tr1("{0} compte(s) créé(s)", r.created.len()), Tone::Success);
                    if !r.created.is_empty() {
                        handover(r.created.into_iter().map(|c| (c.username, c.password, c.expires_at)).collect());
                    }
                    page().load_access();
                },
            );
        }
        _ => {
            dd.close();
            let sid = sid.clone();
            request(move |a| a.delete::<serde_json::Value>(&format!("/users/import/{sid}")), |_| {});
        }
    });
    d.show();
}

/// Boîtiers d'un élément et de ce qu'il contient.
fn count_devices(tree: &crate::api::models::Tree, id: i64) -> usize {
    let mut n = 0;
    let mut stack = vec![id];
    while let Some(p) = stack.pop() {
        for c in tree.nodes.iter().filter(|c| c.parent_id == Some(p)) {
            if c.kind == RoomKind::Device {
                n += 1;
            } else {
                stack.push(c.id);
            }
        }
    }
    n
}
