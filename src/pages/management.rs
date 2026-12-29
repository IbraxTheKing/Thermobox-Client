//! Gérer — `pages/management/` : le tableau des éléments (consignes en
//! série, sélection, déplacement, suppression) et, pour un administrateur,
//! les accès : utilisateurs (rôle, accès, groupes, mot de passe
//! provisoire, import d'un fichier) et groupes.

use std::cell::{Cell, RefCell};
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
use crate::ui;

/// Lignes par page du tableau (client Tauri : 50).
const PER_PAGE: usize = 50;

#[derive(Default)]
struct RoomFilters {
    search: String,
    kind: Option<RoomKind>,
    building: Option<i64>,
    state: Option<RoomState>,
    setpoint: Option<&'static str>,
    to_handle: bool,
}

pub struct Management {
    root: ScrollArea,
    _view: View,
    tabs: SegmentedControl,
    actions: HBoxLayout,
    body: VBoxLayout,
    tab: Cell<u8>,
    // Salles
    filters: RefCell<RoomFilters>,
    selection: RefCell<BTreeSet<i64>>,
    /// Page du tableau affichée (0 : la première).
    shown: Cell<usize>,
    // Accès
    view: Cell<u8>,
    users: RefCell<Vec<User>>,
    accesses: RefCell<HashMap<i64, Access>>,
    groups: RefCell<Vec<Group>>,
    user_search: RefCell<String>,
    roles: RefCell<HashSet<UserRole>>,
    user_selection: RefCell<BTreeSet<i64>>,
    loaded: Cell<bool>,
    search_box: RefCell<Option<LineEdit>>,
    /// Une consigne est en cours de saisie : l'actualisation attend.
    editing: Cell<bool>,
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
    let me = Rc::new(Management {
        root,
        _view: view,
        tabs,
        actions,
        body,
        tab: Cell::new(0),
        filters: RefCell::new(RoomFilters::default()),
        selection: RefCell::new(BTreeSet::new()),
        shown: Cell::new(0),
        view: Cell::new(0),
        users: RefCell::new(Vec::new()),
        accesses: RefCell::new(HashMap::new()),
        groups: RefCell::new(Vec::new()),
        user_search: RefCell::new(String::new()),
        roles: RefCell::new(HashSet::new()),
        user_selection: RefCell::new(BTreeSet::new()),
        loaded: Cell::new(false),
        search_box: RefCell::new(None),
        editing: Cell::new(false),
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    me.tabs.current_index_changed().connect(|i| {
        let p = page();
        p.tab.set(i.unwrap_or(0) as u8);
        p.render();
        if p.tab.get() == 1 {
            p.load_access();
        }
    });
    app().register("management", &tr("Gérer"), &me.root, me.clone());
}

impl Page for Management {
    fn show(&self, arg: Option<i64>) {
        let admin = app().session().map(|s| s.admin()).unwrap_or(false);
        self.tabs.set_visible(admin);
        if !admin {
            self.tab.set(0);
        }
        if let Some(t) = arg {
            self.tab.set(t as u8);
            self.tabs.set_current_index(Some(t as usize));
        }
        self.render();
        if self.tab.get() == 1 {
            self.load_access();
        }
    }
    fn refresh(&self) {
        // Le tableau suit l'arbre ; ne pas reconstruire pendant la saisie.
        if self.tab.get() == 0 {
            if self.editing.get() {
                return;
            }
            if ROOMS_TABLE.with(|t| t.borrow().is_some()) {
                self.render_rooms_table();
            } else {
                self.render();
            }
        }
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Gérer"))
    }
}

impl Management {
    fn render(&self) {
        self.actions.clear();
        self.body.clear();
        ROOMS_TABLE.with(|t| *t.borrow_mut() = None);
        ACCESS_LIST.with(|t| *t.borrow_mut() = None);
        let admin = app().session().map(|s| s.admin()).unwrap_or(false);
        if self.tab.get() == 0 {
            if admin {
                let b = ui::button(StandardIcon::Add, &tr("Nouvel élément"), ButtonStyle::Accent);
                b.clicked().connect(|_| element_dialog(None, None, None));
                self.actions.add_widget(&b);
            }
            self.render_rooms();
        } else {
            let imp = ui::button(StandardIcon::Import, &tr("Importer"), ButtonStyle::Tonal);
            imp.set_tool_tip(&tr("Importer des utilisateurs d'un fichier Excel ou CSV"));
            imp.clicked().connect(|_| import_dialog());
            self.actions.add_widget(&imp);
            let g = ui::button(StandardIcon::Users, &tr("Nouveau groupe"), ButtonStyle::Tonal);
            g.clicked().connect(|_| group_dialog(None, Vec::new()));
            self.actions.add_widget(&g);
            let u = ui::button(StandardIcon::AddUser, &tr("Nouvel utilisateur"), ButtonStyle::Accent);
            u.clicked().connect(|_| user_dialog(None));
            self.actions.add_widget(&u);
            self.render_access();
        }
        Animation::new(&self.body).duration(durations::FAST).opacity(0.0, 1.0).translate((0.0, 8.0), (0.0, 0.0)).start();
    }

    // ── Salles ──────────────────────────────────────────────────────────

    fn render_rooms(&self) {
        let a = app();
        let Some(tree) = a.tree() else {
            self.body.add_widget(&ui::loading(&tr("Chargement…")));
            return;
        };
        let ix = Index::new(&tree);
        let bar = HBoxLayout::with_spacing(8);
        let search = LineEdit::search();
        search.set_placeholder_text(&tr("Rechercher un élément ou un emplacement…"));
        search.set_text(self.filters.borrow().search.clone());
        search.set_hexpand(true);
        search.text_changed().connect(|t| {
            let p = page();
            p.filters.borrow_mut().search = t.clone();
            p.shown.set(0);
            p.render_rooms_table();
        });
        bar.add_widget(&search);
        // Bâtiment
        let mut bids: Vec<Option<i64>> = vec![None];
        let mut bnames = vec![tr("Tous les bâtiments")];
        for b in ix.buildings() {
            bids.push(Some(b.id));
            bnames.push(b.name());
        }
        let building = ComboBox::new(&bnames.iter().map(String::as_str).collect::<Vec<_>>());
        building.set_current_index(bids.iter().position(|x| *x == self.filters.borrow().building).or(Some(0)));
        building.current_index_changed().connect(move |i| {
            let p = page();
            p.filters.borrow_mut().building = i.and_then(|i| bids.get(i).copied().flatten());
            p.render_rooms_table();
        });
        bar.add_widget(&building);
        // État
        let states = [None, Some(RoomState::Stable), Some(RoomState::Heating), Some(RoomState::TooHot), Some(RoomState::Unknown)];
        let state = ComboBox::new(&[&tr("Tous les états"), &RoomState::Stable.label(), &RoomState::Heating.label(), &RoomState::TooHot.label(), &RoomState::Unknown.label()]);
        state.set_current_index(states.iter().position(|s| *s == self.filters.borrow().state).or(Some(0)));
        state.current_index_changed().connect(move |i| {
            let p = page();
            p.filters.borrow_mut().state = i.and_then(|i| states.get(i).copied().flatten());
            p.render_rooms_table();
        });
        bar.add_widget(&state);
        // Consigne
        let sps: [Option<&'static str>; 4] = [None, Some("own"), Some("inherited"), Some("none")];
        let sp = ComboBox::new(&[&tr("Toutes les consignes"), &tr("Propre à l'élément"), &tr("Héritée"), &tr("Aucune")]);
        sp.set_current_index(sps.iter().position(|s| *s == self.filters.borrow().setpoint).or(Some(0)));
        sp.current_index_changed().connect(move |i| {
            let p = page();
            p.filters.borrow_mut().setpoint = i.and_then(|i| sps.get(i).copied().flatten());
            p.render_rooms_table();
        });
        bar.add_widget(&sp);
        self.body.add_widget(&bar);

        let chips = HBoxLayout::with_spacing(8);
        let kinds = [None, Some(RoomKind::Building), Some(RoomKind::Floor), Some(RoomKind::Room), Some(RoomKind::Device)];
        let mut labels = vec![tr("Tout")];
        for k in kinds.iter().flatten() {
            let n = tree.nodes.iter().filter(|n| n.kind == *k).count();
            labels.push(format!("{} {n}", k.label()));
        }
        let kind = SegmentedControl::new(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        kind.set_current_index(kinds.iter().position(|k| *k == self.filters.borrow().kind).or(Some(0)));
        kind.current_index_changed().connect(move |i| {
            let p = page();
            p.filters.borrow_mut().kind = i.and_then(|i| kinds.get(i).copied().flatten());
            p.render_rooms_table();
        });
        chips.add_widget(&kind);
        let off = tree.nodes.iter().filter(|n| n.kind == RoomKind::Room && RoomState::of(n.temperature, n.setpoint_value()).off_setpoint()).count();
        let handle = PushButton::new(&tr1("À traiter {0}", off));
        handle.set_style(if self.filters.borrow().to_handle { ButtonStyle::Accent } else { ButtonStyle::Tonal });
        handle.set_tool_tip(&tr("Les salles loin de leur consigne"));
        handle.clicked().connect(|_| {
            let p = page();
            let v = !p.filters.borrow().to_handle;
            p.filters.borrow_mut().to_handle = v;
            p.render();
        });
        chips.add_widget(&handle);
        self.body.add_widget(&chips);

        let table = VBoxLayout::with_spacing(0);
        self.body.add_widget(&table);
        ROOMS_TABLE.with(|t| *t.borrow_mut() = Some(table));
        self.render_rooms_table();
    }

    fn visible_nodes(&self) -> Vec<Node> {
        let Some(tree) = app().tree() else { return Vec::new() };
        let ix = Index::new(&tree);
        let f = self.filters.borrow();
        let mut out = Vec::new();
        fn walk<'a>(ix: &Index<'a>, parent: Option<i64>, out: &mut Vec<&'a Node>) {
            for c in ix.children(parent) {
                out.push(c);
                walk(ix, Some(c.id), out);
            }
        }
        let mut all = Vec::new();
        walk(&ix, None, &mut all);
        for n in all {
            if let Some(k) = f.kind {
                if n.kind != k {
                    continue;
                }
            }
            if let Some(b) = f.building {
                if n.id != b && !ix.ancestors(n.id).iter().any(|x| x.id == b) {
                    continue;
                }
            }
            let st = RoomState::of(n.temperature, n.setpoint_value());
            if let Some(s) = f.state {
                if n.kind == RoomKind::Device || st != s {
                    continue;
                }
            }
            if f.to_handle && !(n.kind == RoomKind::Room && st.off_setpoint()) {
                continue;
            }
            if let Some(s) = f.setpoint {
                let ok = match s {
                    "own" => n.setpoint.as_ref().map(|x| !x.inherited && x.value.is_some()).unwrap_or(false),
                    "inherited" => n.setpoint.as_ref().map(|x| x.inherited).unwrap_or(false),
                    _ => n.setpoint_value().is_none(),
                };
                if !ok || n.kind == RoomKind::Device {
                    continue;
                }
            }
            if !f.search.trim().is_empty() && !format::matches(&format!("{} {}", n.name(), ix.path_text(n.id)), &f.search) {
                continue;
            }
            out.push(n.clone());
        }
        out
    }

    fn render_rooms_table(&self) {
        let Some(table) = ROOMS_TABLE.with(|t| t.borrow().clone()) else { return };
        if self.tab.get() != 0 {
            return;
        }
        let a = app();
        let Some(tree) = a.tree() else { return };
        let ix = Index::new(&tree);
        let admin = a.session().map(|s| s.admin()).unwrap_or(false);
        let nodes = self.visible_nodes();
        table.clear();

        // Barre de sélection
        let sel: Vec<i64> = self.selection.borrow().iter().copied().filter(|id| ix.get(*id).is_some()).collect();
        if !sel.is_empty() {
            let bar = Card::new();
            let h = HBoxLayout::with_spacing(8);
            let l = Label::styled(&tr1("{0} sélectionné(s)", sel.len()), TextStyle::Strong);
            l.set_hexpand(true);
            h.add_widget(&l);
            let spb = ui::button(StandardIcon::Sliders, &tr("Consigne"), ButtonStyle::Tonal);
            spb.clicked().connect(|_| bulk_setpoint());
            h.add_widget(&spb);
            if admin {
                let mv = ui::button(StandardIcon::Move, &tr("Déplacer"), ButtonStyle::Flat);
                mv.clicked().connect(|_| bulk_move());
                h.add_widget(&mv);
                let del = ui::button(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Destructive);
                del.clicked().connect(|_| bulk_delete());
                h.add_widget(&del);
            }
            let close = ui::icon_button(StandardIcon::Close, &tr("Tout décocher"));
            close.clicked().connect(|_| {
                let p = page();
                p.selection.borrow_mut().clear();
                p.render_rooms_table();
            });
            h.add_widget(&close);
            bar.set_layout(&h);
            table.add_widget(&bar);
            Animation::new(&bar).duration(durations::FAST).opacity(0.0, 1.0).translate((0.0, -6.0), (0.0, 0.0)).start();
        }

        if nodes.is_empty() {
            table.add_widget(&ui::empty_state(StandardIcon::Search, &tr("Aucun élément ne correspond"), ""));
            return;
        }
        let (card, v) = ui::panel("");
        let g = GridLayout::new();
        g.set_horizontal_spacing(14);
        g.set_vertical_spacing(4);
        let all_checked = nodes.iter().all(|n| self.selection.borrow().contains(&n.id));
        let check_all = CheckBox::new("", all_checked);
        check_all.set_tool_tip(&tr("Tout sélectionner"));
        let ids: Vec<i64> = nodes.iter().map(|n| n.id).collect();
        check_all.toggled().connect(move |on| {
            let p = page();
            {
                let mut s = p.selection.borrow_mut();
                for id in &ids {
                    if *on {
                        s.insert(*id);
                    } else {
                        s.remove(id);
                    }
                }
            }
            p.render_rooms_table();
        });
        g.add_widget(&check_all, 0, 0);
        for (i, h) in [tr("Élément"), tr("Température"), tr("Consigne"), tr("Actions")].iter().enumerate() {
            let l = ui::dim(h);
            if i == 1 || i == 3 {
                l.set_halign(Align::End);
            }
            g.add_widget(&l, 0, i as i32 + 1);
        }
        let can_set = a.session().map(|s| s.manager()).unwrap_or(false);
        let pages = nodes.len().div_ceil(PER_PAGE).max(1);
        let pg = self.shown.get().min(pages - 1);
        self.shown.set(pg);
        for (row, n) in nodes.iter().skip(pg * PER_PAGE).take(PER_PAGE).enumerate() {
            let y = row as i32 + 1;
            let id = n.id;
            let c = CheckBox::new("", self.selection.borrow().contains(&id));
            c.toggled().connect(move |on| {
                let p = page();
                if *on {
                    p.selection.borrow_mut().insert(id);
                } else {
                    p.selection.borrow_mut().remove(&id);
                }
                p.render_rooms_table();
            });
            g.add_widget(&c, y, 0);
            // Ligne du client Tauri : icône, nom et emplacement ; température,
            // état et nombre de boîtiers ; consigne (propre ou héritée).
            let name = HBoxLayout::with_spacing(12);
            let ic = Icon::sized(n.kind.icon(), 16);
            ic.set_tone(Tone::Dim);
            ic.set_valign(Align::Center);
            name.add_widget(&ic);
            let col = VBoxLayout::with_spacing(0);
            let link = PushButton::new(&n.name());
            link.set_style(ButtonStyle::Flat);
            link.set_halign(Align::Start);
            link.clicked().connect(move |_| app().open_room(id));
            col.add_widget(&link);
            let mut sub = n.kind.label();
            let path: Vec<String> = ix.ancestors(n.id).iter().map(|a| a.name()).collect();
            if !path.is_empty() {
                sub.push_str(" · ");
                sub.push_str(&path.join(" › "));
            }
            col.add_widget(&ui::dim(&sub));
            if !n.attached && n.kind != RoomKind::Building {
                let b = Badge::new(&tr("Non rattaché"), Tone::Warning);
                b.set_halign(Align::Start);
                col.add_widget(&b);
            }
            name.add_widget(&col);
            g.add_widget(&name, y, 1);
            let st = RoomState::of(n.temperature, n.setpoint_value());
            let temp = HBoxLayout::with_spacing(8);
            temp.set_halign(Align::End);
            let t = Label::styled(&format::t(n.temperature), TextStyle::Strong);
            t.set_valign(Align::Center);
            temp.add_widget(&t);
            if n.kind != RoomKind::Device && n.temperature.is_some() {
                let b = Badge::new(&format!("● {}", st.label()), st.tone());
                b.set_valign(Align::Center);
                temp.add_widget(&b);
                let devices = count_devices(&tree, n.id);
                if devices > 0 {
                    let d = HBoxLayout::with_spacing(3);
                    let w = Icon::sized(StandardIcon::Wifi, 12);
                    w.set_tone(Tone::Dim);
                    d.add_widget(&w);
                    d.add_widget(&ui::dim(&devices.to_string()));
                    d.set_valign(Align::Center);
                    temp.add_widget(&d);
                }
            }
            g.add_widget(&temp, y, 2);
            let sp = HBoxLayout::with_spacing(8);
            if n.kind == RoomKind::Device {
                sp.add_widget(&Label::new(&tr("Suit sa salle")));
            } else {
                match n.setpoint.as_ref() {
                    Some(x) if x.inherited => {
                        sp.add_widget(&Label::new(&format::with_symbol(n.setpoint_value())));
                        let from = ui::dim(&format!("↘ {}", x.source_name.clone().unwrap_or_default()));
                        sp.add_widget(&from);
                    }
                    Some(x) if x.value.is_some() => {
                        sp.add_widget(&Label::styled(&format::with_symbol(n.setpoint_value()), TextStyle::Strong));
                    }
                    _ => sp.add_widget(&ui::dim(&tr("Aucune"))),
                }
                if can_set {
                    // Régler la consigne de cette ligne : comme la sélection.
                    let edit = ui::icon_button(StandardIcon::Sliders, &tr("Régler la consigne"));
                    edit.set_style(ButtonStyle::Flat);
                    edit.clicked().connect(move |_| {
                        let p = page();
                        p.selection.borrow_mut().clear();
                        p.selection.borrow_mut().insert(id);
                        bulk_setpoint();
                    });
                    sp.add_widget(&edit);
                }
            }
            g.add_widget(&sp, y, 3);
            let acts = HBoxLayout::with_spacing(2);
            if admin {
                let e = ui::icon_button(StandardIcon::Edit, &tr1("Renommer ou déplacer {0}", n.name()));
                e.set_style(ButtonStyle::Flat);
                let nn = n.clone();
                e.clicked().connect(move |_| element_dialog(Some(nn.clone()), None, None));
                acts.add_widget(&e);
                let d = ui::icon_button(StandardIcon::Delete, &tr1("Supprimer {0}", n.name()));
                d.set_style(ButtonStyle::Flat);
                d.set_foreground(Some(if crate::theme::dark() { Color::hex("#ff99a4") } else { Color::hex("#c42b1c") }));
                let name = n.name();
                d.clicked().connect(move |_| {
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
                });
                acts.add_widget(&d);
            }
            g.add_widget(&acts, y, 4);
        }
        v.add_widget(&g);
        if pages > 1 {
            let pager = HBoxLayout::with_spacing(8);
            pager.set_halign(Align::Center);
            let prev = ui::icon_button(StandardIcon::ChevronLeft, &tr("Page précédente"));
            prev.set_enabled(pg > 0);
            prev.clicked().connect(|_| {
                let p = page();
                p.shown.set(p.shown.get().saturating_sub(1));
                p.render_rooms_table();
            });
            let next = ui::icon_button(StandardIcon::ChevronRight, &tr("Page suivante"));
            next.set_enabled(pg + 1 < pages);
            next.clicked().connect(|_| {
                let p = page();
                p.shown.set(p.shown.get() + 1);
                p.render_rooms_table();
            });
            pager.add_widget(&prev);
            pager.add_widget(&Label::new(&tr2("Page {0} sur {1}", pg + 1, pages)));
            pager.add_widget(&next);
            v.add_widget(&pager);
        }
        table.add_widget(&card);
    }

    // ── Accès ───────────────────────────────────────────────────────────

    fn load_access(&self) {
        request(
            |a| {
                let users: Vec<User> = a.get("/users", &[])?;
                let groups: Vec<Group> = a.get("/groups", &[])?;
                let mut acc = HashMap::new();
                for u in &users {
                    if let Some(id) = u.id {
                        if let Ok(x) = a.get::<Access>(&format!("/users/{id}/access"), &[]) {
                            acc.insert(id, x);
                        }
                    }
                }
                Ok((users, groups, acc))
            },
            |r| {
                let p = page();
                match r {
                    Ok((u, g, acc)) => {
                        *p.users.borrow_mut() = u;
                        *p.groups.borrow_mut() = g;
                        *p.accesses.borrow_mut() = acc;
                        p.loaded.set(true);
                        if p.tab.get() == 1 {
                            p.render_access_list();
                        }
                    }
                    Err(e) => app().error(&e),
                }
            },
        );
    }

    fn render_access(&self) {
        self.body.add_widget(&ui::wrap(&tr(
            "Chacun voit ce que ses accès et ceux de ses groupes lui ouvrent, avec tout ce que cela contient. Un administrateur voit tout.",
        )));
        let bar = HBoxLayout::with_spacing(8);
        let view = SegmentedControl::new(&[&tr("Utilisateurs"), &tr("Groupes")]);
        view.set_current_index(Some(self.view.get() as usize));
        view.current_index_changed().connect(|i| {
            let p = page();
            p.view.set(i.unwrap_or(0) as u8);
            p.render_access_list();
        });
        bar.add_widget(&view);
        let search = LineEdit::search();
        search.set_placeholder_text(&tr("Rechercher un utilisateur ou un groupe…"));
        search.set_text(self.user_search.borrow().clone());
        search.set_hexpand(true);
        search.text_changed().connect(|t| {
            let p = page();
            *p.user_search.borrow_mut() = t.clone();
            p.render_access_list();
        });
        bar.add_widget(&search);
        for r in UserRole::ALL {
            let b = PushButton::new(&r.label());
            b.set_style(if self.roles.borrow().contains(&r) { ButtonStyle::Accent } else { ButtonStyle::Tonal });
            b.clicked().connect(move |_| {
                let p = page();
                let has = p.roles.borrow().contains(&r);
                if has {
                    p.roles.borrow_mut().remove(&r);
                } else {
                    p.roles.borrow_mut().insert(r);
                }
                p.render();
            });
            bar.add_widget(&b);
        }
        self.body.add_widget(&bar);
        *self.search_box.borrow_mut() = Some(search);
        let list = VBoxLayout::with_spacing(8);
        self.body.add_widget(&list);
        ACCESS_LIST.with(|t| *t.borrow_mut() = Some(list));
        if self.loaded.get() {
            self.render_access_list();
        } else {
            ACCESS_LIST.with(|t| {
                if let Some(l) = t.borrow().as_ref() {
                    l.add_widget(&ui::loading(&tr("Chargement…")));
                }
            });
        }
    }

    fn render_access_list(&self) {
        let Some(list) = ACCESS_LIST.with(|t| t.borrow().clone()) else { return };
        list.clear();
        if self.view.get() == 0 {
            self.render_users(&list);
        } else {
            self.render_groups(&list);
        }
    }

    fn render_users(&self, list: &VBoxLayout) {
        let me = app().session().and_then(|s| s.user.id);
        let search = self.user_search.borrow().clone();
        let roles = self.roles.borrow().clone();
        let groups = self.groups.borrow().clone();
        let users: Vec<User> = self
            .users
            .borrow()
            .iter()
            .filter(|u| roles.is_empty() || roles.contains(&u.role.unwrap_or_default()))
            .filter(|u| {
                search.trim().is_empty()
                    || format::matches(
                        &format!("{} {} {} {}", u.username, u.first_name.clone().unwrap_or_default(), u.last_name.clone().unwrap_or_default(), u.email.clone().unwrap_or_default()),
                        &search,
                    )
            })
            .cloned()
            .collect();
        // Sélection
        let sel: Vec<i64> = self.user_selection.borrow().iter().copied().collect();
        if !sel.is_empty() {
            let bar = Card::new();
            let h = HBoxLayout::with_spacing(8);
            let l = Label::styled(&tr1("{0} utilisateur(s)", sel.len()), TextStyle::Strong);
            l.set_hexpand(true);
            h.add_widget(&l);
            let role = ui::button(StandardIcon::Badge, &tr("Rôle"), ButtonStyle::Tonal);
            role.clicked().connect(|_| bulk_role());
            h.add_widget(&role);
            let all = ui::button(StandardIcon::Eye, &tr("Tout voir"), ButtonStyle::Flat);
            all.set_tool_tip(&tr("Ils voient tout ThermoBox"));
            all.clicked().connect(|_| bulk_access(false));
            h.add_widget(&all);
            let restrict = ui::button(StandardIcon::EyeOff, &tr("Restreindre"), ButtonStyle::Flat);
            restrict.set_tool_tip(&tr("Ils ne voient que leurs accès et ceux de leurs groupes"));
            restrict.clicked().connect(|_| bulk_access(true));
            h.add_widget(&restrict);
            let ng = ui::button(StandardIcon::Add, &tr("Nouveau groupe avec eux"), ButtonStyle::Flat);
            ng.clicked().connect(|_| {
                let p = page();
                let ids: Vec<i64> = p.user_selection.borrow().iter().copied().collect();
                group_dialog(None, ids);
            });
            h.add_widget(&ng);
            let close = ui::icon_button(StandardIcon::Close, &tr("Tout décocher"));
            close.clicked().connect(|_| {
                let p = page();
                p.user_selection.borrow_mut().clear();
                p.render_access_list();
            });
            h.add_widget(&close);
            bar.set_layout(&h);
            list.add_widget(&bar);
        }
        if users.is_empty() {
            list.add_widget(&ui::empty_state(StandardIcon::Users, &tr("Aucun utilisateur ne correspond"), ""));
            return;
        }
        let (card, v) = ui::panel("");
        let g = GridLayout::new();
        g.set_horizontal_spacing(16);
        g.set_vertical_spacing(6);
        for (i, h) in [tr("Utilisateur"), tr("Rôle"), tr("Accès"), tr("Groupes"), tr("Actions")].iter().enumerate() {
            g.add_widget(&Label::styled(h, TextStyle::Strong), 0, i as i32 + 1);
        }
        let new = ui::arrivals("users", self.users.borrow().iter().filter_map(|u| u.id).map(|i| i.to_string()));
        for (row, u) in users.iter().enumerate() {
            let y = row as i32 + 1;
            let Some(id) = u.id else { continue };
            let is_me = Some(id) == me;
            let c = CheckBox::new("", self.user_selection.borrow().contains(&id));
            c.set_enabled(!is_me);
            c.toggled().connect(move |on| {
                let p = page();
                if *on {
                    p.user_selection.borrow_mut().insert(id);
                } else {
                    p.user_selection.borrow_mut().remove(&id);
                }
                p.render_access_list();
            });
            g.add_widget(&c, y, 0);
            let nm = VBoxLayout::with_spacing(0);
            let top = HBoxLayout::with_spacing(6);
            top.add_widget(&Label::styled(&u.username, TextStyle::Strong));
            if is_me {
                top.add_widget(&Badge::new(&tr("vous"), Tone::Accent));
            }
            if u.must_change_password == Some(true) {
                top.add_widget(&Badge::new(&tr("Provisoire"), Tone::Warning));
            }
            nm.add_widget(&top);
            let full = format!("{} {}", u.first_name.clone().unwrap_or_default(), u.last_name.clone().unwrap_or_default()).trim().to_string();
            let sub = [full, u.email.clone().unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            if !sub.is_empty() {
                nm.add_widget(&ui::dim(&sub));
            }
            g.add_widget(&nm, y, 1);
            let role = ComboBox::new(&UserRole::ALL.iter().map(|r| r.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
            role.set_current_index(UserRole::ALL.iter().position(|r| Some(*r) == u.role));
            role.set_enabled(!is_me);
            role.current_index_changed().connect(move |i| {
                if let Some(r) = i.and_then(|i| UserRole::ALL.get(i).copied()) {
                    change_role(vec![id], r);
                }
            });
            g.add_widget(&role, y, 2);
            let acc = self.accesses.borrow().get(&id).cloned().unwrap_or_default();
            let acc_text = if u.role == Some(UserRole::Admin) || !acc.restricted {
                tr("Tout ThermoBox")
            } else if acc.elements.is_empty() {
                tr("Rien")
            } else {
                acc.elements.iter().map(|e| e.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ")
            };
            let ab = PushButton::new(&acc_text);
            ab.set_style(ButtonStyle::Link);
            ab.set_tool_tip(&tr1("Changer les accès de {0}", &u.username));
            let uu = u.clone();
            ab.clicked().connect(move |_| access_dialog(uu.clone()));
            g.add_widget(&ab, y, 3);
            let gnames: Vec<String> = groups.iter().filter(|gr| gr.members.iter().any(|m| m.id == id)).map(|gr| gr.name.clone()).collect();
            let gb = PushButton::new(&if gnames.is_empty() { format!("+ {}", tr("Groupe")) } else { gnames.join(", ") });
            gb.set_style(ButtonStyle::Link);
            let uu = u.clone();
            gb.clicked().connect(move |_| user_groups_dialog(uu.clone()));
            g.add_widget(&gb, y, 4);
            let acts = HBoxLayout::with_spacing(2);
            let pw = ui::icon_button(StandardIcon::Lock, &tr("Mot de passe provisoire"));
            pw.set_enabled(!is_me);
            let name = u.username.clone();
            pw.clicked().connect(move |_| provisional(id, name.clone()));
            acts.add_widget(&pw);
            let e = ui::icon_button(StandardIcon::Edit, &tr1("Modifier {0}", &u.username));
            let uu = u.clone();
            e.clicked().connect(move |_| user_dialog(Some(uu.clone())));
            acts.add_widget(&e);
            let d = ui::icon_button(StandardIcon::Delete, &tr1("Supprimer {0}", &u.username));
            d.set_enabled(!is_me);
            let name = u.username.clone();
            d.clicked().connect(move |_| {
                let name = name.clone();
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
            });
            acts.add_widget(&d);
            g.add_widget(&acts, y, 5);
            if new.contains(&id.to_string()) {
                [ui::any(&nm), ui::any(&role), ui::any(&ab), ui::any(&gb), ui::any(&acts)].iter().for_each(ui::enter);
            }
        }
        v.add_widget(&g);
        list.add_widget(&card);
    }

    fn render_groups(&self, list: &VBoxLayout) {
        let search = self.user_search.borrow().clone();
        let groups: Vec<Group> = self
            .groups
            .borrow()
            .iter()
            .filter(|g| {
                search.trim().is_empty()
                    || format::matches(&format!("{} {}", g.name, g.members.iter().filter_map(|m| m.username.clone()).collect::<Vec<_>>().join(" ")), &search)
            })
            .cloned()
            .collect();
        if groups.is_empty() {
            list.add_widget(&ui::empty_state(StandardIcon::Users, &tr("Aucun groupe"), &tr("Un groupe donne les mêmes accès à plusieurs personnes.")));
            return;
        }
        let (card, v) = ui::panel("");
        let g = GridLayout::new();
        g.set_horizontal_spacing(16);
        g.set_vertical_spacing(6);
        for (i, h) in [tr("Groupe"), tr("Membres"), tr("Donne accès à"), tr("Actions")].iter().enumerate() {
            g.add_widget(&Label::styled(h, TextStyle::Strong), 0, i as i32);
        }
        let new = ui::arrivals("groups", self.groups.borrow().iter().map(|g| g.id.to_string()));
        for (row, gr) in groups.iter().enumerate() {
            let y = row as i32 + 1;
            let n = VBoxLayout::with_spacing(0);
            n.add_widget(&Label::styled(&gr.name, TextStyle::Strong));
            n.add_widget(&ui::dim(&tr2("{0} membre(s) · {1} élément(s)", gr.members.len(), gr.elements.len())));
            g.add_widget(&n, y, 0);
            let m = gr.members.iter().filter_map(|m| m.username.clone()).collect::<Vec<_>>().join(", ");
            let mb = PushButton::new(&if m.is_empty() { format!("+ {}", tr("Membres")) } else { m });
            mb.set_style(ButtonStyle::Link);
            let gg = gr.clone();
            mb.clicked().connect(move |_| group_dialog(Some(gg.clone()), Vec::new()));
            g.add_widget(&mb, y, 1);
            let e = gr.elements.iter().map(|e| e.name.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ");
            g.add_widget(&if e.is_empty() { ui::dim(&tr("Rien")) } else { ui::wrap(&e) }, y, 2);
            let acts = HBoxLayout::with_spacing(2);
            let ed = ui::icon_button(StandardIcon::Edit, &tr1("Modifier {0}", &gr.name));
            let gg = gr.clone();
            ed.clicked().connect(move |_| group_dialog(Some(gg.clone()), Vec::new()));
            acts.add_widget(&ed);
            let del = ui::icon_button(StandardIcon::Delete, &tr1("Supprimer {0}", &gr.name));
            let (gid, gname) = (gr.id, gr.name.clone());
            del.clicked().connect(move |_| {
                let gname = gname.clone();
                ui::confirm(&tr1("Supprimer le groupe « {0} » ?", &gname), &tr("Ses membres perdent les accès qu'il leur donnait."), &tr("Supprimer"), true, move || {
                    call(
                        move |a| a.delete::<serde_json::Value>(&format!("/groups/{gid}")),
                        |_| {
                            app().toast(&tr("Groupe supprimé"), Tone::Neutral);
                            page().load_access();
                        },
                    )
                });
            });
            acts.add_widget(&del);
            g.add_widget(&acts, y, 3);
            if new.contains(&gr.id.to_string()) {
                [ui::any(&n), ui::any(&mb), ui::any(&acts)].iter().for_each(ui::enter);
            }
        }
        v.add_widget(&g);
        list.add_widget(&card);
    }
}

thread_local! {
    static ROOMS_TABLE: RefCell<Option<VBoxLayout>> = const { RefCell::new(None) };
    static ACCESS_LIST: RefCell<Option<VBoxLayout>> = const { RefCell::new(None) };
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

fn bulk_setpoint() {
    let p = page();
    let ids: Vec<i64> = p.selection.borrow().iter().copied().collect();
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
