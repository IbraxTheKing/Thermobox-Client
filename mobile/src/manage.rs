//! Gérer (administrateurs et gestionnaires) : bâtiments, étages et salles ;
//! utilisateurs. Les droits d'accès, groupes et imports restent sur
//! l'ordinateur et dans l'application officielle.

use std::cell::RefCell;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, Navigator, ReturnKey, Screen};
use serde_json::{json, Value};

use crate::api::models::{ElementRequest, Node, ProvisionalPassword, RoomKind, User, UserChanges, UserRole};
use crate::app::{app, call, own, request};
use crate::i18n::{tr, tr1};
use crate::model::Index;
use crate::{format, labelled, page, row, ui};

pub fn tab() -> Navigator {
    let nav = Navigator::new();
    let n = nav.clone();
    nav.register("manage", move |_| Screen::new(tr("Gérer"), &home(&n)));
    let n = nav.clone();
    nav.register("elements", move |_| {
        let (root, list) = elements(&n);
        // De retour d'un élément : on peut toucher la même ligne à nouveau
        Screen::new(tr("Bâtiments, étages et salles"), &root).on_appear(move || list.set_current_row(None))
    });
    let n = nav.clone();
    nav.register("element", move |id| {
        let id = id.parse().ok();
        let name = app().tree().and_then(|t| t.nodes.iter().find(|x| Some(x.id) == id).map(Node::name));
        Screen::new(name.unwrap_or_else(|| tr("Modifier")), &element(&n, id))
    });
    let n = nav.clone();
    nav.register("new", move |_| Screen::new(tr("Ajouter"), &element(&n, None)));
    // Les comptes sont relus chaque fois que la liste revient à l'écran.
    let n = nav.clone();
    nav.register("users", move |_| {
        let u = Rc::new(Users::build(&n));
        let v = u.clone();
        Screen::new(tr("Utilisateurs"), &u.root).on_appear(move || v.load())
    });
    let n = nav.clone();
    nav.register("user", move |id| Screen::new(if id == "new" { tr("Ajouter un utilisateur") } else { tr("Utilisateur") }, &user(&n, id.parse().ok())));
    let _ = nav.push("manage");
    nav
}

fn open(nav: &Navigator, route: &str) -> Option<Box<dyn Fn()>> {
    let (nav, route) = (nav.clone(), route.to_string());
    Some(Box::new(move || {
        let _ = nav.push(&route);
    }))
}

fn home(nav: &Navigator) -> ScrollArea {
    let (root, body) = page("");
    let (card, v) = ui::panel("");
    v.add_widget(&row(StandardIcon::Building, &tr("Bâtiments, étages et salles"), &tr("Ajouter, renommer, déplacer, supprimer"), open(nav, "elements")));
    v.add_widget(&Separator::new());
    v.add_widget(&row(StandardIcon::User, &tr("Utilisateurs"), &tr("Comptes, rôles, mots de passe provisoires"), open(nav, "users")));
    body.add_widget(&card);
    root
}

/// Une liste du système (elle ne crée que les lignes visibles) et le bouton
/// flottant qui y ajoute.
fn list_page(title: &str, add: &str, on_add: impl Fn() + 'static) -> (Overlay, ListWidget) {
    let list = ListWidget::new();
    list.set_accessible_name(title);
    let root = Overlay::new();
    root.add_widget(&list);
    let b = ui::icon_button(StandardIcon::Add, add);
    b.set_style(ButtonStyle::Accent);
    b.add_native_class("fab");
    b.set_alignment(Align::End, Align::End);
    b.set_margins(Margins { left: 0, top: 0, right: 16, bottom: 16 });
    b.clicked().connect(move |_| on_add());
    root.add_widget(&b);
    (root, list)
}

// ── Bâtiments, étages, salles ───────────────────────────────────────────

fn elements(nav: &Navigator) -> (Overlay, ListWidget) {
    let n = nav.clone();
    let (root, list) = list_page(&tr("Bâtiments, étages et salles"), &tr("Ajouter"), move || {
        let _ = n.push("new");
    });
    let ids = Rc::new(RefCell::new(Vec::<i64>::new()));
    let fill = {
        let (list, ids) = (list.clone(), ids.clone());
        move || {
            let Some(tree) = app().tree() else { return };
            let ix = Index::new(&tree);
            let (mut items, mut out) = (Vec::new(), Vec::new());
            fn walk(ix: &Index, parent: Option<i64>, depth: u32, items: &mut Vec<ListItem>, out: &mut Vec<i64>) {
                for n in ix.children(parent).into_iter().filter(|n| n.kind != RoomKind::Device) {
                    items.push(ListItem { title: n.name(), subtitle: Some(n.kind.label()), icon: Some(n.kind.icon()), indent: depth, ..Default::default() });
                    out.push(n.id);
                    walk(ix, Some(n.id), depth + 1, items, out);
                }
            }
            walk(&ix, None, 0, &mut items, &mut out);
            if list.items() != items {
                *ids.borrow_mut() = out;
                list.set_items(items);
            }
        }
    };
    fill();
    own(&root, app().tree_changed.connect(move |_| fill()));
    let n = nav.clone();
    list.current_row_changed().connect(move |i| {
        if let Some(id) = i.and_then(|i| ids.borrow().get(i).copied()) {
            let _ = n.push(&format!("element/{id}"));
        }
    });
    (root, list)
}

/// Modifier un élément, ou en ajouter un.
fn element(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let tree = app().tree().unwrap_or_default();
    let ix = Index::new(&tree);
    let node = id.and_then(|i| ix.get(i)).cloned();
    let (root, body) = page(&node.as_ref().map(|n| n.kind.label()).unwrap_or_default());
    let (card, v) = ui::panel("");
    let kinds = [RoomKind::Building, RoomKind::Floor, RoomKind::Room];
    let kind = ComboBox::new(&kinds.map(|k| k.label()).iter().map(String::as_str).collect::<Vec<_>>());
    kind.set_current_index(Some(node.as_ref().and_then(|n| kinds.iter().position(|k| *k == n.kind)).unwrap_or(2)));
    if node.is_none() {
        labelled(&v, &tr("Type"), &kind);
    }
    let name = LineEdit::new();
    name.set_text(node.as_ref().map(Node::name).unwrap_or_default());
    name.set_keyboard(KeyboardInput::Text, ReturnKey::Done);
    labelled(&v, &tr("Nom"), &name);
    let parent = ComboBox::new(&[]);
    let parents = Rc::new(RefCell::new(Vec::<Option<i64>>::new()));
    let fill = {
        let (parent, parents, tree, kind) = (parent.clone(), parents.clone(), tree.clone(), kind.clone());
        let now = node.as_ref().map(|n| n.parent_id);
        move || {
            let ix = Index::new(&tree);
            let allowed = kinds[kind.current_index().unwrap_or(2)].parents();
            let mut l: Vec<(String, Option<i64>)> = tree
                .nodes
                .iter()
                .filter(|n| allowed.contains(&n.kind) && Some(n.id) != id)
                .map(|n| (if ix.path_text(n.id).is_empty() { n.name() } else { format!("{} › {}", ix.path_text(n.id), n.name()) }, Some(n.id)))
                .collect();
            l.sort_by(|a, b| format::cmp_names(&a.0, &b.0));
            l.insert(0, (tr("Aucun"), None));
            parent.set_items(&l.iter().map(|x| x.0.as_str()).collect::<Vec<_>>());
            parent.set_current_index(Some(now.and_then(|p| l.iter().position(|x| x.1 == p)).unwrap_or(0)));
            *parents.borrow_mut() = l.into_iter().map(|x| x.1).collect();
        }
    };
    fill();
    kind.current_index_changed().connect(move |_| fill());
    labelled(&v, &tr("Dans"), &parent);
    let save = PushButton::new(&tr("Enregistrer"));
    save.set_style(ButtonStyle::Accent);
    v.add_widget(&save);
    body.add_widget(&card);
    let n = nav.clone();
    save.clicked().connect(move |_| {
        let text = name.text().trim().to_string();
        if text.is_empty() {
            return app().toast(&tr("Donne-lui un nom"), Tone::Warning);
        }
        let p = parent.current_index().and_then(|i| parents.borrow().get(i).copied()).flatten();
        let k = kinds[kind.current_index().unwrap_or(2)];
        let n = n.clone();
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
    if let Some(node) = node {
        let rm = ui::button(StandardIcon::Delete, &tr("Supprimer"), ButtonStyle::Flat);
        let n = nav.clone();
        rm.clicked().connect(move |_| {
            let (n, id) = (n.clone(), node.id);
            ui::confirm(&tr1("Supprimer {0} ?", node.name()), &tr("Ses mesures et ses consignes sont supprimées avec lui."), &tr("Supprimer"), true, move || {
                let n = n.clone();
                call(move |a| a.delete::<Value>(&format!("/rooms/{id}")), move |_| {
                    app().reload_tree();
                    n.back();
                });
            });
        });
        body.add_widget(&rm);
    }
    root
}

// ── Utilisateurs ────────────────────────────────────────────────────────

struct Users {
    root: Overlay,
    list: ListWidget,
    ids: Rc<RefCell<Vec<i64>>>,
}

impl Users {
    fn build(nav: &Navigator) -> Self {
        let n = nav.clone();
        let (root, list) = list_page(&tr("Utilisateurs"), &tr("Ajouter un utilisateur"), move || {
            let _ = n.push("user/new");
        });
        let ids = Rc::new(RefCell::new(Vec::<i64>::new()));
        let (n, i2) = (nav.clone(), ids.clone());
        list.current_row_changed().connect(move |i| {
            if let Some(id) = i.and_then(|i| i2.borrow().get(i).copied()) {
                let _ = n.push(&format!("user/{id}"));
            }
        });
        Users { root, list, ids }
    }

    fn load(&self) {
        let (list, ids) = (self.list.clone(), self.ids.clone());
        call(
            |a| a.get::<Vec<User>>("/users", &[]),
            move |mut users| {
                users.sort_by(|a, b| format::cmp_names(&a.username, &b.username));
                *ids.borrow_mut() = users.iter().map(|u| u.id.unwrap_or(0)).collect();
                list.set_items(
                    users
                        .iter()
                        .map(|u| {
                            let who = [u.first_name.clone(), u.last_name.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
                            let role = u.role.unwrap_or_default().label();
                            ListItem { title: u.username.clone(), subtitle: Some(if who.is_empty() { role } else { format!("{who} · {role}") }), icon: Some(StandardIcon::User), ..Default::default() }
                        })
                        .collect(),
                );
            },
        );
    }
}

fn user(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let (root, body) = page("");
    match id {
        None => form(nav, &body, None),
        Some(id) => {
            let (n, b) = (nav.clone(), body.clone());
            let wait = ui::loading(&tr("Chargement…"));
            body.add_widget(&wait);
            request(
                move |a| a.get::<Vec<User>>("/users", &[]),
                move |r| {
                    wait.set_visible(false);
                    match r.map(|l| l.into_iter().find(|u| u.id == Some(id))) {
                        Ok(Some(u)) => form(&n, &b, Some(u)),
                        Ok(None) => b.add_widget(&ui::message("", &tr("Élément introuvable"), Tone::Warning)),
                        Err(e) => b.add_widget(&ui::message("", &e.message, Tone::Error)),
                    };
                },
            );
        }
    }
    root
}

fn form(nav: &Navigator, body: &VBoxLayout, u: Option<User>) {
    let (card, v) = ui::panel("");
    let fields = [LineEdit::new(), LineEdit::new(), LineEdit::new(), LineEdit::new()];
    let id = u.as_ref().and_then(|u| u.id);
    let old = u.clone().unwrap_or_default();
    let values = [Some(old.username.clone()), old.first_name.clone(), old.last_name.clone(), old.email.clone()];
    for ((f, l), x) in fields.iter().zip([tr("Nom d'utilisateur"), tr("Prénom"), tr("Nom"), tr("Adresse e-mail")]).zip(values) {
        f.set_text(x.unwrap_or_default());
        f.set_keyboard(KeyboardInput::Text, ReturnKey::Next);
        labelled(&v, &l, f);
    }
    fields[3].set_keyboard(KeyboardInput::Email, ReturnKey::Done);
    let password = LineEdit::password();
    if id.is_none() {
        labelled(&v, &tr("Mot de passe"), &password);
    }
    // Un gestionnaire ne nomme pas d'administrateur (le serveur le refuse aussi).
    let admin = app().session().map(|s| s.admin()).unwrap_or(false);
    let roles: Vec<UserRole> = UserRole::ALL.into_iter().filter(|r| admin || *r != UserRole::Admin).collect();
    let role = ComboBox::new(&roles.iter().map(|r| r.label()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    let now = u.as_ref().and_then(|u| u.role).unwrap_or_default();
    role.set_current_index(roles.iter().position(|r| *r == now));
    labelled(&v, &tr("Rôle"), &role);
    let save = PushButton::new(&tr("Enregistrer"));
    save.set_style(ButtonStyle::Accent);
    v.add_widget(&save);
    body.add_widget(&card);
    let n = nav.clone();
    save.clicked().connect(move |_| {
        let text = |i: usize| fields[i].text().trim().to_string();
        if text(0).is_empty() || (id.is_none() && password.text().is_empty()) {
            return app().toast(&tr("Nom d'utilisateur et mot de passe obligatoires"), Tone::Warning);
        }
        // Un serveur plus ancien ne connaît ni prénom ni adresse : envoyés s'ils servent.
        let opt = |i: usize, old: &Option<String>| Some(text(i)).filter(|t| *t != old.clone().unwrap_or_default());
        let ch = UserChanges {
            username: Some(text(0)),
            password: id.is_none().then(|| password.text()),
            role: role.current_index().map(|i| roles[i]),
            first_name: opt(1, &old.first_name),
            last_name: opt(2, &old.last_name),
            email: opt(3, &old.email),
        };
        let n = n.clone();
        call(
            move |a| match id {
                Some(id) => a.put::<_, Value>(&format!("/users/{id}"), &ch),
                None => a.post::<_, Value>("/users", &ch),
            },
            move |_| {
                app().toast(&tr("Enregistré"), Tone::Success);
                n.back();
            },
        );
    });
    let Some(id) = id else { return };
    if app().session().and_then(|s| s.user.id) == Some(id) {
        return;
    }
    let (card, v) = ui::panel(&tr("Compte"));
    let reset = ui::button(StandardIcon::Lock, &tr("Nouveau mot de passe provisoire"), ButtonStyle::Tonal);
    reset.clicked().connect(move |_| {
        call(
            move |a| a.send_q::<Value, ProvisionalPassword>("POST", &format!("/users/{id}/provisional-password"), &[], None),
            |p| {
                let d = Dialog::new(&app().win, &tr("Mot de passe provisoire"));
                let v = VBoxLayout::with_spacing(10);
                v.add_widget(&ui::wrap(&tr1("À donner à {0}, qui devra le changer à sa première connexion.", &p.username)));
                v.add_widget(&Label::styled(&p.password, TextStyle::Monospace));
                d.set_content(&v);
                d.add_button("copy", &tr("Copier"), ButtonRole::Default);
                d.add_button("close", &tr("Fermer"), ButtonRole::Cancel);
                let dd = d.clone();
                d.response().connect(move |r| {
                    if r == "copy" {
                        use crate::app::OrToast;
                        app().app.set_clipboard_text(&p.password).or_toast();
                    }
                    dd.close();
                });
                let dd = d.clone();
                d.rejected().connect(move |_| dd.close());
                d.show();
            },
        );
    });
    v.add_widget(&reset);
    let rm = ui::button(StandardIcon::Delete, &tr("Supprimer le compte"), ButtonStyle::Flat);
    let n = nav.clone();
    let name = u.map(|u| u.username).unwrap_or_default();
    rm.clicked().connect(move |_| {
        let n = n.clone();
        ui::confirm(&tr1("Supprimer {0} ?", &name), &tr("Il ne pourra plus se connecter."), &tr("Supprimer"), true, move || {
            let n = n.clone();
            call(move |a| a.delete::<Value>(&format!("/users/{id}")), move |_| {
                n.back();
            });
        });
    });
    v.add_widget(&rm);
    body.add_widget(&card);
}
