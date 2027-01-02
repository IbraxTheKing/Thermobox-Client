//! HTTPS du serveur (Serveur › Réglages, administrateurs) : l'activer à côté
//! de HTTP, voir l'empreinte de son certificat. Partagé par l'ordinateur et le
//! téléphone.

use nativeui::prelude::*;
use serde_json::json;

use crate::api::models::{HttpsStatus, ServerInfo};
use crate::app::{app, request};
use crate::i18n::{tr, tr1};
use crate::{format, ui};

pub fn available() -> bool {
    let a = app();
    a.session().map(|s| a.server_features(&s.api.base).iter().any(|f| f == "https")).unwrap_or(false)
}

/// L'interrupteur et ce qu'il faut savoir, dans `host`.
pub fn render(host: &VBoxLayout) {
    let host = host.clone();
    request(
        |a| a.get::<HttpsStatus>("/server/https", &[]),
        move |r| match r {
            Ok(s) => show(&host, s),
            Err(e) => {
                host.clear();
                host.add_widget(&ui::message("", &e.message, Tone::Warning));
            }
        },
    );
}

fn show(host: &VBoxLayout, s: HttpsStatus) {
    host.clear();
    let row = HBoxLayout::with_spacing(12);
    let t = VBoxLayout::with_spacing(2);
    t.set_hexpand(true);
    let only = s.http_enabled == Some(false);
    t.add_widget(&Label::styled(&if only { tr("HTTPS seulement") } else { tr("HTTPS en plus de HTTP") }, TextStyle::Strong));
    t.add_widget(&ui::dim(&if only {
        tr("Tous les échanges sont chiffrés : ce serveur ne répond pas en HTTP.")
    } else {
        tr1("Chiffre les échanges, mots de passe compris, sur le port {0}. HTTP continue de répondre.", s.port)
    }));
    row.add_widget(&t);
    let on = Switch::new(s.enabled);
    on.set_accessible_name("HTTPS");
    on.set_valign(Align::Center);
    on.set_enabled(!s.locked);
    row.add_widget(&on);
    host.add_widget(&row);
    if s.locked {
        host.add_widget(&ui::dim(&tr("Réglé sur la machine du serveur (THERMOBOX_HTTPS).")));
    }
    if let Some(e) = &s.error {
        host.add_widget(&ui::message(&tr("HTTPS n'a pas démarré"), e, Tone::Error));
    }
    if let (true, Some(fp)) = (s.running, &s.fingerprint) {
        if s.self_signed == Some(true) {
            host.add_widget(&ui::dim(&tr("Le serveur a créé son certificat : chaque appareil demande une fois de comparer cette empreinte.")));
        }
        host.add_widget(&Label::styled(&tr("Empreinte du certificat (SHA-256)"), TextStyle::Strong));
        let l = Label::styled(fp, TextStyle::Monospace);
        l.set_word_wrap(true);
        host.add_widget(&l);
        if let Some(d) = s.valid_until.as_deref().and_then(format::parse_str) {
            host.add_widget(&ui::dim(&tr1("Valable jusqu'au {0}", format::long_date(d))));
        }
    }
    let h = host.clone();
    on.toggled().connect(move |v| {
        let (v, h) = (*v, h.clone());
        request(
            move |a| a.put::<_, HttpsStatus>("/server/https", &json!({ "enabled": v })),
            move |r| match r {
                Ok(s) => {
                    show(&h, s);
                    app().toast(&if v { tr("HTTPS activé") } else { tr("HTTPS désactivé") }, Tone::Success);
                    // Le serveur annonce son port HTTPS
                    request(
                        |a| a.get::<ServerInfo>("/server", &[]),
                        |r| {
                            if let (Ok(i), Some(s)) = (r, app().session()) {
                                app().remember_server(&s.api.base, i);
                            }
                        },
                    );
                }
                Err(e) => {
                    app().toast(&e.message, Tone::Error);
                    render(&h);
                }
            },
        );
    });
}
