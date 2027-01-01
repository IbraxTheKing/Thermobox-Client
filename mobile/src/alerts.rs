//! Alertes de température (administrateurs) : ce qui est en cours, les règles
//! et les canaux qui préviennent.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeui::prelude::*;
use nativeui_mobile::{KeyboardInput, Navigator, ReturnKey, Screen};
use serde_json::{json, Value};

use crate::api::models::{AlertChannel, AlertOverview, AlertRule, AlertRuleRoom};
use crate::app::{act, app, call, request};
use crate::colors::RoomState;
use crate::i18n::{tr, tr1, tr2};
use crate::kit::{self, field, Group};
use crate::{format, look, ui};

pub fn register(nav: &Navigator) {
    let n = nav.clone();
    nav.register("alerts", move |_| {
        let (root, body, head) = kit::titled(&tr("Alertes"), "");
        let host = VBoxLayout::with_spacing(8);
        host.add_widget(&ui::loading(&tr("Chargement…")));
        body.add_widget(&host);
        let n2 = n.clone();
        app().set_actions("alerts", vec![act(StandardIcon::Add, &tr("Nouvelle règle"), move || {
            let _ = n2.push("rule/new");
        })]);
        let n = n.clone();
        Screen::new(tr("Alertes"), &root).on_appear(move || load(&n, &host, &head))
    });
    let n = nav.clone();
    nav.register("rule", move |id| Screen::new(tr("Règle"), &rule(&n, id.parse().ok())));
    let n = nav.clone();
    nav.register("channel", move |id| Screen::new(tr("Canal"), &channel(&n, id.parse().ok())));
}

fn load(nav: &Navigator, host: &VBoxLayout, head: &kit::Headline) {
    let (nav, host, head) = (nav.clone(), host.clone(), head.clone());
    request(
        |a| a.get::<AlertOverview>("/alerts", &[]),
        move |r| {
            host.clear();
            match r {
                Ok(o) => show(&nav, &host, &head, o),
                Err(e) => {
                    host.add_widget(&ui::message("", &if e.missing() { tr("Ce serveur ne connaît pas encore les alertes (ThermoBox 26.12 ou plus récent).") } else { e.message }, Tone::Warning));
                }
            }
        },
    );
}

fn show(nav: &Navigator, host: &VBoxLayout, head: &kit::Headline, o: AlertOverview) {
    let watched = if o.status.enabled { tr1("{0} salle(s) surveillée(s)", o.status.watched_rooms) } else { tr("Désactivée sur ce serveur (THERMOBOX_ALERTS=false) : aucune salle n'est surveillée par lui.") };
    head.set(&match o.active.len() {
        0 => tr("Tout va bien"),
        1 => tr("1 alerte"),
        n => tr1("{0} alerte(s)", n),
    }, &watched);
    if let Some(e) = &o.status.last_error {
        host.add_widget(&ui::message(&tr("Erreur"), e, Tone::Error));
    }
    for e in &o.active {
        let l = look::state(RoomState::TooHot);
        let c = Card::new();
        c.set_background(Some(l.background));
        c.set_corner_radius(32);
        c.set_padding_margins(Margins { left: 20, top: 20, right: 20, bottom: 20 });
        let v = VBoxLayout::with_spacing(4);
        let text = |t: &str, s, color| {
            let l = Label::styled(t, s);
            l.set_foreground(Some(color));
            l.set_word_wrap(true);
            l
        };
        v.add_widget(&text(&e.room_name.clone().unwrap_or_default(), TextStyle::Title, l.ink));
        let line = HBoxLayout::with_spacing(8);
        let t = e.last_temperature.unwrap_or(e.temperature);
        let big = text(&format!("{}°", format::t(Some(t))), TextStyle::Display, l.ink);
        big.set_hexpand(true);
        line.add_widget(&big);
        let over = text(&format::delta(Some(t - e.setpoint)), TextStyle::Numeric, l.detail);
        over.set_valign(Align::Center);
        line.add_widget(&over);
        v.add_widget(&line);
        let since = e.exceeded_since.as_ref().and_then(format::parse);
        v.add_widget(&text(&format!("{}, {}", tr1("Au-dessus de la consigne depuis {0}", since.map(|d| format::duration((chrono::Local::now() - d).num_seconds())).unwrap_or_default()), tr1("règle « {0} »", &e.rule_name)), TextStyle::Body, l.detail));
        c.set_layout(&v);
        let (n, id) = (nav.clone(), e.room_id);
        c.on_click(move || {
            let _ = n.push(&format!("room/{id}"));
        });
        host.add_widget(&c);
    }
    for d in &o.failed_deliveries {
        host.add_widget(&ui::message(&tr1("Message non envoyé, {0}", &d.channel_name), d.last_error.as_deref().unwrap_or(""), Tone::Warning));
    }

    host.add_widget(&kit::section(&tr("Règles")));
    let mut g = Group::new();
    for r in &o.rules {
        let place = if r.global { tr("Toute l'installation") } else { r.scope.iter().filter_map(|s| s.name.clone()).collect::<Vec<_>>().join(", ") };
        let detail = format!("{}, {place}", tr2("{0} pendant {1}", format::delta(Some(r.tolerance)), format::duration(r.min_duration_seconds)));
        let (id, s) = (r.id, Switch::new(r.enabled));
        s.set_accessible_name(&r.name);
        s.toggled().connect(move |on| {
            let on = *on;
            call(move |a| a.put::<_, AlertRule>(&format!("/alerts/rules/{id}/enabled"), &json!({ "enabled": on })), |_| {});
        });
        let row = g.with(None, &r.name, &detail, &s);
        let n = nav.clone();
        row.on_click(move || {
            let _ = n.push(&format!("rule/{id}"));
        });
    }
    if o.rules.is_empty() {
        g.info(StandardIcon::Bell, &tr("Aucune règle"), &tr("Une règle dit quand alerter, pour quelles salles, et qui prévenir."));
    }
    let n = nav.clone();
    g.go(StandardIcon::Add, &tr("Nouvelle règle"), "", move || {
        let _ = n.push("rule/new");
    });
    host.add_widget(&g.build());

    host.add_widget(&kit::section(&tr("Canaux")));
    let mut g = Group::new();
    for c in &o.channels {
        let detail = match (&c.email, &c.webhook) {
            _ if c.secret_unreadable => tr("Secrets illisibles : modifie le canal pour les saisir à nouveau."),
            (Some(e), _) => e.recipients.join(", "),
            (_, Some(w)) => format!("{}, {}", w.format, w.url_preview.clone().unwrap_or_default()),
            _ => String::new(),
        };
        let (id, s) = (c.id, Switch::new(c.enabled));
        s.set_accessible_name(&c.name);
        s.toggled().connect(move |on| {
            let on = *on;
            call(move |a| a.put::<_, AlertChannel>(&format!("/alerts/channels/{id}/enabled"), &json!({ "enabled": on })), |_| {});
        });
        let row = g.with(Some(if c.kind == "EMAIL" { StandardIcon::Mail } else { StandardIcon::Link }), &c.name, &detail, &s);
        let n = nav.clone();
        row.on_click(move || {
            let _ = n.push(&format!("channel/{id}"));
        });
    }
    let n = nav.clone();
    g.go(StandardIcon::Add, &tr("Ajouter un canal"), &tr("E-mail ou webhook (Discord, Slack, Teams…)"), move || {
        let _ = n.push("channel/new");
    });
    host.add_widget(&g.build());
}

/// L'état des alertes, puis la fiche demandée.
fn fetched(body: &VBoxLayout, show: impl FnOnce(&VBoxLayout, AlertOverview) + 'static) {
    let (wait, b) = (ui::loading(&tr("Chargement…")), body.clone());
    body.add_widget(&wait);
    call(
        |a| a.get::<AlertOverview>("/alerts", &[]),
        move |o| {
            wait.set_visible(false);
            show(&b, o)
        },
    );
}

fn minutes(v: &VBoxLayout, title: &str, seconds: i64, max: f64) -> NumberField {
    let n = NumberField::new(0.0, max, 1.0);
    n.set_value((seconds / 60) as f64);
    field(v, title, &n);
    n
}

fn rule(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let (root, body, head) = kit::titled(&if id.is_some() { tr("Règle") } else { tr("Nouvelle règle") }, "");
    let nav = nav.clone();
    fetched(&body, move |body, o| {
        let old = o.rules.iter().find(|r| Some(r.id) == id).cloned();
        if let Some(r) = &old {
            head.set(&r.name, "");
        }
        let v = VBoxLayout::with_spacing(12);
        let name = LineEdit::new();
        name.set_text(old.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| tr("Trop chaud")));
        field(&v, &tr("Nom"), &name);
        // Un écart, pas une température : 1 °C valent 1,8 °F
        let unit = if format::fahrenheit() { 1.8 } else { 1.0 };
        let tolerance = NumberField::new(0.0, 20.0 * unit, 0.5);
        tolerance.set_digits(1);
        tolerance.set_value(old.as_ref().map(|r| r.tolerance).unwrap_or(1.0) * unit);
        field(&v, &tr2("{0} ({1})", tr("Tolérance au-dessus de la consigne"), format::symbol()), &tolerance);
        let get = |f: fn(&AlertRule) -> i64, d: i64| old.as_ref().map(f).unwrap_or(d);
        let after = minutes(&v, &tr("Alerter après (minutes)"), get(|r| r.min_duration_seconds, 900), 360.0);
        let clear = minutes(&v, &tr("Fin de l'alerte après (minutes)"), get(|r| r.clear_after_seconds, 600), 360.0);
        let remind = minutes(&v, &tr("Rappel tant que ça dure (minutes, 0 : aucun)"), get(|r| r.reminder_seconds, 0), 10080.0);
        body.add_widget(&v);

        let resolved = Rc::new(Cell::new(old.as_ref().is_none_or(|r| r.notify_resolution)));
        let global = Rc::new(Cell::new(old.as_ref().is_none_or(|r| r.global)));
        let scope = kit::chosen(old.iter().flat_map(|r| r.scope.iter().map(|s| s.id)));
        let tree = kit::elements(&scope);
        tree.set_visible(!global.get());
        let mut g = Group::new();
        let x = resolved.clone();
        g.switch(None, &tr("Prévenir du retour à la normale"), "", resolved.get(), move |on| x.set(on));
        let (x, t) = (global.clone(), tree.clone());
        g.switch(None, &tr("Toute l'installation"), &tr("Sinon : les bâtiments, étages et salles cochés"), global.get(), move |on| {
            x.set(on);
            t.set_visible(!on);
        });
        body.add_widget(&g.build());
        body.add_widget(&tree);

        body.add_widget(&kit::section(&tr("Canaux à prévenir")));
        let channels = kit::chosen(match &old {
            Some(r) => r.channels.iter().map(|c| c.id).collect::<Vec<_>>(),
            None => o.channels.iter().map(|c| c.id).collect(),
        });
        let mut g = Group::new();
        for c in &o.channels {
            let (x, cid) = (channels.clone(), c.id);
            let on = channels.borrow().contains(&cid);
            g.check(&c.name, &if c.kind == "EMAIL" { tr("E-mail") } else { tr("Webhook") }, 0, on, move |on| kit::toggle(&x, cid, on));
        }
        if o.channels.is_empty() {
            g.info(StandardIcon::Info, &tr("Aucun canal"), &tr("Sans canal, les alertes sont seulement gardées dans l'historique."));
        }
        body.add_widget(&g.build());

        let save = kit::main_button(&tr("Enregistrer"));
        body.add_widget(&save);
        let (n, enabled) = (nav.clone(), old.as_ref().is_none_or(|r| r.enabled));
        save.clicked().connect(move |_| {
            let title = name.text().trim().to_string();
            if title.is_empty() {
                return app().toast(&tr("Donne-lui un nom"), Tone::Warning);
            }
            if !global.get() && scope.borrow().is_empty() {
                return app().toast(&tr("Coche au moins un bâtiment, un étage ou une salle"), Tone::Warning);
            }
            let secs = |f: &NumberField| (f.value() * 60.0) as i64;
            let body = json!({
                "name": title, "enabled": enabled,
                "tolerance": (tolerance.value() / unit * 100.0).round() / 100.0,
                "minDurationSeconds": secs(&after), "clearAfterSeconds": secs(&clear), "reminderSeconds": secs(&remind),
                "notifyResolution": resolved.get(), "global": global.get(),
                "scope": if global.get() { Vec::new() } else { scope.borrow().iter().copied().collect::<Vec<_>>() },
                "channels": channels.borrow().iter().copied().collect::<Vec<_>>(),
            });
            let n = n.clone();
            call(
                move |a| match id {
                    Some(id) => a.put::<_, AlertRule>(&format!("/alerts/rules/{id}"), &body),
                    None => a.post::<_, AlertRule>("/alerts/rules", &body),
                },
                move |r| {
                    app().toast(&tr1("Règle « {0} » enregistrée", &r.name), Tone::Success);
                    n.back();
                },
            );
        });
        let Some(old) = old else { return };
        watched(body, &nav, old.id);
        let mut g = Group::new();
        let n = nav.clone();
        g.go(StandardIcon::Delete, &tr("Supprimer la règle"), &tr("Ses alertes en cours se terminent."), move || {
            let (n, id) = (n.clone(), old.id);
            ui::confirm(&tr1("Supprimer « {0} » ?", &old.name), &tr("Ses alertes en cours se terminent."), &tr("Supprimer"), true, move || {
                let n = n.clone();
                call(move |a| a.delete::<Value>(&format!("/alerts/rules/{id}")), move |_| {
                    n.back();
                });
            });
        });
        body.add_widget(&g.build());
    });
    root
}

/// Les salles qu'une règle surveille, celles en dépassement d'abord.
fn watched(body: &VBoxLayout, nav: &Navigator, id: i64) {
    let host = VBoxLayout::with_spacing(8);
    body.add_widget(&host);
    let nav = nav.clone();
    request(
        move |a| a.get::<Vec<AlertRuleRoom>>(&format!("/alerts/rules/{id}/rooms"), &[]),
        move |r| {
            let Ok(mut rooms) = r else { return };
            rooms.sort_by(|a, b| b.exceeding.cmp(&a.exceeding).then_with(|| format::cmp_names(&a.name.clone().unwrap_or_default(), &b.name.clone().unwrap_or_default())));
            host.add_widget(&kit::section(&tr1("{0} salle(s) surveillée(s)", rooms.len())));
            let mut g = Group::new();
            for r in rooms.iter().take(50) {
                let (n, id) = (nav.clone(), r.id);
                let detail = match r.threshold {
                    Some(t) => tr2("{0}, alerte à {1}", format::with_symbol(r.temperature), format::with_symbol(Some(t))),
                    None => tr("sans consigne"),
                };
                g.go(if r.exceeding { StandardIcon::Warning } else { StandardIcon::Home }, &r.name.clone().unwrap_or_default(), &detail, move || {
                    let _ = n.push(&format!("room/{id}"));
                });
            }
            if !g.is_empty() {
                host.add_widget(&g.build());
            }
        },
    );
}

fn channel(nav: &Navigator, id: Option<i64>) -> ScrollArea {
    let (root, body, head) = kit::titled(&if id.is_some() { tr("Canal") } else { tr("Nouveau canal") }, "");
    let nav = nav.clone();
    fetched(&body, move |body, o| {
        let old = o.channels.into_iter().find(|c| Some(c.id) == id);
        if let Some(c) = &old {
            head.set(&c.name, &if c.kind == "EMAIL" { tr("E-mail") } else { tr("Webhook") });
        }
        let hook = Rc::new(Cell::new(old.as_ref().is_some_and(|c| c.kind == "WEBHOOK")));
        let (mail_box, hook_box) = (VBoxLayout::with_spacing(12), VBoxLayout::with_spacing(12));
        mail_box.set_visible(!hook.get());
        hook_box.set_visible(hook.get());
        if old.is_none() {
            let (h, m, w) = (hook.clone(), mail_box.clone(), hook_box.clone());
            body.add_widget(&kit::choice(&[(false, tr("E-mail")), (true, tr("Webhook"))], &false, move |on| {
                h.set(on);
                m.set_visible(!on);
                w.set_visible(on);
            }));
        }
        let v = VBoxLayout::with_spacing(12);
        let name = LineEdit::new();
        name.set_text(old.as_ref().map(|c| c.name.clone()).unwrap_or_default());
        field(&v, &tr("Nom"), &name);
        body.add_widget(&v);
        body.add_widget(&mail_box);
        body.add_widget(&hook_box);

        let e = old.as_ref().and_then(|c| c.email.clone());
        let line = |v: &VBoxLayout, title: String, text: String| {
            let l = LineEdit::new();
            l.set_text(text);
            field(v, &title, &l);
            l
        };
        let host = line(&mail_box, tr("Serveur SMTP"), e.as_ref().map(|x| x.host.clone()).unwrap_or_default());
        let port = NumberField::new(1.0, 65535.0, 1.0);
        let security: Rc<RefCell<String>> = Rc::new(RefCell::new(e.as_ref().map(|x| x.security.clone()).unwrap_or_else(|| "STARTTLS".into())));
        let kinds: Vec<(String, String)> = vec![("STARTTLS".into(), tr("STARTTLS (port 587)")), ("SSL".into(), tr("SSL / TLS (port 465)")), ("NONE".into(), tr("Aucun (réseau de confiance seulement)"))];
        let (s, p, now) = (security.clone(), port.clone(), security.borrow().clone());
        field(&mail_box, &tr("Chiffrement"), &kit::combo(&kinds, &now, move |k| {
            p.set_value(match k.as_str() {
                "SSL" => 465.0,
                "NONE" => 25.0,
                _ => 587.0,
            });
            *s.borrow_mut() = k;
        }));
        port.set_value(e.as_ref().map(|x| x.port as f64).unwrap_or(587.0));
        field(&mail_box, &tr("Port"), &port);
        let user = line(&mail_box, tr("Identifiant (facultatif)"), e.as_ref().and_then(|x| x.username.clone()).unwrap_or_default());
        let password = LineEdit::password();
        if e.as_ref().is_some_and(|x| x.password_set) {
            password.set_placeholder_text(&tr("Inchangé"));
        }
        field(&mail_box, &tr("Mot de passe"), &password);
        let from = line(&mail_box, tr("Expéditeur"), e.as_ref().map(|x| x.from.clone()).unwrap_or_default());
        from.set_keyboard(KeyboardInput::Email, ReturnKey::Next);
        let to = line(&mail_box, tr("Destinataires, séparés par des virgules"), e.as_ref().map(|x| x.recipients.join(", ")).unwrap_or_default());
        to.set_keyboard(KeyboardInput::Email, ReturnKey::Done);

        let w = old.as_ref().and_then(|c| c.webhook.clone());
        let format_: Rc<RefCell<String>> = Rc::new(RefCell::new(w.as_ref().map(|x| x.format.clone()).unwrap_or_else(|| "DISCORD".into())));
        let kinds: Vec<(String, String)> = vec![("DISCORD".into(), "Discord".into()), ("SLACK".into(), tr("Slack, Mattermost, Rocket.Chat, Teams")), ("GENERIC".into(), tr("Générique (JSON)"))];
        let (f, now) = (format_.clone(), format_.borrow().clone());
        field(&hook_box, &tr("Format"), &kit::combo(&kinds, &now, move |k| *f.borrow_mut() = k));
        let url = line(&hook_box, tr("Adresse du webhook"), String::new());
        url.set_keyboard(KeyboardInput::Url, ReturnKey::Next);
        url.set_placeholder_text(&w.as_ref().filter(|x| x.url_set).map(|x| x.url_preview.clone().unwrap_or_else(|| tr("Inchangée"))).unwrap_or_else(|| "https://…".into()));
        let secret = |set: bool| {
            let l = LineEdit::password();
            l.set_placeholder_text(&if set { tr("Inchangé") } else { tr("Facultatif") });
            l
        };
        let authorization = secret(w.as_ref().is_some_and(|x| x.authorization_set));
        field(&hook_box, &tr("En-tête Authorization"), &authorization);
        let signing = secret(w.as_ref().is_some_and(|x| x.signing_secret_set));
        field(&hook_box, &tr("Secret de signature"), &signing);

        let save = kit::main_button(&tr("Enregistrer"));
        body.add_widget(&save);
        let (n, enabled) = (nav.clone(), old.as_ref().is_none_or(|c| c.enabled));
        save.clicked().connect(move |_| {
            let title = name.text().trim().to_string();
            if title.is_empty() {
                return app().toast(&tr("Donne-lui un nom"), Tone::Warning);
            }
            let mut fields: HashMap<&str, Value> = HashMap::new();
            // Un champ secret laissé vide garde sa valeur : il n'est pas envoyé.
            let mut put = |k: &'static str, v: String| {
                if !v.trim().is_empty() {
                    fields.insert(k, json!(v.trim()));
                }
            };
            let body = if hook.get() {
                put("format", format_.borrow().clone());
                put("url", url.text());
                put("authorization", authorization.text());
                put("signingSecret", signing.text());
                json!({ "name": title, "kind": "WEBHOOK", "enabled": enabled, "webhook": fields })
            } else {
                put("host", host.text());
                put("security", security.borrow().clone());
                put("username", user.text());
                put("password", password.text());
                put("from", from.text());
                fields.insert("port", json!(port.value() as u16));
                fields.insert("recipients", json!(to.text().split([',', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()));
                json!({ "name": title, "kind": "EMAIL", "enabled": enabled, "email": fields })
            };
            let n = n.clone();
            call(
                move |a| match id {
                    Some(id) => a.put::<_, AlertChannel>(&format!("/alerts/channels/{id}"), &body),
                    None => a.post::<_, AlertChannel>("/alerts/channels", &body),
                },
                move |c| {
                    app().toast(&tr1("Canal « {0} » enregistré", &c.name), Tone::Success);
                    n.back();
                },
            );
        });
        let Some(old) = old else { return };
        let mut g = Group::new();
        let id = old.id;
        g.go(StandardIcon::Mail, &tr("Envoyer un message de test"), "", move || {
            call(move |a| a.post::<_, Value>(&format!("/alerts/channels/{id}/test"), &json!({})), |r| {
                let ok = r.get("status").and_then(|s| s.as_str()).is_none_or(|s| s == "SENT");
                let err = r.get("lastError").and_then(|s| s.as_str()).unwrap_or("").to_string();
                app().toast(&if ok { tr("Message de test envoyé") } else { format!("{} : {err}", tr("Échec de l'envoi")) }, if ok { Tone::Success } else { Tone::Error });
            });
        });
        let n = nav.clone();
        g.go(StandardIcon::Delete, &tr("Supprimer le canal"), &tr("Les règles n'enverront plus rien par ce canal."), move || {
            let n = n.clone();
            ui::confirm(&tr1("Supprimer « {0} » ?", &old.name), &tr("Les règles n'enverront plus rien par ce canal."), &tr("Supprimer"), true, move || {
                let n = n.clone();
                call(move |a| a.delete::<Value>(&format!("/alerts/channels/{id}")), move |_| {
                    n.back();
                });
            });
        });
        body.add_widget(&g.build());
    });
    root
}
