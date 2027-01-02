//! Qui peut créer un compte (`registration` de `GET /server`, ThermoBox
//! 27.1.1) et les invitations. Partagé par l'ordinateur et le téléphone.
//!
//! - à l'inscription (`Signup`) : le code d'invitation demandé, ou pas de
//!   formulaire quand seul un administrateur crée les comptes ;
//! - dans Gérer, pour un administrateur (`render`) : créer une invitation,
//!   dont le code n'est montré qu'une fois, et supprimer celles qui attendent.
//!
//! Un serveur plus ancien ne dit rien : tout le monde peut s'inscrire.

use std::cell::Cell;
use std::rc::Rc;

use nativeui::prelude::*;
use serde_json::{json, Value};

use crate::api::models::{Invitation, NewInvitation};
use crate::api::{self, ApiError};
use crate::app::{app, call, field_title, request, spawn, OrToast};
use crate::i18n::{tr, tr1};
use crate::{format, ui};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Public,
    Invitation,
    /// `admin` ou `disabled` : un administrateur crée les comptes.
    Closed,
}

impl Mode {
    fn of(s: Option<&str>) -> Self {
        match s {
            Some("invitation") => Self::Invitation,
            Some("admin" | "disabled") => Self::Closed,
            _ => Self::Public,
        }
    }

    /// Ce qu'un refus du serveur apprend de lui.
    fn told(code: Option<&str>) -> Option<Self> {
        match code {
            Some("invitation_invalid") => Some(Self::Invitation),
            Some("registration_admin" | "registration_disabled") => Some(Self::Closed),
            _ => None,
        }
    }
}

// ── À l'inscription ─────────────────────────────────────────────────────

pub struct Signup {
    /// À placer au-dessus du formulaire.
    pub root: VBoxLayout,
    server: LineEdit,
    form: VBoxLayout,
    code_box: VBoxLayout,
    code: LineEdit,
    closed: InfoBar,
    mode: Cell<Mode>,
    lookup: Cell<u32>,
}

impl Signup {
    /// `server` : le champ de l'adresse, suivi pendant la frappe ; `form` :
    /// le reste du formulaire, caché si les inscriptions sont fermées.
    pub fn new(server: &LineEdit, form: &VBoxLayout) -> Rc<Self> {
        let root = VBoxLayout::with_spacing(4);
        let closed = ui::message(&tr("Inscriptions fermées"), &tr("Sur ce serveur, un administrateur crée les comptes : demande-lui le tien."), Tone::Accent);
        root.add_widget(&closed);
        let code_box = VBoxLayout::with_spacing(4);
        let title = field_title(&tr("Code d'invitation"));
        code_box.add_widget(&title);
        let code = LineEdit::new();
        code.set_accessible_labelled_by(&title);
        code_box.add_widget(&code);
        code_box.add_widget(&ui::dim(&tr("Donné par un administrateur, il sert à créer un seul compte.")));
        root.add_widget(&code_box);
        let me = Rc::new(Self { root, server: server.clone(), form: form.clone(), code_box, code, closed, mode: Cell::new(Mode::Public), lookup: Cell::new(0) });
        me.set(Mode::Public);
        let m = Rc::downgrade(&me);
        server.text_changed().connect(move |_| {
            if let Some(m) = m.upgrade() {
                m.check(500);
            }
        });
        me
    }

    fn set(&self, mode: Mode) {
        self.mode.set(mode);
        self.root.set_visible(mode != Mode::Public);
        self.closed.set_visible(mode == Mode::Closed);
        self.code_box.set_visible(mode == Mode::Invitation);
        self.form.set_visible(mode != Mode::Closed);
    }

    /// Demande au serveur tapé qui peut s'inscrire, `wait` ms après la frappe.
    pub fn check(self: &Rc<Self>, wait: u32) {
        let n = self.lookup.get() + 1;
        self.lookup.set(n);
        let Some(base) = api::to_base(&self.server.text()) else { return self.set(Mode::Public) };
        let me = Rc::downgrade(self);
        Timer::single_shot(wait.into(), move || {
            let Some(m) = me.upgrade().filter(|m| m.lookup.get() == n) else { return };
            let (b, me) = (base.clone(), Rc::downgrade(&m));
            spawn(
                move || api::server_info(&b).map(|i| (b, i)),
                move |r| {
                    let Some(m) = me.upgrade().filter(|m| m.lookup.get() == n) else { return };
                    match r {
                        Ok((b, info)) => {
                            m.set(Mode::of(info.registration.as_deref()));
                            app().remember_server(&b, info);
                        }
                        Err(_) => m.set(Mode::Public),
                    }
                },
            );
        });
    }

    /// Ce qui manque avant d'envoyer.
    pub fn problem(&self) -> Option<String> {
        match self.mode.get() {
            Mode::Closed => Some(tr("Sur ce serveur, un administrateur crée les comptes : demande-lui le tien.")),
            Mode::Invitation if self.code.text().trim().is_empty() => Some(tr("Code d'invitation obligatoire")),
            _ => None,
        }
    }

    /// Le corps de `POST /users`.
    pub fn body(&self, username: &str, password: &str) -> Value {
        let mut v = json!({ "username": username, "password": password });
        if self.mode.get() == Mode::Invitation {
            v["invitation"] = self.code.text().trim().into();
        }
        v
    }

    /// Le refus du serveur en clair ; le formulaire demande ensuite ce qu'il veut.
    pub fn refused(&self, e: &ApiError) -> String {
        let before = self.mode.get();
        if let Some(mode) = Mode::told(e.code.as_deref()) {
            self.set(mode);
        }
        match e.code.as_deref() {
            Some("invitation_invalid") if before != Mode::Invitation => tr("Ce serveur demande un code d'invitation"),
            Some("invitation_invalid") => tr("Ce code d'invitation n'est pas valable, ou ne l'est plus"),
            Some("registration_admin" | "registration_disabled") => tr("Sur ce serveur, un administrateur crée les comptes : demande-lui le tien."),
            Some("registration_limited") => tr("Trop d'inscriptions en peu de temps : réessaie plus tard"),
            Some("busy") => tr("Le serveur est occupé : réessaie dans un instant"),
            _ if e.is(409) => tr("Ce nom d'utilisateur est déjà pris"),
            _ => e.message.clone(),
        }
    }

    pub fn clear(&self) {
        self.code.set_text("");
    }
}

// ── Gérer les invitations (administrateurs) ─────────────────────────────

/// Le serveur de la session demande-t-il une invitation pour s'inscrire ?
pub fn available() -> bool {
    let a = app();
    a.session().is_some_and(|s| s.admin() && a.servers.borrow().get(&s.api.base).is_some_and(|i| Mode::of(i.registration.as_deref()) == Mode::Invitation))
}

const DAYS: [u32; 4] = [1, 7, 30, 90];

/// Créer une invitation, et celles qui attendent, dans `host`.
pub fn render(host: &VBoxLayout) {
    host.clear();
    host.add_widget(&ui::wrap(&tr("Une personne invitée crée elle-même son compte avec un code. Elle est lecteur et ne voit aucune salle tant que tu ne lui donnes pas d'accès.")));
    let note = LineEdit::new();
    host.add_widget(&labelled(&tr("Pour qui (facultatif)"), &note));
    let names: Vec<String> = DAYS.iter().map(|d| tr1("{0} jour(s)", d)).collect();
    let days = ComboBox::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    days.set_current_index(Some(1));
    host.add_widget(&labelled(&tr("Valable"), &days));
    let create = ui::button(StandardIcon::Add, &tr("Créer une invitation"), ButtonStyle::Accent);
    create.set_halign(Align::End);
    host.add_widget(&create);
    host.add_widget(&Label::styled(&tr("En attente"), TextStyle::Strong));
    let list = VBoxLayout::with_spacing(6);
    host.add_widget(&list);
    load(&list);

    let (h, busy) = (host.clone(), Rc::new(Cell::new(false)));
    create.clicked().connect(move |_| {
        if busy.replace(true) {
            return;
        }
        let days = DAYS[days.current_index().unwrap_or(1).min(DAYS.len() - 1)];
        let text = note.text().trim().chars().take(200).collect::<String>();
        let (h, busy) = (h.clone(), busy.clone());
        request(
            move |a| a.post::<_, NewInvitation>("/invitations", &json!({ "days": days, "note": (!text.is_empty()).then_some(text) })),
            move |r| {
                busy.set(false);
                match r {
                    Ok(i) => made(&h, i),
                    Err(e) => app().error(&e),
                }
            },
        );
    });
}

fn labelled(title: &str, control: &impl Widget) -> VBoxLayout {
    let v = VBoxLayout::with_spacing(4);
    let l = field_title(title);
    v.add_widget(&l);
    control.set_hexpand(true);
    control.set_accessible_labelled_by(&l);
    v.add_widget(control);
    v
}

fn until(iso: &str) -> String {
    tr1("Valable jusqu'au {0}", format::long(format::parse_str(iso)))
}

/// Le code, montré une seule fois.
fn made(host: &VBoxLayout, i: NewInvitation) {
    host.clear();
    host.add_widget(&ui::message(&tr("Ce code ne sera plus affiché"), &tr("Transmets-le à la personne invitée, avec l'adresse du serveur. Il sert à créer un seul compte."), Tone::Warning));
    if let Some(s) = app().session() {
        host.add_widget(&ui::dim(&tr("Serveur ThermoBox")));
        host.add_widget(&Label::styled(&api::readable(&s.api.base), TextStyle::Strong));
    }
    host.add_widget(&ui::dim(&tr("Code d'invitation")));
    let code = Label::styled(&i.code, TextStyle::Monospace);
    code.set_word_wrap(true);
    host.add_widget(&code);
    host.add_widget(&ui::dim(&until(&i.expires_at)));
    let row = HBoxLayout::with_spacing(8);
    row.set_halign(Align::End);
    let back = ui::button(StandardIcon::Add, &tr("Autre invitation"), ButtonStyle::Flat);
    let h = host.clone();
    back.clicked().connect(move |_| {
        // Après le clic : le bouton fait partie de ce qui est effacé
        let h = h.clone();
        Timer::single_shot(0, move || render(&h));
    });
    row.add_widget(&back);
    let copy = ui::button(StandardIcon::Copy, &tr("Copier le code"), ButtonStyle::Accent);
    copy.clicked().connect(move |_| {
        app().app.set_clipboard_text(&i.code).or_toast();
        app().toast(&tr("Copié"), Tone::Success);
    });
    row.add_widget(&copy);
    host.add_widget(&row);
}

fn load(list: &VBoxLayout) {
    let l = list.clone();
    request(
        |a| a.get::<Vec<Invitation>>("/invitations", &[]),
        move |r| {
            l.clear();
            let all = match r {
                Ok(all) => all,
                Err(e) => {
                    l.add_widget(&ui::message("", &e.message, Tone::Error));
                    return;
                }
            };
            if all.is_empty() {
                l.add_widget(&ui::dim(&tr("Aucune invitation en attente")));
            }
            for i in all {
                let row = HBoxLayout::with_spacing(8);
                let t = VBoxLayout::new();
                t.set_hexpand(true);
                let name = ui::wrap(&i.note.clone().unwrap_or_else(|| tr("Sans note")));
                t.add_widget(&name);
                t.add_widget(&ui::dim(&until(&i.expires_at)));
                row.add_widget(&t);
                let del = ui::icon_button(StandardIcon::Delete, &tr("Supprimer l'invitation"));
                del.set_valign(Align::Center);
                let (again, id) = (l.clone(), i.id.clone());
                del.clicked().connect(move |_| {
                    let (l, id) = (again.clone(), id.clone());
                    ui::confirm(&tr("Supprimer l'invitation ?"), &tr("Son code ne permettra plus de créer un compte."), &tr("Supprimer"), true, move || {
                        let (l, id) = (l.clone(), id.clone());
                        call(move |a| a.delete::<Value>(&format!("/invitations/{id}")), move |_| load(&l));
                    });
                });
                row.add_widget(&del);
                l.add_widget(&row);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_register() {
        // Un serveur d'avant la 27.1.1 ne dit rien ; une valeur inconnue ne ferme pas le formulaire
        assert_eq!(Mode::of(None), Mode::Public);
        assert_eq!(Mode::of(Some("public")), Mode::Public);
        assert_eq!(Mode::of(Some("later")), Mode::Public);
        assert_eq!(Mode::of(Some("invitation")), Mode::Invitation);
        assert_eq!(Mode::of(Some("admin")), Mode::Closed);
        assert_eq!(Mode::of(Some("disabled")), Mode::Closed);
        assert_eq!(Mode::told(Some("invitation_invalid")), Some(Mode::Invitation));
        assert_eq!(Mode::told(Some("registration_admin")), Some(Mode::Closed));
        assert_eq!(Mode::told(None), None);
    }

    #[test]
    fn what_the_server_says() {
        let i: crate::api::models::ServerInfo = serde_json::from_str(r#"{"name":"ThermoBox","registration":"invitation"}"#).unwrap();
        assert_eq!(i.registration.as_deref(), Some("invitation"));
        let old: crate::api::models::ServerInfo = serde_json::from_str(r#"{"name":"ThermoBox"}"#).unwrap();
        assert_eq!(old.registration, None);
        let n: NewInvitation = serde_json::from_str(r#"{"id":"a","code":"xyz","note":null,"createdAt":"2027-01-02T10:00:00Z","expiresAt":"2027-01-09T10:00:00Z"}"#).unwrap();
        assert_eq!(n.code, "xyz");
    }
}
