//! Mon profil — `pages/profile/` : nom d'utilisateur, prénom, nom et
//! adresse e-mail, mot de passe, ou suppression du compte.

use std::cell::RefCell;
use std::rc::Rc;

use nativeui::prelude::*;

use crate::api::models::{User, UserChanges, UserRole};
use crate::app::{app, request, Page};
use crate::i18n::tr;
use crate::ui;

pub struct Profile {
    root: ScrollArea,
    _view: View,
    avatar: RefCell<Option<Canvas>>,
    head: HBoxLayout,
    eyebrow: Label,
    username: LineEdit,
    username_error: Label,
    first: LineEdit,
    last: LineEdit,
    email: LineEdit,
    email_error: Label,
    role: Label,
    password: LineEdit,
    password_error: Label,
    confirmation: LineEdit,
    save: PushButton,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Profile>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Profile> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

fn role_name(r: UserRole) -> String {
    tr(match r {
        UserRole::Admin => "Administrateur",
        UserRole::Manager => "Gestionnaire",
        _ => "Lecteur",
    })
}

fn show_error(l: &Label, e: Option<String>) {
    l.set_visible(e.is_some());
    l.set_text(e.unwrap_or_default());
}

pub fn build() {
    let view = crate::views::view(nativeui::include_ui!("ui/views/profile.nuiv"));
    view.get::<PushButton>("remove").clicked().connect(|_| remove_account());
    let me = Rc::new(Profile {
        root: view.get("root"),
        avatar: RefCell::new(None),
        head: view.get("head"),
        eyebrow: view.get("eyebrow"),
        username: view.get("username"),
        username_error: view.get("username-error"),
        first: view.get("first"),
        last: view.get("last"),
        email: view.get("email"),
        email_error: view.get("email-error"),
        role: view.get("role"),
        password: view.get("password"),
        password_error: view.get("password-error"),
        confirmation: view.get("confirmation"),
        save: view.get("save"),
        _view: view,
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    me.save.clicked().connect(|_| page().submit());
    me.confirmation.return_pressed().connect(|_| page().submit());
    app().register("profile", &tr("Mon profil"), &me.root, me.clone());
}

impl Page for Profile {
    fn show(&self, _arg: Option<i64>) {
        let Some(s) = app().session() else { return };
        self.fill(&s.user);
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Mon profil"))
    }
}

impl Profile {
    fn fill(&self, u: &User) {
        let r = role_name(u.role.unwrap_or(UserRole::Viewer));
        self.eyebrow.set_text(&r);
        self.role.set_text(crate::i18n::tr1("Rôle : {0}", &r));
        self.username.set_text(&u.username);
        self.first.set_text(u.first_name.clone().unwrap_or_default());
        self.last.set_text(u.last_name.clone().unwrap_or_default());
        self.email.set_text(u.email.clone().unwrap_or_default());
        self.password.set_text("");
        self.confirmation.set_text("");
        for l in [&self.username_error, &self.email_error, &self.password_error] {
            show_error(l, None);
        }
        // Avatar : l'initiale, à la couleur d'accent.
        if let Some(old) = self.avatar.borrow_mut().take() {
            self.head.remove_widget(&old);
            old.delete_later();
        }
        let initial = crate::format::initial(&u.username);
        let av = ui::avatar(&initial, 64, crate::theme::accent_shown());
        av.set_valign(Align::Center);
        self.head.insert_widget(0, &av);
        *self.avatar.borrow_mut() = Some(av);
    }

    fn submit(&self) {
        let name = self.username.text().trim().to_string();
        let name_error = if name.is_empty() {
            Some(tr("Nom d'utilisateur obligatoire"))
        } else if !(3..=50).contains(&name.chars().count()) {
            Some(tr("Entre 3 et 50 caractères"))
        } else {
            None
        };
        let mail = self.email.text().trim().to_string();
        let email_error = (!mail.is_empty() && (mail.len() > 255 || !valid_email(&mail))).then(|| tr("Adresse e-mail invalide"));
        let pwd = self.password.text();
        let password_error = if pwd.is_empty() {
            None
        } else if pwd.chars().count() < 8 {
            Some(tr("Au moins 8 caractères"))
        } else if pwd.len() > 72 {
            Some(tr("Trop long (72 octets au plus)"))
        } else {
            None
        };
        show_error(&self.username_error, name_error.clone());
        show_error(&self.email_error, email_error.clone());
        show_error(&self.password_error, password_error.clone());
        if name_error.is_some() || email_error.is_some() || password_error.is_some() {
            return;
        }
        if !pwd.is_empty() && pwd != self.confirmation.text() {
            app().toast(&tr("Les mots de passe ne correspondent pas"), Tone::Error);
            return;
        }
        let Some(id) = app().session().and_then(|s| s.user.id) else { return };
        let changes = UserChanges {
            username: Some(name),
            password: (!pwd.is_empty()).then_some(pwd),
            role: None,
            first_name: Some(self.first.text().trim().to_string()),
            last_name: Some(self.last.text().trim().to_string()),
            email: Some(mail),
        };
        self.save.set_enabled(false);
        request(
            move |a| a.put::<_, User>(&format!("/users/{id}"), &changes),
            |r| {
                let p = page();
                p.save.set_enabled(true);
                match r {
                    Ok(user) => {
                        let a = app();
                        a.set_user(user.clone());
                        a.update_navigation();
                        p.fill(&user);
                        a.toast(&tr("Profil mis à jour"), Tone::Success);
                    }
                    Err(e) => {
                        let known = match e.message.as_str() {
                            "Username already taken" => Some(tr("Ce nom d'utilisateur est déjà pris")),
                            "Email address already used" => Some(tr("Cette adresse est déjà utilisée par un autre compte")),
                            "Invalid email address" => Some(tr("Adresse e-mail invalide")),
                            _ => None,
                        };
                        match known {
                            Some(m) => app().toast(&m, Tone::Error),
                            None if e.certificate.is_some() => app().error(&e),
                            None => app().toast(&format!("{} · {}", tr("Mise à jour impossible"), e.message), Tone::Error),
                        }
                    }
                }
            },
        );
    }
}

fn valid_email(m: &str) -> bool {
    let Some((user, domain)) = m.split_once('@') else { return false };
    !user.is_empty()
        && !user.contains(char::is_whitespace)
        && !domain.contains('@')
        && !domain.contains(char::is_whitespace)
        && domain.rsplit_once('.').map(|(a, b)| !a.is_empty() && !b.is_empty()).unwrap_or(false)
}

fn remove_account() {
    ui::confirm(
        &tr("Supprimer mon compte"),
        &tr("Es-tu sûr ? Cette action est irréversible."),
        &tr("Supprimer"),
        true,
        || {
            let a = app();
            let Some(s) = a.session() else { return };
            let Some(id) = s.user.id else { return };
            let key = s.key.clone();
            request(
                move |a| a.delete::<serde_json::Value>(&format!("/users/{id}")),
                move |r| match r {
                    Ok(_) => {
                        let a = app();
                        crate::notify::stop();
                        a.forget_account(&key);
                        *a.session.borrow_mut() = None;
                        *a.login_notice.borrow_mut() =
                            Some((tr("Compte supprimé"), tr("Ton compte a été supprimé."), Tone::Success));
                        a.show_login();
                    }
                    Err(e) => app().toast(&format!("{} · {}", tr("Suppression impossible"), e.message), Tone::Error),
                },
            );
        },
    );
}
