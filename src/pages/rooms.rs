//! Bâtiments et salles (Pièces) — `pages/rooms/` : l'arbre des bâtiments,
//! étages, salles et boîtiers. Un administrateur range les éléments par
//! glisser-déposer (sur « premier niveau » pour les détacher), les crée,
//! les renomme, les déplace et les supprime.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{ElementRequest, Node, RoomKind};
use crate::app::{app, call, Any, Page};
use crate::colors::RoomState;
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::model::{self, Index};
use crate::ui;

pub struct Rooms {
    root: ui::PageRoot,
    title: Label,
    help: Label,
    add: PushButton,
    table: PushButton,
    search: LineEdit,
    tree: TreeView,
    /// Éléments rattachés à rien (boîtiers, salles…) : leur onglet à côté
    /// de l'arbre, d'où on les glisse sur un bâtiment, un étage, une salle.
    loose: TreeView,
    loose_key: RefCell<String>,
    side_tabs: SegmentedControl,
    side: StackedWidget,
    detail: VBoxLayout,
    detail_card: Any,
    selected: Cell<Option<i64>>,
    expanded: RefCell<HashSet<i64>>,
    first: Cell<bool>,
    items_key: RefCell<String>,
}

thread_local! {
    static ROOMS: RefCell<Option<Rc<Rooms>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Rooms> {
    ROOMS.with(|r| r.borrow().clone().unwrap())
}

pub fn build() {
    let root = ui::page_root(-1);
    let b = &root.body;
    let head = HBoxLayout::with_spacing(10);
    let titles = VBoxLayout::with_spacing(2);
    let eyebrow = Label::styled(&tr("Organisation"), TextStyle::Caption);
    eyebrow.set_tone(Tone::Accent);
    titles.add_widget(&eyebrow);
    let title = Label::styled(&tr("Bâtiments et salles"), TextStyle::LargeTitle);
    titles.add_widget(&title);
    let help = ui::dim("");
    titles.add_widget(&help);
    titles.set_hexpand(true);
    head.add_widget(&titles);
    let table = ui::button(StandardIcon::List, &tr("Gérer en tableau"), ButtonStyle::Tonal);
    table.set_valign(Align::Start);
    head.add_widget(&table);
    let add = ui::button(StandardIcon::Add, &tr("Nouveau bâtiment"), ButtonStyle::Accent);
    add.set_valign(Align::Start);
    head.add_widget(&add);
    b.add_widget(&head);

    let search = LineEdit::search();
    search.set_placeholder_text(&tr("Rechercher un bâtiment, un étage, une salle…"));
    b.add_widget(&search);

    let split = HBoxLayout::with_spacing(16);
    let (tree_card, tv) = ui::panel("");
    let tree = TreeView::new();
    tree.set_vexpand(true);
    tree.set_minimum_size(380, 420);
    tv.add_widget(&tree);
    tree_card.set_hexpand(true);
    split.add_widget(&tree_card);
    let (detail_card, side_v) = ui::panel("");
    detail_card.set_fixed_width(340);
    detail_card.set_valign(Align::Start);
    let side_tabs = SegmentedControl::new(&[&tr("Détail"), &tr("Non rattachés")]);
    side_tabs.set_current_index(Some(0));
    side_v.add_widget(&side_tabs);
    let side = StackedWidget::new();
    let detail = VBoxLayout::with_spacing(12);
    side.add_widget(&detail);
    let loose_box = VBoxLayout::with_spacing(8);
    loose_box.add_widget(&ui::dim(&tr("Glisse-les sur un bâtiment, un étage ou une salle. Garde-le au-dessus d'un élément replié pour l'ouvrir.")));
    let loose = TreeView::new();
    loose.set_minimum_size(280, 320);
    loose_box.add_widget(&loose);
    side.add_widget(&loose_box);
    side_v.add_widget(&side);
    split.add_widget(&detail_card);
    b.add_widget(&split);

    let me = Rc::new(Rooms {
        root,
        title,
        help,
        add,
        table,
        search,
        tree,
        loose,
        loose_key: RefCell::new(String::new()),
        side_tabs,
        side,
        detail,
        detail_card,
        selected: Cell::new(None),
        expanded: RefCell::new(HashSet::new()),
        first: Cell::new(true),
        items_key: RefCell::new(String::new()),
    });
    ROOMS.with(|r| *r.borrow_mut() = Some(me.clone()));
    me.add.clicked().connect(|_| element_dialog(None, Some(RoomKind::Building), None));
    me.table.clicked().connect(|_| app().goto_top("management"));
    me.search.text_changed().connect(|_| {
        let p = page();
        p.items_key.borrow_mut().clear();
        p.render();
    });
    me.tree.selection_changed().connect(|id| {
        let p = page();
        p.selected.set(id.map(|i| i as i64));
        p.render_detail();
    });
    me.tree.item_activated().connect(|id| app().open_room(*id as i64));
    me.tree.item_expanded().connect(|(id, open)| {
        let p = page();
        if *open {
            p.expanded.borrow_mut().insert(*id as i64);
        } else {
            p.expanded.borrow_mut().remove(&(*id as i64));
        }
    });
    me.tree.item_moved().connect(|(item, parent)| move_to(*item as i64, parent.map(|p| p as i64)));
    // Déposé sur la liste des non rattachés : détaché.
    me.loose.item_moved().connect(|(item, _)| move_to(*item as i64, None));
    me.loose.selection_changed().connect(|id| {
        let p = page();
        if let Some(i) = id {
            p.selected.set(Some(*i as i64));
            p.tree.select(None);
        }
    });
    me.loose.item_activated().connect(|id| app().open_room(*id as i64));
    me.side_tabs.current_index_changed().connect(|i| page().side.set_current_index(i.unwrap_or(0)));
    app().register("rooms", &tr("Bâtiments et salles"), &me.root.scroll, me.clone());
}

impl Page for Rooms {
    fn show(&self, _arg: Option<i64>) {
        self.items_key.borrow_mut().clear();
        self.render();
    }
    fn refresh(&self) {
        self.render();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(if app().home() { tr("Pièces") } else { tr("Bâtiments et salles") })
    }
}

impl Rooms {
    fn render(&self) {
        let a = app();
        let s = a.session();
        let admin = s.as_ref().map(|s| s.admin()).unwrap_or(false);
        let manager = s.as_ref().map(|s| s.manager()).unwrap_or(false);
        self.title.set_text(if a.home() { tr("Pièces") } else { tr("Bâtiments et salles") });
        self.add.set_visible(admin);
        self.table.set_visible(manager);
        let sees = a.tree().map(|t| t.devices_visible).unwrap_or(false);
        let mut help = if sees {
            tr("Les bâtiments, leurs étages, leurs salles et les boîtiers qui y mesurent la température.")
        } else {
            tr("Les bâtiments, leurs étages et leurs salles.")
        };
        if admin {
            help.push(' ');
            help.push_str(&tr("Glisse un élément sur un autre pour l'y ranger, ou sur « Premier niveau » pour le détacher."));
        }
        self.help.set_text(help);
        let Some(tree) = a.tree() else { return };
        let ix = Index::new(&tree);
        let search = self.search.text();
        // Une recherche garde les éléments trouvés et leurs ancêtres.
        let keep: Option<HashSet<i64>> = if search.trim().is_empty() {
            None
        } else {
            let mut k = HashSet::new();
            for n in tree.nodes.iter().filter(|n| format::matches(&n.name(), &search)) {
                k.insert(n.id);
                for anc in ix.ancestors(n.id) {
                    k.insert(anc.id);
                }
            }
            Some(k)
        };
        if self.first.replace(false) {
            // Les bâtiments ouverts au départ.
            for b in ix.buildings() {
                self.expanded.borrow_mut().insert(b.id);
            }
        }
        let expanded = self.expanded.borrow().clone();
        let mut items = Vec::new();
        let mut order: Vec<&Node> = Vec::new();
        fn walk<'a>(ix: &Index<'a>, parent: Option<i64>, out: &mut Vec<&'a Node>) {
            for c in ix.children(parent) {
                out.push(c);
                walk(ix, Some(c.id), out);
            }
        }
        // Rattachés à rien (sauf les bâtiments) : dans leur onglet.
        let is_loose = |n: &Node| n.parent_id.is_none() && n.kind != RoomKind::Building;
        let loose: Vec<&Node> = ix.children(None).into_iter().filter(|n| is_loose(n)).collect();
        fn walk_attached<'a>(ix: &Index<'a>, out: &mut Vec<&'a Node>) {
            for c in ix.children(None) {
                if c.parent_id.is_none() && c.kind != RoomKind::Building {
                    continue;
                }
                out.push(c);
                walk(ix, Some(c.id), out);
            }
        }
        walk_attached(&ix, &mut order);
        self.render_loose(&loose, admin, keep.as_ref());
        for n in order {
            if let Some(k) = &keep {
                if !k.contains(&n.id) {
                    continue;
                }
            }
            let mut sub = n.kind.label();
            let kids = tree.nodes.iter().filter(|c| c.parent_id == Some(n.id)).count();
            if matches!(n.kind, RoomKind::Building | RoomKind::Floor) {
                sub.push_str(&format!(" · {}", tr1("{0} élément(s)", kids)));
            }
            if sees && n.kind == RoomKind::Room && n.devices > 0 {
                sub.push_str(&format!(" · {}", tr1("{0} boîtier(s)", n.devices)));
            }
            let badge = if !n.attached && n.kind != RoomKind::Building {
                Some((tr("Non rattaché"), Tone::Warning))
            } else {
                n.temperature.map(|t| {
                    let st = RoomState::of(Some(t), n.setpoint_value());
                    (format!("{}°", format::t(Some(t))), if n.kind == RoomKind::Room { st.tone() } else { Tone::Neutral })
                })
            };
            items.push(TreeItem {
                id: n.id as u64,
                parent: n.parent_id.map(|p| p as u64),
                title: n.name(),
                subtitle: Some(sub),
                icon: Some(n.kind.icon()),
                badge,
                expanded: keep.is_some() || expanded.contains(&n.id),
                draggable: admin,
                drop_target: admin && !n.kind.children().is_empty(),
            });
        }
        let key = format!("{items:?}");
        if *self.items_key.borrow() != key {
            *self.items_key.borrow_mut() = key;
            if items.is_empty() {
                self.tree.set_items(Vec::new());
            } else {
                self.tree.set_items(items);
            }
            if let Some(sel) = self.selected.get() {
                self.tree.select(Some(sel as u64));
            }
        }
        self.render_detail();
    }

    fn render_loose(&self, loose: &[&Node], admin: bool, keep: Option<&HashSet<i64>>) {
        let items: Vec<TreeItem> = loose
            .iter()
            .filter(|n| keep.map(|k| k.contains(&n.id)).unwrap_or(true))
            .map(|n| {
                let mut sub = n.kind.label();
                if let Some(t) = n.temperature {
                    sub.push_str(&format!(" · {}", format::with_symbol(Some(t))));
                }
                TreeItem {
                    id: n.id as u64,
                    parent: None,
                    title: n.name(),
                    subtitle: Some(sub),
                    icon: Some(n.kind.icon()),
                    badge: None,
                    expanded: false,
                    draggable: admin,
                    drop_target: false,
                }
            })
            .collect();
        let n = loose.len();
        let label = if n > 0 { format!("{} {}", tr("Non rattachés"), n) } else { tr("Non rattachés") };
        let key = format!("{label}{items:?}");
        if *self.loose_key.borrow() != key {
            *self.loose_key.borrow_mut() = key;
            let d = tr("Détail");
            self.side_tabs.set_items(&[d.as_str(), label.as_str()]);
            let cur = self.side.current_index();
            self.side_tabs.set_current_index(Some(cur));
            self.loose.set_items(items);
        }
    }

    fn render_detail(&self) {
        let a = app();
        self.detail.clear();
        let admin = a.session().map(|s| s.admin()).unwrap_or(false);
        let Some(tree) = a.tree() else { return };
        let ix = Index::new(&tree);
        let Some(n) = self.selected.get().and_then(|id| ix.get(id)) else {
            let e = ui::empty_state(StandardIcon::Building, &tr("Choisis un élément"), &tr("Double-clic pour l'ouvrir."));
            self.detail.add_widget(&e);
            if tree.nodes.is_empty() {
                self.detail.clear();
                self.detail.add_widget(&ui::empty_state(StandardIcon::Building, &tr("Aucun bâtiment pour le moment."), ""));
            }
            return;
        };
        let head = HBoxLayout::with_spacing(8);
        head.add_widget(&Icon::sized(n.kind.icon(), 20));
        head.add_widget(&Label::styled(&n.name(), TextStyle::Title));
        self.detail.add_widget(&head);
        let path = ix.path_text(n.id);
        self.detail.add_widget(&ui::dim(&if path.is_empty() { n.kind.label() } else { format!("{} · {path}", n.kind.label()) }));
        if let Some(t) = n.temperature {
            let g = GridLayout::new();
            g.set_horizontal_spacing(24);
            g.add_widget(&ui::dim(&tr("Température")), 0, 0);
            g.add_widget(&Label::styled(&format::with_symbol(Some(t)), TextStyle::Heading), 1, 0);
            if n.kind != RoomKind::Device {
                g.add_widget(&ui::dim(&tr("Consigne")), 0, 1);
                g.add_widget(&Label::styled(&format::with_symbol(n.setpoint_value()), TextStyle::Heading), 1, 1);
            }
            self.detail.add_widget(&g);
        }
        if let Some(lm) = n.last_measurement.as_deref().and_then(format::parse_str) {
            self.detail.add_widget(&ui::dim(&tr1("Mesuré le {0}", format::ddmm_at_hhmm(Some(lm)))));
        }
        if matches!(n.kind, RoomKind::Building | RoomKind::Floor) {
            let rooms = ix.rooms_under(n.id).len();
            self.detail.add_widget(&ui::dim(&a.rooms_word(rooms)));
        }
        self.detail.add_widget(&Separator::new());
        let id = n.id;
        if n.accessible {
            let open = ui::button(StandardIcon::Chart, &tr("Voir le détail"), ButtonStyle::Accent);
            open.clicked().connect(move |_| app().open_room(id));
            self.detail.add_widget(&open);
        }
        if admin {
            let node = n.clone();
            if let Some(k) = n.kind.children().first().copied() {
                let add = ui::button(StandardIcon::Add, &tr1("Ajouter {0}", k.with_article()), ButtonStyle::Tonal);
                let parent = node.clone();
                add.clicked().connect(move |_| element_dialog(None, Some(k), Some(parent.id)));
                self.detail.add_widget(&add);
            }
            let edit = ui::button(StandardIcon::Edit, &tr("Modifier ou déplacer"), ButtonStyle::Tonal);
            let nn = node.clone();
            edit.clicked().connect(move |_| element_dialog(Some(nn.clone()), None, None));
            self.detail.add_widget(&edit);
            if n.attached && n.kind != RoomKind::Building && n.parent_id.is_some() {
                let det = ui::button(StandardIcon::Remove, &tr("Détacher"), ButtonStyle::Tonal);
                det.clicked().connect(move |_| move_to(id, None));
                self.detail.add_widget(&det);
            }
            let del = ui::button(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Destructive);
            let nn = node.clone();
            del.clicked().connect(move |_| remove(&nn));
            self.detail.add_widget(&del);
        }
        Animation::new(&self.detail_card).duration(durations::FAST).opacity(0.6, 1.0).translate((6.0, 0.0), (0.0, 0.0)).start();
    }
}

fn move_to(id: i64, parent: Option<i64>) {
    let a = app();
    let Some(tree) = a.tree() else { return };
    let ix = Index::new(&tree);
    let Some(n) = ix.get(id) else { return };
    let name = n.name();
    if let Some(p) = parent.and_then(|p| ix.get(p)) {
        if !n.kind.parents().contains(&p.kind) {
            a.toast(&tr2("{0} ne peut pas aller dans {1}", n.kind.with_article(), p.kind.with_article()), Tone::Warning);
            page().items_key.borrow_mut().clear();
            page().render();
            return;
        }
        // Pas dans un de ses descendants
        if ix.ancestors(p.id).iter().any(|x| x.id == id) || p.id == id {
            page().items_key.borrow_mut().clear();
            page().render();
            return;
        }
    }
    let target = parent.and_then(|p| ix.get(p)).map(|p| p.name());
    call(
        move |a| a.put::<_, Node>(&format!("/hierarchy/elements/{id}/parent"), &serde_json::json!({ "parentId": parent })),
        move |_| {
            let a = app();
            match &target {
                Some(t) => a.toast(&tr2("« {0} » déplacé(e) dans « {1} »", &name, t), Tone::Success),
                None => a.toast(&tr1("« {0} » n'est plus rattaché(e)", &name), Tone::Neutral),
            }
            if let Some(p) = parent {
                page().expanded.borrow_mut().insert(p);
            }
            a.reload_tree();
        },
    );
    // L'arbre revient à l'état du serveur si le déplacement échoue.
    let p = page();
    p.items_key.borrow_mut().clear();
}

fn remove(n: &Node) {
    let (id, name, kind) = (n.id, n.name(), n.kind);
    let text = if matches!(kind, RoomKind::Building | RoomKind::Floor | RoomKind::Room) {
        tr("Ce qu'il contient n'est pas supprimé : ses éléments deviennent non rattachés.")
    } else {
        tr("Ses mesures sont supprimées avec lui.")
    };
    ui::confirm(&tr1("Supprimer « {0} » ?", &name), &text, &tr("Supprimer"), true, move || {
        let name = name.clone();
        call(
            move |a| a.delete::<serde_json::Value>(&format!("/rooms/{id}")),
            move |_| {
                app().toast(&tr1("« {0} » supprimé(e)", &name), Tone::Neutral);
                page().selected.set(None);
                app().reload_tree();
            },
        );
    });
}

/// Créer ou modifier un élément (type, nom, parent) — `element-dialog.ts`.
pub fn element_dialog(edit: Option<Node>, kind: Option<RoomKind>, parent: Option<i64>) {
    let a = app();
    let Some(tree) = a.tree() else { return };
    let creating = edit.is_none();
    let title = if creating { tr("Nouvel élément") } else { tr1("Modifier « {0} »", edit.as_ref().unwrap().name()) };
    let d = Dialog::new(&a.win, &title);
    d.set_width(440);
    let v = VBoxLayout::with_spacing(12);
    let kinds: Vec<RoomKind> = if creating {
        vec![RoomKind::Building, RoomKind::Floor, RoomKind::Room]
    } else {
        vec![edit.as_ref().unwrap().kind]
    };
    let kind_box = ComboBox::new(&kinds.iter().map(|k| k.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    let k0 = kind.or(edit.as_ref().map(|e| e.kind)).unwrap_or(RoomKind::Building);
    kind_box.set_current_index(kinds.iter().position(|k| *k == k0).or(Some(0)));
    kind_box.set_enabled(creating);
    v.add_widget(&ui::field(&tr("Type"), &kind_box, ""));
    let name = LineEdit::new();
    if let Some(e) = &edit {
        name.set_text(e.name());
    }
    v.add_widget(&ui::field(&tr("Nom"), &name, ""));
    let parent_box = ComboBox::new(&[]);
    let parent_field = ui::field(&tr("Dans"), &parent_box, "");
    v.add_widget(&parent_field);
    let error = ui::message("", "", Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);

    let tree2 = tree.clone();
    let parents: Rc<RefCell<Vec<Option<i64>>>> = Rc::new(RefCell::new(Vec::new()));
    let fill = {
        let (parent_box, parents, kinds, kind_box) = (parent_box.clone(), parents.clone(), kinds.clone(), kind_box.clone());
        let edit_id = edit.as_ref().map(|e| e.id);
        let parent_field = Any(parent_field.widget_id());
        move |wanted: Option<i64>| {
            let ix = Index::new(&tree2);
            let k = kind_box.current_index().and_then(|i| kinds.get(i).copied()).unwrap_or(RoomKind::Building);
            let mut ids: Vec<Option<i64>> = vec![None];
            let mut names = vec![tr("— Non rattaché —")];
            for n in tree2.nodes.iter().filter(|n| k.parents().contains(&n.kind)) {
                if Some(n.id) == edit_id || edit_id.map(|e| ix.ancestors(n.id).iter().any(|x| x.id == e)).unwrap_or(false) {
                    continue;
                }
                ids.push(Some(n.id));
                let path = ix.path_text(n.id);
                names.push(if path.is_empty() { n.name() } else { format!("{} ({path})", n.name()) });
            }
            parent_field.set_visible(!k.parents().is_empty());
            parent_box.set_items(&names.iter().map(String::as_str).collect::<Vec<_>>());
            parent_box.set_current_index(ids.iter().position(|i| *i == wanted).or(Some(0)));
            *parents.borrow_mut() = ids;
        }
    };
    let initial_parent = parent.or(edit.as_ref().and_then(|e| e.parent_id));
    fill(initial_parent);
    let f2 = Rc::new(fill);
    let f3 = f2.clone();
    kind_box.current_index_changed().connect(move |_| f3(None));

    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    let (dd, edit2) = (d.clone(), edit.clone());
    d.response().connect(move |r| {
        if r != "save" {
            dd.close();
            return;
        }
        let nm = name.text().trim().to_string();
        if nm.is_empty() {
            error.set_text(&tr("Le nom est obligatoire"));
            error.set_visible(true);
            return;
        }
        let k = kind_box.current_index().and_then(|i| kinds.get(i).copied()).unwrap_or(RoomKind::Building);
        let p = parent_box.current_index().and_then(|i| parents.borrow().get(i).copied()).flatten();
        dd.close();
        match &edit2 {
            None => call(
                move |a| a.post::<_, Node>("/hierarchy/elements", &ElementRequest { kind: k, name: nm, parent_id: p }),
                move |n| {
                    app().toast(&tr1("« {0} » créé(e)", n.name()), Tone::Success);
                    if let Some(p) = p {
                        page().expanded.borrow_mut().insert(p);
                    }
                    page().selected.set(Some(n.id));
                    app().reload_tree();
                },
            ),
            Some(e) => {
                let id = e.id;
                call(
                    move |a| a.put::<_, Node>(&format!("/hierarchy/elements/{id}"), &serde_json::json!({ "name": nm, "parentId": p })),
                    move |n| {
                        app().toast(&tr1("« {0} » enregistré(e)", n.name()), Tone::Success);
                        app().reload_tree();
                    },
                );
            }
        }
    });
    d.show();
    let _ = model::kind_rank;
}
