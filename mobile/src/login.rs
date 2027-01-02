//! Connexion, comptes enregistrés, mot de passe à changer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, ReturnKey};

use crate::api::models::{LoginResponse, User};
use crate::api::{self, Api};
use crate::app::{app, request, spawn};
use crate::i18n::tr;
use crate::invitations::Signup;
use crate::store::Account;
use crate::kit::{self, page as screen, Group};
use crate::{labelled, ui};

pub fn page() -> ScrollArea {
    let (root, body) = screen(&tr("Bonjour"), &tr("La température de chaque salle, en un coup d'œil."));
    let a = app();
    if let Some(n) = a.notice.borrow_mut().take() {
        body.add_widget(&ui::message("", &n, Tone::Warning));
    }
    let (server, user, password) = (LineEdit::new(), LineEdit::new(), LineEdit::password());

    // Les comptes de cet appareil : un toucher les ouvre (ou remplit le formulaire).
    let known = a.accounts.borrow().sorted();
    if !known.is_empty() {
        let mut g = Group::new();
        for acc in known.iter().cloned() {
            let detail = format!("{}{}", a.server_label(&acc.server), if acc.openable() { String::new() } else { format!(", {}", tr("Mot de passe à saisir")) });
            let (s, u, p) = (server.clone(), user.clone(), password.clone());
            g.go(
                StandardIcon::User,
                &acc.user.username.clone(),
                &detail,
                move || {
                    if acc.openable() {
                        app().open_account(&acc);
                    } else {
                        s.set_text(api::readable(&acc.server));
                        u.set_text(&acc.user.username);
                        p.set_focus();
                    }
                },
            );
        }
        body.add_widget(&g.build());
    }

    if !known.is_empty() {
        body.add_widget(&kit::section(&tr("Un autre compte")));
    }
    let v = VBoxLayout::with_spacing(12);
    if let Some(last) = known.first() {
        server.set_text(api::readable(&last.server));
    }
    server.set_placeholder_text("thermobox.exemple.fr");
    server.set_keyboard(KeyboardInput::Url, ReturnKey::Next);
    labelled(&v, &tr("Serveur"), &server);
    let (s, u) = (server.clone(), user.clone());
    v.add_widget(&crate::nearby::list(move |found| {
        let mut g = Group::new();
        for f in found {
            let (name, detail) = crate::nearby::label(f);
            let (s, u, base) = (s.clone(), u.clone(), f.base.clone());
            g.go(StandardIcon::Server, &name, &detail, move || {
                s.set_text(api::readable(&base));
                u.set_focus();
            });
        }
        g.build()
    }));
    user.set_keyboard(KeyboardInput::Text, ReturnKey::Next);
    labelled(&v, &tr("Nom d'utilisateur"), &user);
    labelled(&v, &tr("Mot de passe"), &password);
    let error = ui::wrap("");
    error.set_tone(Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    let go = kit::main_button(&tr("Se connecter"));
    v.add_widget(&go);
    let create = PushButton::new(&tr("Créer un compte"));
    create.set_style(ButtonStyle::Flat);
    create.set_halign(Align::Center);
    v.add_widget(&create);
    body.add_widget(&v);
    let (s, u, p) = (server.clone(), user.clone(), password.clone());
    create.clicked().connect(move |_| register(&s, &u, &p));

    let u = user.clone();
    server.return_pressed().connect(move |_| u.set_focus());
    let p = password.clone();
    user.return_pressed().connect(move |_| p.set_focus());
    let submit = {
        let (server, user, password, go) = (server.clone(), user.clone(), password.clone(), go.clone());
        move || {
            let fail = |t: &str| {
                error.set_text(t);
                error.set_visible(true);
            };
            let Some(base) = api::to_base(&server.text()) else { return fail(&tr("Indique l'adresse du serveur")) };
            let (username, pass) = (user.text().trim().to_string(), password.text());
            if username.is_empty() || pass.is_empty() {
                return fail(&tr("Nom d'utilisateur et mot de passe obligatoires"));
            }
            error.set_visible(false);
            go.set_enabled(false);
            let (b, error, go) = (base.clone(), error.clone(), go.clone());
            spawn(
                move || Api::new(&b, None).post::<_, LoginResponse>("/auth/login", &serde_json::json!({ "username": username, "password": pass })),
                move |r| {
                    go.set_enabled(true);
                    let text = match r {
                        Ok(r) => {
                            let acc = Account {
                                key: Account::key_of(&base, &r.user.username),
                                server: base.clone(),
                                user: r.user.clone(),
                                token: Some(r.token.clone()),
                                expires_at: r.expires_at.clone(),
                                seen: 0,
                            };
                            return app().begin(acc, r.user);
                        }
                        Err(e) if e.certificate.is_some() => {
                            let (host, fp) = e.certificate.clone().unwrap();
                            let go = go.clone();
                            ui::trust_dialog(&host, &fp, move || go.click());
                            tr("Compare l'empreinte du certificat pour continuer.")
                        }
                        Err(e) if e.is(401) => tr("Nom d'utilisateur ou mot de passe incorrect"),
                        Err(e) if e.is(429) => tr("Trop de tentatives : réessaie dans quelques minutes"),
                        Err(e) => e.message,
                    };
                    error.set_text(&text);
                    error.set_visible(true);
                },
            );
        }
    };
    let submit = std::rc::Rc::new(submit);
    let s = submit.clone();
    go.clicked().connect(move |_| s());
    password.return_pressed().connect(move |_| submit());
    root
}

/// Nouveau mot de passe ; `forced` : le provisoire doit être remplacé avant
/// d'entrer.
pub fn new_password(forced: bool) -> ScrollArea {
    let (root, body) = screen(&tr("Nouveau mot de passe"), &if forced { tr("Ton mot de passe est provisoire : choisis le tien pour continuer.") } else { String::new() });
    let v = VBoxLayout::with_spacing(12);
    let fields = [LineEdit::password(), LineEdit::password(), LineEdit::password()];
    for (f, l) in fields.iter().zip([tr("Mot de passe actuel"), tr("Nouveau mot de passe"), tr("Encore une fois")]) {
        labelled(&v, &l, f);
    }
    let error = ui::wrap("");
    error.set_tone(Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    let go = kit::main_button(&tr("Changer le mot de passe"));
    v.add_widget(&go);
    body.add_widget(&v);
    if forced {
        let out = PushButton::new(&tr("Se déconnecter"));
        out.set_style(ButtonStyle::Flat);
        out.clicked().connect(|_| app().log_out());
        body.add_widget(&out);
    }
    let b = go.clone();
    go.clicked().connect(move |_| {
        let [current, next, again] = [0, 1, 2].map(|i| fields[i].text());
        let fail = |t: String| {
            error.set_text(t);
            error.set_visible(true);
        };
        if next != again {
            return fail(tr("Les deux mots de passe sont différents"));
        }
        if current.is_empty() || next.is_empty() {
            return fail(tr("Mot de passe obligatoire"));
        }
        error.set_visible(false);
        b.set_enabled(false);
        let (b, error, fields) = (b.clone(), error.clone(), fields.clone());
        request(
            move |a| {
                a.post::<_, serde_json::Value>("/auth/password", &serde_json::json!({ "currentPassword": current, "newPassword": next }))?;
                a.get::<User>("/auth/me", &[])
            },
            move |r| {
                b.set_enabled(true);
                match r {
                    Ok(user) => {
                        let a = app();
                        a.toast(&tr("Mot de passe changé"), Tone::Success);
                        fields.iter().for_each(|f| f.set_text(""));
                        let key = a.session().map(|s| s.key);
                        let acc = a.accounts.borrow().list.iter().find(|x| Some(&x.key) == key.as_ref()).cloned();
                        if let (true, Some(acc)) = (forced, acc) {
                            a.begin(acc, user);
                        }
                    }
                    Err(e) => {
                        error.set_text(if e.code.as_deref() == Some("wrong_password") { tr("Le mot de passe actuel est incorrect") } else { e.message });
                        error.set_visible(true);
                    }
                }
            },
        );
    });
    root
}

/// Créer un compte, si le serveur l'accepte (parfois avec un code
/// d'invitation) : il commence comme lecteur.
fn register(server: &LineEdit, user: &LineEdit, password: &LineEdit) {
    let v = VBoxLayout::with_spacing(12);
    // En haut de la feuille : un toast passerait derrière elle
    let error = ui::message("", "", Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    let fields = [LineEdit::new(), LineEdit::new(), LineEdit::password(), LineEdit::password()];
    fields[0].set_text(server.text());
    fields[0].set_keyboard(KeyboardInput::Url, ReturnKey::Next);
    labelled(&v, &tr("Serveur"), &fields[0]);
    let form = VBoxLayout::with_spacing(12);
    let signup = Signup::new(&fields[0], &form);
    v.add_widget(&signup.root);
    v.add_widget(&form);
    for (f, l) in fields[1..].iter().zip([tr("Nom d'utilisateur"), tr("Mot de passe (8 caractères au moins)"), tr("Encore une fois")]) {
        labelled(&form, &l, f);
    }
    signup.check(0);
    let (server, user, password) = (server.clone(), user.clone(), password.clone());
    // Ouvert jusqu'à la réponse : un code refusé ne fait pas tout retaper
    let open: Rc<RefCell<Option<Dialog>>> = Rc::default();
    let (o, busy) = (open.clone(), Rc::new(Cell::new(false)));
    let scroll = kit::scrolled(&v);
    let top = scroll.clone();
    let warn = Rc::new(move |t: String| {
        error.set_text(&t);
        error.set_visible(true);
        top.scroll_to(0.0);
        false
    });
    let d = kit::dialog_in(&tr("Créer un compte"), &scroll, &tr("Créer"), move || {
        if busy.get() {
            return false;
        }
        let Some(base) = api::to_base(&fields[0].text()) else { return warn(tr("Indique l'adresse du serveur")) };
        if let Some(t) = signup.problem() {
            return warn(t);
        }
        let (name, pass) = (fields[1].text().trim().to_string(), fields[2].text());
        if !(3..=50).contains(&name.chars().count()) || name.contains(' ') {
            return warn(tr("Nom d'utilisateur : entre 3 et 50 caractères, sans espace"));
        }
        if pass.chars().count() < 8 || pass.len() > 72 {
            return warn(tr("Mot de passe : au moins 8 caractères, 72 octets au plus"));
        }
        if pass != fields[3].text() {
            return warn(tr("Les deux mots de passe sont différents"));
        }
        busy.set(true);
        let (b, body) = (base.clone(), signup.body(&name, &pass));
        let (server, user, password) = (server.clone(), user.clone(), password.clone());
        let (o, busy, signup, warn) = (o.clone(), busy.clone(), signup.clone(), warn.clone());
        spawn(
            move || Api::new(&b, None).post::<_, serde_json::Value>("/users", &body),
            move |r| {
                busy.set(false);
                match r {
                    Ok(_) => {
                        if let Some(d) = o.borrow_mut().take() {
                            d.close();
                        }
                        server.set_text(api::readable(&base));
                        user.set_text(&name);
                        password.set_focus();
                        app().toast(&tr("Compte créé : tu peux maintenant te connecter."), Tone::Success);
                    }
                    Err(e) => {
                        warn(signup.refused(&e));
                    }
                }
            },
        );
        false
    });
    *open.borrow_mut() = Some(d);
}
