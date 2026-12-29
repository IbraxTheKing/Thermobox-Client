//! Connexion, comptes enregistrés, mot de passe à changer.

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, ReturnKey};

use crate::api::models::{LoginResponse, User};
use crate::api::{self, Api};
use crate::app::{app, request, spawn};
use crate::i18n::tr;
use crate::store::Account;
use crate::{labelled, titled as screen, row, ui};

pub fn page() -> ScrollArea {
    let (root, body) = screen("ThermoBox", &tr("Connexion"));
    let a = app();
    if let Some(n) = a.notice.borrow_mut().take() {
        body.add_widget(&ui::message("", &n, Tone::Warning));
    }
    let (server, user, password) = (LineEdit::new(), LineEdit::new(), LineEdit::password());

    // Les comptes de cet appareil : un toucher les ouvre (ou remplit le formulaire).
    let known = a.accounts.borrow().sorted();
    if !known.is_empty() {
        let (card, v) = ui::panel(&tr("Comptes enregistrés"));
        for acc in known.iter().cloned() {
            let detail = format!("{}{}", a.server_label(&acc.server), if acc.openable() { String::new() } else { format!(" · {}", tr("Mot de passe à saisir")) });
            let (s, u, p) = (server.clone(), user.clone(), password.clone());
            v.add_widget(&row(
                StandardIcon::User,
                &acc.user.username.clone(),
                &detail,
                Some(Box::new(move || {
                    if acc.openable() {
                        app().open_account(&acc);
                    } else {
                        s.set_text(api::readable(&acc.server));
                        u.set_text(&acc.user.username);
                        p.set_focus();
                    }
                })),
            ));
        }
        body.add_widget(&card);
    }

    let (card, v) = ui::panel(&if known.is_empty() { tr("Se connecter") } else { tr("Un autre compte") });
    if let Some(last) = known.first() {
        server.set_text(api::readable(&last.server));
    }
    server.set_placeholder_text("thermobox.exemple.fr");
    server.set_keyboard(KeyboardInput::Url, ReturnKey::Next);
    labelled(&v, &tr("Serveur"), &server);
    user.set_keyboard(KeyboardInput::Text, ReturnKey::Next);
    labelled(&v, &tr("Nom d'utilisateur"), &user);
    labelled(&v, &tr("Mot de passe"), &password);
    let error = ui::wrap("");
    error.set_tone(Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    let go = PushButton::new(&tr("Se connecter"));
    go.set_style(ButtonStyle::Accent);
    v.add_widget(&go);
    body.add_widget(&card);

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
                            e.message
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
    let (card, v) = ui::panel(&tr("Mot de passe"));
    let fields = [LineEdit::password(), LineEdit::password(), LineEdit::password()];
    for (f, l) in fields.iter().zip([tr("Mot de passe actuel"), tr("Nouveau mot de passe"), tr("Encore une fois")]) {
        labelled(&v, &l, f);
    }
    let error = ui::wrap("");
    error.set_tone(Tone::Error);
    error.set_visible(false);
    v.add_widget(&error);
    let go = PushButton::new(&tr("Changer le mot de passe"));
    go.set_style(ButtonStyle::Accent);
    v.add_widget(&go);
    body.add_widget(&card);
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
