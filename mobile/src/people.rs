//! Comptes et groupes : fiches, accès, mots de passe provisoires, import
//! d'un fichier Excel ou CSV.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, Navigator, ReturnKey, Screen};
use serde_json::{json, Value};

use crate::api::models::{Access, Group as Team, GroupRequest, ImportCheck, ImportOptions, ImportResult, ImportSession, ProvisionalPassword, User, UserChanges, UserRole};
use crate::app::{app, call, request, OrToast};
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, field, page, Group};
use crate::manage::Manage;
use crate::{format, ui};

#[derive(Default)]
pub struct People {
    users: Rc<RefCell<Vec<User>>>,
    groups: Rc<RefCell<Vec<Team>>>,
    loaded: Rc<Cell<bool>>,
}

pub fn register(nav: &Navigator) {
    let n = nav.clone();
    nav.register("user", move |id| {
        let id: Option<i64> = id.parse().ok();
        Screen::new(if id.is_some() { tr("Utilisateur") } else { tr("Ajouter un utilisateur") }, &user(&n, id))
    });
    let n = nav.clone();
    nav.register("group", move |id| Screen::new(tr("Groupe"), &group(&n, id.parse().ok())));
    nav.register("invitations", |_| {
        let (root, body) = page(&tr("Invitations"), "");
        let host = VBoxLayout::with_spacing(12);
        body.add_widget(&host);
        crate::invitations::render(&host);
        Screen::new(tr("Invitations"), &root)
    });
    let n = nav.clone();
    nav.register("import", move |_| Screen::new(tr("Importer des utilisateurs"), &import_page(&n)));
}

fn full_name(u: &User) -> String {
    [u.first_name.clone(), u.last_name.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

impl People {
    pub fn load(&self, done: impl FnOnce() + 'static) {
        let (users, groups, loaded) = (self.users.clone(), self.groups.clone(), self.loaded.clone());
        let admin = app().session().is_some_and(|s| s.admin());
        call(
            move |a| Ok((a.get::<Vec<User>>("/users", &[])?, if admin { a.get::<Vec<Team>>("/groups", &[])? } else { Vec::new() })),
            move |(mut u, mut g)| {
                u.sort_by(|a, b| format::cmp_names(&a.username, &b.username));
                g.sort_by(|a, b| format::cmp_names(&a.name, &b.name));
                *users.borrow_mut() = u;
                *groups.borrow_mut() = g;
                loaded.set(true);
                done();
            },
        );
    }

    /// Nombre de comptes et de groupes, une fois lus.
    pub fn counts(&self) -> (Option<usize>, Option<usize>) {
        let known = |n: usize| self.loaded.get().then_some(n);
        (known(self.users.borrow().len()), known(self.groups.borrow().len()))
    }

    pub fn user_rows(&self) -> Vec<(i64, ListItem)> {
        let groups = self.groups.borrow();
        self.users
            .borrow()
            .iter()
            .map(|u| {
                let mut about = vec![u.role.unwrap_or_default().label()];
                let who = full_name(u);
                if !who.is_empty() {
                    about.insert(0, who);
                }
                about.extend(groups.iter().filter(|g| g.members.iter().any(|m| Some(m.id) == u.id)).map(|g| g.name.clone()));
                if u.must_change_password == Some(true) {
                    about.push(tr("mot de passe provisoire"));
                }
                let icon = if u.role == Some(UserRole::Admin) { StandardIcon::Shield } else { StandardIcon::User };
                (u.id.unwrap_or(0), ListItem { title: u.username.clone(), subtitle: Some(about.join(", ")), icon: Some(icon), ..Default::default() })
            })
            .collect()
    }

    pub fn group_rows(&self) -> Vec<(i64, ListItem)> {
        self.groups
            .borrow()
            .iter()
            .map(|g| {
                let gives = g.elements.iter().filter_map(|e| e.name.clone()).collect::<Vec<_>>().join(", ");
                let about = format!("{}, {}", tr1("{0} membre(s)", g.members.len()), if gives.is_empty() { tr("ne donne accès à rien") } else { gives });
                (g.id, ListItem { title: g.name.clone(), subtitle: Some(about), icon: Some(StandardIcon::Users), ..Default::default() })
            })
            .collect()
    }
}

// ── Actions sur la sélection ────────────────────────────────────────────

fn roles() -> Vec<(UserRole, String)> {
    // Un gestionnaire ne nomme pas d'administrateur (le serveur le refuse aussi).
    let admin = app().session().is_some_and(|s| s.admin());
    UserRole::ALL.into_iter().rev().filter(|r| admin || *r != UserRole::Admin).map(|r| (r, if r == UserRole::Admin { tr("Admin") } else { r.label() })).collect()
}

/// La sélection, sans le compte de la session : on ne se retire pas ses droits.
fn others(m: &Manage) -> Vec<i64> {
    let me = app().session().and_then(|s| s.user.id);
    m.selected.borrow().iter().copied().filter(|id| Some(*id) != me).collect()
}

fn finish(m: &Rc<Manage>, text: String) {
    app().toast(&text, Tone::Success);
    m.unselect();
    m.refresh();
}

pub fn bulk_role(m: &Rc<Manage>) {
    let ids = others(m);
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&tr("Ton propre compte garde son rôle.")));
    let role = Rc::new(Cell::new(UserRole::Viewer));
    let r = role.clone();
    v.add_widget(&kit::choice(&roles(), &UserRole::Viewer, move |x| r.set(x)));
    let m = m.clone();
    kit::dialog(&tr1("Rôle de {0} compte(s)", ids.len()), &v, &tr("Appliquer"), move || {
        let (ids, role, m) = (ids.clone(), role.get(), m.clone());
        call(
            move |a| {
                for id in &ids {
                    a.put::<_, User>(&format!("/users/{id}"), &UserChanges { role: Some(role), ..Default::default() })?;
                }
                Ok(ids.len())
            },
            move |n| finish(&m, tr2("Rôle {0} pour {1} compte(s)", role.label(), n)),
        );
        true
    });
}

pub fn bulk_groups(m: &Rc<Manage>) {
    let groups = m.people.groups.borrow().clone();
    if groups.is_empty() {
        return app().toast(&tr("Aucun groupe : crée-en un dans « Groupes »."), Tone::Warning);
    }
    let ids: Vec<i64> = m.selected.borrow().iter().copied().collect();
    let v = VBoxLayout::with_spacing(12);
    let (add, which) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(groups[0].id)));
    let x = add.clone();
    v.add_widget(&kit::choice(&[(true, tr("Ajouter à")), (false, tr("Retirer de"))], &true, move |on| x.set(on)));
    let x = which.clone();
    let l: Vec<(i64, String)> = groups.iter().map(|g| (g.id, g.name.clone())).collect();
    field(&v, &tr("Groupe"), &kit::combo(&l, &groups[0].id, move |id| x.set(id)));
    let m = m.clone();
    kit::dialog(&tr1("Groupes de {0} compte(s)", ids.len()), &v, &tr("Appliquer"), move || {
        let Some(g) = groups.iter().find(|g| g.id == which.get()).cloned() else { return true };
        let mut members: Vec<i64> = g.members.iter().map(|x| x.id).filter(|id| !ids.contains(id)).collect();
        if add.get() {
            members.extend(&ids);
        }
        let (n, on, m, name) = (ids.len(), add.get(), m.clone(), g.name.clone());
        let body = GroupRequest { name: g.name, description: g.description, members, elements: g.elements.iter().map(|e| e.id).collect() };
        call(
            move |a| a.put::<_, Team>(&format!("/groups/{}", g.id), &body),
            move |_| finish(&m, if on { tr2("{0} compte(s) ajouté(s) à « {1} »", n, name) } else { tr2("{0} compte(s) retiré(s) de « {1} »", n, name) }),
        );
        true
    });
}

pub fn bulk_access(m: &Rc<Manage>) {
    let ids = others(m);
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::dim(&tr("« Limité » garde les accès déjà donnés à chacun et ceux de ses groupes.")));
    let all = Rc::new(Cell::new(false));
    let x = all.clone();
    v.add_widget(&kit::choice(&[(false, tr("Limité")), (true, tr("Voit tout"))], &false, move |on| x.set(on)));
    let m = m.clone();
    kit::dialog(&tr1("Accès de {0} compte(s)", ids.len()), &v, &tr("Appliquer"), move || {
        let (ids, restricted, m) = (ids.clone(), !all.get(), m.clone());
        call(
            move |a| {
                for id in &ids {
                    let now: Access = a.get(&format!("/users/{id}/access"), &[])?;
                    let elements: Vec<i64> = now.elements.iter().map(|e| e.id).collect();
                    a.put::<_, Access>(&format!("/users/{id}/access"), &json!({ "restricted": restricted, "elements": elements }))?;
                }
                Ok(())
            },
            move |_| finish(&m, tr("Accès enregistrés")),
        );
        true
    });
}

// ── Fiche d'un compte ───────────────────────────────────────────────────

/// Attend une réponse du serveur, puis remplit la page.
fn waiting<T: Send + 'static>(body: &VBoxLayout, ask: impl FnOnce(&crate::api::Api) -> crate::api::ApiResult<T> + Send + 'static, show: impl FnOnce(&VBoxLayout, T) + 'static) {
    let (wait, b) = (ui::loading(&tr("Chargement…")), body.clone());
    body.add_widget(&wait);
    request(ask, move |r| {
        wait.set_visible(false);
        match r {
            Ok(x) => show(&b, x),
            Err(e) => {
                b.add_widget(&ui::message("", &e.message, Tone::Error));
            }
        }
    });
}

fn user(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let (root, body, head) = kit::titled(&if id.is_some() { tr("Utilisateur") } else { tr("Nouveau compte") }, "");
    let n = nav.clone();
    let admin = app().session().is_some_and(|s| s.admin());
    waiting(
        &body,
        move |a| {
            let users: Vec<User> = a.get("/users", &[])?;
            let groups: Vec<Team> = if admin { a.get("/groups", &[])? } else { Vec::new() };
            let access = match id {
                Some(id) if admin => a.get::<Access>(&format!("/users/{id}/access"), &[]).ok(),
                _ => None,
            };
            Ok((users.into_iter().find(|u| u.id == id && id.is_some()), groups, access))
        },
        move |body, (u, groups, access)| {
            if let Some(u) = &u {
                let who = full_name(u);
                head.set(if who.is_empty() { &u.username } else { &who }, &u.email.clone().unwrap_or_else(|| u.username.clone()));
            }
            if id.is_some() && u.is_none() {
                body.add_widget(&ui::message("", &tr("Élément introuvable"), Tone::Warning));
                return;
            }
            user_form(&n, body, u, groups, access);
        },
    );
    root
}

fn user_form(nav: &Navigator, body: &VBoxLayout, u: Option<User>, groups: Vec<Team>, access: Option<Access>) {
    let id = u.as_ref().and_then(|u| u.id);
    let own = id.is_some() && id == app().session().and_then(|s| s.user.id);
    let old = u.clone().unwrap_or_default();
    body.add_widget(&kit::section(&tr("Rôle")));
    let role = Rc::new(Cell::new(old.role.unwrap_or_default()));
    let r = role.clone();
    let choice = kit::choice(&roles(), &role.get(), move |x| r.set(x));
    choice.set_enabled(!own);
    body.add_widget(&choice);

    body.add_widget(&kit::section(&tr("Compte")));
    let v = VBoxLayout::with_spacing(12);
    let fields = [LineEdit::new(), LineEdit::new(), LineEdit::new(), LineEdit::new()];
    let values = [Some(old.username.clone()), old.first_name.clone(), old.last_name.clone(), old.email.clone()];
    for ((f, l), x) in fields.iter().zip([tr("Nom d'utilisateur"), tr("Prénom"), tr("Nom"), tr("Adresse e-mail")]).zip(values) {
        f.set_text(x.unwrap_or_default());
        f.set_keyboard(KeyboardInput::Text, ReturnKey::Next);
        field(&v, &l, f);
    }
    fields[3].set_keyboard(KeyboardInput::Email, ReturnKey::Done);
    let password = LineEdit::password();
    if id.is_none() {
        field(&v, &tr("Mot de passe"), &password);
    }
    body.add_widget(&v);

    // Groupes et accès : après la création, le compte ayant alors un identifiant
    let mine = kit::chosen(groups.iter().filter(|g| g.members.iter().any(|m| Some(m.id) == id)).map(|g| g.id));
    let before = mine.borrow().clone();
    if id.is_some() && !groups.is_empty() {
        body.add_widget(&kit::section(&tr("Groupes")));
        let mut g = Group::new();
        for x in &groups {
            let (c, gid) = (mine.clone(), x.id);
            g.check(&x.name, &tr1("{0} membre(s)", x.members.len()), 0, before.contains(&gid), move |on| kit::toggle(&c, gid, on));
        }
        body.add_widget(&g.build());
    }
    let sees_all = Rc::new(Cell::new(access.as_ref().is_none_or(|a| !a.restricted)));
    let given = kit::chosen(access.iter().flat_map(|a| a.elements.iter().map(|e| e.id)));
    if access.is_some() && !own {
        body.add_widget(&kit::section(&tr("Accès")));
        let tree = kit::elements(&given);
        tree.set_visible(!sees_all.get());
        let mut g = Group::new();
        let (s, t) = (sees_all.clone(), tree.clone());
        g.switch(None, &tr("Voit tout ThermoBox"), &tr("Sinon : ce qui est coché, son contenu, et ce que ses groupes lui ouvrent."), sees_all.get(), move |on| {
            s.set(on);
            t.set_visible(!on);
        });
        body.add_widget(&g.build());
        body.add_widget(&tree);
    }

    let save = kit::main_button(&tr("Enregistrer"));
    body.add_widget(&save);
    let n = nav.clone();
    let has_access = access.is_some() && !own;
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
            role: (!own).then(|| role.get()),
            first_name: opt(1, &old.first_name),
            last_name: opt(2, &old.last_name),
            email: opt(3, &old.email),
        };
        let now = mine.borrow().clone();
        let changed: Vec<Team> = groups.iter().filter(|g| now.contains(&g.id) != before.contains(&g.id)).cloned().collect();
        let (restricted, elements) = (!sees_all.get(), given.borrow().iter().copied().collect::<Vec<_>>());
        let n = n.clone();
        call(
            move |a| {
                let Some(id) = id else { return a.post::<_, Value>("/users", &ch).map(|_| ()) };
                a.put::<_, Value>(&format!("/users/{id}"), &ch)?;
                if has_access {
                    a.put::<_, Access>(&format!("/users/{id}/access"), &json!({ "restricted": restricted, "elements": elements }))?;
                }
                for g in changed {
                    let mut members: Vec<i64> = g.members.iter().map(|m| m.id).filter(|m| *m != id).collect();
                    if now.contains(&g.id) {
                        members.push(id);
                    }
                    let body = GroupRequest { name: g.name, description: g.description, members, elements: g.elements.iter().map(|e| e.id).collect() };
                    a.put::<_, Team>(&format!("/groups/{}", g.id), &body)?;
                }
                Ok(())
            },
            move |_| {
                app().toast(&tr("Enregistré"), Tone::Success);
                n.back();
            },
        );
    });
    let Some(id) = id.filter(|_| !own) else { return };
    let name = old.username.clone();
    let mut g = Group::new();
    let who = name.clone();
    g.go(StandardIcon::Lock, &tr("Mot de passe provisoire…"), &tr("Le sien ne fonctionnera plus ; il en choisira un à sa prochaine connexion."), move || {
        let who = who.clone();
        ui::confirm(&tr1("Mot de passe provisoire pour {0} ?", &who), &tr("Son mot de passe actuel ne marche plus ; il choisira le sien à sa prochaine connexion."), &tr("Créer"), false, move || {
            let who = who.clone();
            call(
                move |a| a.send_q::<Value, ProvisionalPassword>("POST", &format!("/users/{id}/provisional-password"), &[], None),
                move |p| handover(vec![(who.clone(), p.password, p.expires_at)]),
            );
        });
    });
    let n = nav.clone();
    g.go(StandardIcon::Delete, &tr("Supprimer le compte"), "", move || {
        let n = n.clone();
        ui::confirm(&tr1("Supprimer {0} ?", &name), &tr("Il ne pourra plus se connecter."), &tr("Supprimer"), true, move || {
            let n = n.clone();
            call(move |a| a.delete::<Value>(&format!("/users/{id}")), move |_| {
                app().toast(&tr("Supprimé"), Tone::Neutral);
                n.back();
            });
        });
    });
    body.add_widget(&g.build());
}

/// Mots de passe provisoires : affichés une seule fois, à transmettre.
fn handover(list: Vec<(String, String, Option<String>)>) {
    let v = VBoxLayout::with_spacing(12);
    v.add_widget(&ui::wrap(&tr("Ces mots de passe ne seront plus affichés. Chacun choisira le sien à sa première connexion.")));
    let mut g = Group::new();
    for (u, p, exp) in &list {
        let l = Label::styled(p, TextStyle::Monospace);
        let exp = exp.as_deref().and_then(format::parse_str).map(|d| tr1("expire le {0}", format::ddmm(d))).unwrap_or_default();
        g.with(None, u, &exp, &l);
    }
    v.add_widget(&g.build());
    let d = Dialog::new(&app().win, &tr("À transmettre maintenant"));
    d.set_content(&kit::scrolled(&v));
    d.add_button("copy", &tr("Copier"), ButtonRole::Default);
    d.add_button("done", &tr("Terminé"), ButtonRole::Cancel);
    let text = list.iter().map(|(u, p, _)| format!("{u}\t{p}")).collect::<Vec<_>>().join("\n");
    let dd = d.clone();
    d.response().connect(move |r| {
        if r == "copy" {
            app().app.set_clipboard_text(&text).or_toast();
            app().toast(&tr("Copié"), Tone::Success);
        } else {
            dd.close();
        }
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

// ── Fiche d'un groupe ───────────────────────────────────────────────────

fn group(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let (root, body, head) = kit::titled(&if id.is_some() { tr("Groupe") } else { tr("Nouveau groupe") }, "");
    let n = nav.clone();
    waiting(
        &body,
        |a| Ok((a.get::<Vec<Team>>("/groups", &[])?, a.get::<Vec<User>>("/users", &[])?)),
        move |body, (groups, mut users)| {
            let g = groups.into_iter().find(|g| Some(g.id) == id);
            if let Some(g) = &g {
                head.set(&g.name, &tr1("{0} membre(s)", g.members.len()));
            }
            users.sort_by(|a, b| format::cmp_names(&a.username, &b.username));
            let v = VBoxLayout::with_spacing(12);
            let (name, about) = (LineEdit::new(), LineEdit::new());
            name.set_text(g.as_ref().map(|g| g.name.clone()).unwrap_or_default());
            about.set_text(g.as_ref().and_then(|g| g.description.clone()).unwrap_or_default());
            field(&v, &tr("Nom"), &name);
            field(&v, &tr("Description (facultative)"), &about);
            body.add_widget(&v);
            let members = kit::chosen(g.iter().flat_map(|g| g.members.iter().map(|m| m.id)));
            body.add_widget(&kit::section(&tr("Membres")));
            let mut l = Group::new();
            for u in &users {
                let (c, uid) = (members.clone(), u.id.unwrap_or(0));
                let on = members.borrow().contains(&uid);
                l.check(&u.username, &full_name(u), 0, on, move |on| kit::toggle(&c, uid, on));
            }
            body.add_widget(&l.build());
            let given = kit::chosen(g.iter().flat_map(|g| g.elements.iter().map(|e| e.id)));
            body.add_widget(&kit::section(&tr("Donne accès à")));
            body.add_widget(&ui::dim(&tr("Ses membres voient en plus ce qui est coché, avec tout ce que cela contient.")));
            body.add_widget(&kit::elements(&given));
            let save = kit::main_button(&tr("Enregistrer"));
            body.add_widget(&save);
            let nav = n.clone();
            save.clicked().connect(move |_| {
                let title = name.text().trim().to_string();
                if title.is_empty() {
                    return app().toast(&tr("Donne-lui un nom"), Tone::Warning);
                }
                let text = about.text().trim().to_string();
                let body = GroupRequest {
                    name: title,
                    description: (!text.is_empty()).then_some(text),
                    members: members.borrow().iter().copied().collect(),
                    elements: given.borrow().iter().copied().collect(),
                };
                let nav = nav.clone();
                call(
                    move |a| match id {
                        Some(id) => a.put::<_, Team>(&format!("/groups/{id}"), &body),
                        None => a.post::<_, Team>("/groups", &body),
                    },
                    move |g| {
                        app().toast(&tr1("Groupe « {0} » enregistré", g.name), Tone::Success);
                        nav.back();
                    },
                );
            });
            let Some(g) = g else { return };
            let mut l = Group::new();
            let nav = n.clone();
            l.go(StandardIcon::Delete, &tr("Supprimer le groupe"), &tr("Ses membres gardent leurs propres accès."), move || {
                let (nav, id) = (nav.clone(), g.id);
                ui::confirm(&tr1("Supprimer {0} ?", &g.name), &tr("Ses membres gardent leurs propres accès."), &tr("Supprimer"), true, move || {
                    let nav = nav.clone();
                    call(move |a| a.delete::<Value>(&format!("/groups/{id}")), move |_| {
                        nav.back();
                    });
                });
            });
            body.add_widget(&l.build());
        },
    );
    root
}

// ── Import ──────────────────────────────────────────────────────────────

thread_local! {
    /// Fichier envoyé, en attente de vérification.
    static SESSION: RefCell<Option<ImportSession>> = const { RefCell::new(None) };
}

const FIELDS: [(&str, &str); 5] = [("FIRST_NAME", "Prénom"), ("LAST_NAME", "Nom"), ("EMAIL", "Adresse e-mail"), ("USERNAME", "Nom d'utilisateur"), ("ROLE", "Rôle")];

pub fn import(m: &Rc<Manage>) {
    let (a, nav) = (app(), m.nav.clone());
    a.app
        .pick_file(&a.win, &tr("Importer des utilisateurs"), &[FileFilter::new(&tr("Classeurs et CSV"), &["xlsx", "xls", "csv", "ods", "txt"])], move |path| {
            let Some(path) = path else { return };
            let Ok(bytes) = std::fs::read(&path) else { return };
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("import.csv").to_string();
            call(
                move |a| a.send_bytes::<ImportSession>("POST", "/users/import/file", &[("name", name.clone())], &bytes, "application/octet-stream"),
                move |s| {
                    SESSION.with(|x| *x.borrow_mut() = Some(s));
                    let _ = nav.push("import");
                },
            );
        })
        .or_toast();
}

fn import_page(nav: &Navigator) -> ScrollArea {
    let Some(s) = SESSION.with(|x| x.borrow().clone()) else { return page(&tr("Importer des utilisateurs"), "").0 };
    let (root, body) = page(&tr("Importer"), &tr2("{0}, {1} ligne(s)", &s.source, s.row_count));
    body.add_widget(&kit::section(&tr("Quelle colonne donne…")));
    let mut columns: Vec<(Option<String>, String)> = vec![(None, tr("Aucune"))];
    columns.extend(s.columns.iter().map(|c| (Some(c.clone()), c.clone())));
    let mapping: Rc<RefCell<HashMap<String, String>>> = Rc::new(RefCell::new(s.suggested.clone()));
    let v = VBoxLayout::with_spacing(12);
    for (key, label) in FIELDS {
        let m = mapping.clone();
        let now = s.suggested.get(key).cloned();
        field(&v, &tr(label), &kit::combo(&columns, &now, move |c| {
            match c {
                Some(c) => m.borrow_mut().insert(key.into(), c),
                None => m.borrow_mut().remove(key),
            };
        }));
    }
    body.add_widget(&v);
    body.add_widget(&kit::section(&tr("Rôle par défaut")));
    let role = Rc::new(Cell::new(UserRole::Viewer));
    let r = role.clone();
    body.add_widget(&kit::choice(&roles(), &UserRole::Viewer, move |x| r.set(x)));
    let days = NumberField::new(1.0, 90.0, 1.0);
    days.set_value(14.0);
    field(&body, &tr("Validité des mots de passe provisoires (jours)"), &days);
    let check = PushButton::new(&tr("Vérifier"));
    check.set_style(ButtonStyle::Tonal);
    kit::action(&check, true);
    body.add_widget(&check);
    let result = VBoxLayout::with_spacing(8);
    body.add_widget(&result);
    let create = kit::main_button(&tr("Créer les comptes"));
    create.set_enabled(false);
    body.add_widget(&create);
    let options = Rc::new(move || ImportOptions { mapping: mapping.borrow().clone(), default_role: role.get(), validity_days: days.value() as u32 });
    let (o, sid, c2) = (options.clone(), s.id.clone(), create.clone());
    check.clicked().connect(move |_| {
        let (o, sid, result, create) = (o(), sid.clone(), result.clone(), c2.clone());
        call(
            move |a| a.post::<_, ImportCheck>(&format!("/users/import/{sid}/check"), &o),
            move |c| {
                result.clear();
                result.add_widget(&ui::message(
                    &tr1("{0} compte(s) à créer", c.create),
                    &tr2("{0} doublon(s), {1} ligne(s) invalide(s)", c.duplicates, c.invalid),
                    if c.invalid > 0 { Tone::Warning } else { Tone::Success },
                ));
                let mut g = Group::new();
                for row in c.rows.iter().filter(|r| r.status != "CREATE").take(20) {
                    let who = row.username.clone().or(row.email.clone()).unwrap_or_else(|| tr1("ligne {0}", row.line));
                    g.info(StandardIcon::Warning, &who, &row.problems.join(", "));
                }
                if !g.is_empty() {
                    result.add_widget(&g.build());
                }
                create.set_text(tr1("Créer {0} compte(s)", c.create));
                create.set_enabled(c.create > 0);
            },
        );
    });
    let (sid, nav) = (s.id.clone(), nav.clone());
    create.clicked().connect(move |_| {
        let (o, sid, nav) = (options(), sid.clone(), nav.clone());
        call(
            move |a| a.post::<_, ImportResult>(&format!("/users/import/{sid}/confirm"), &o),
            move |r| {
                app().toast(&tr1("{0} compte(s) créé(s)", r.created.len()), Tone::Success);
                nav.back();
                if !r.created.is_empty() {
                    handover(r.created.into_iter().map(|c| (c.username, c.password, c.expires_at)).collect());
                }
            },
        );
    });
    root
}
