//! Notifications de consigne — `core/notifications.ts` : toutes les deux
//! minutes, les salles qui ont atteint leur consigne ou s'en sont éloignées
//! depuis la dernière vérification deviennent des notifications du système.

use std::cell::{Cell, RefCell};

use nativeui::prelude::*;

use crate::api::models::{SetpointEvent, SetpointEvents};
use crate::app::{app, request};
use crate::format;
use crate::i18n::{tr, tr1, tr2};
use crate::store;

const EVERY_MS: u64 = 120_000;
const AT_ONCE: usize = 3;

thread_local! {
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// Dernière vérification : (instant, nombre, erreur).
    pub static LAST: RefCell<Option<(String, usize, Option<String>)>> = const { RefCell::new(None) };
}

pub fn start() {
    stop();
    if !app().prefs.borrow().notifications {
        return;
    }
    let t = Timer::with_interval(EVERY_MS);
    t.timeout().connect(|_| check());
    t.start();
    TIMER.with(|x| *x.borrow_mut() = Some(t));
    check();
}

pub fn stop() {
    TIMER.with(|x| {
        if let Some(t) = x.borrow_mut().take() {
            t.stop();
        }
    });
}

pub fn check() {
    let Some(s) = app().session() else { return };
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    let key = s.key.clone();
    let since = store::notify_since().get(&key).cloned();
    let favorites_only = app().prefs.borrow().notify_rooms == "favorites";
    request(
        move |a| {
            let mut q: Vec<(&str, String)> = Vec::new();
            if let Some(s) = &since {
                q.push(("since", s.clone()));
            }
            if favorites_only {
                let fav: Vec<i64> = a.get("/favorites", &[])?;
                if fav.is_empty() {
                    return Ok(None);
                }
                q.push(("ids", fav.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")));
            }
            let r: SetpointEvents = a.get("/notifications/setpoints", &q)?;
            Ok(Some((r, since.is_some())))
        },
        move |r| {
            BUSY.with(|b| b.set(false));
            let now = format::hhmm(chrono::Local::now());
            match r {
                Ok(Some((r, had_since))) => {
                    let mut m = store::notify_since();
                    m.insert(key, r.now.clone());
                    store::save_notify_since(&m);
                    LAST.with(|l| *l.borrow_mut() = Some((now, r.events.len(), None)));
                    if had_since && !r.events.is_empty() {
                        send(texts(&r.events));
                    }
                }
                Ok(None) => LAST.with(|l| *l.borrow_mut() = Some((now, 0, None))),
                Err(e) => {
                    if e.missing() {
                        stop();
                    }
                    LAST.with(|l| *l.borrow_mut() = Some((now, 0, Some(format!("HTTP {}", e.status)))));
                }
            }
        },
    );
}

pub fn texts(events: &[SetpointEvent]) -> Vec<(String, String)> {
    if events.len() > AT_ONCE {
        let reached = events.iter().filter(|e| e.state == "STABLE").count();
        let off = events.len() - reached;
        let mut parts = Vec::new();
        if reached > 0 {
            parts.push(format!("{reached} {}", if reached > 1 { tr("ont atteint leur consigne") } else { tr("a atteint sa consigne") }));
        }
        if off > 0 {
            parts.push(format!("{off} {}", if off > 1 { tr("s'en sont éloignées") } else { tr("s'en est éloignée") }));
        }
        return vec![(tr1("{0} salles ont changé", events.len()), parts.join(", ") + ".")];
    }
    events
        .iter()
        .map(|e| {
            let t = format::with_symbol(Some(e.temperature));
            let sp = format::with_symbol(Some(e.setpoint));
            let place = if e.place.is_empty() { String::new() } else { format!(" · {}", e.place) };
            let delta = format::delta(Some(e.temperature - e.setpoint));
            match e.state.as_str() {
                "STABLE" => (tr1("{0} a atteint sa consigne", &e.name), format!("{}{place}", tr2("{0} pour {1}", &t, &sp))),
                "HEATING" => (tr1("{0} est sous sa consigne", &e.name), format!("{} ({delta}){place}", tr2("{0} pour {1}", &t, &sp))),
                _ => (tr1("{0} est trop chaude", &e.name), format!("{} ({delta}){place}", tr2("{0} pour {1}", &t, &sp))),
            }
        })
        .collect()
}

pub fn send(texts: Vec<(String, String)>) {
    let a = app();
    let name = a.session().and_then(|s| a.server_name(&s.api.base));
    for (title, body) in texts {
        let title = match &name {
            Some(n) => format!("{n} · {title}"),
            None => title,
        };
        a.app.notify(&title, &body).ok();
    }
}

pub fn test() {
    send(vec![(tr("Notification de test"), tr("Les changements de consigne de tes salles s'afficheront ainsi."))]);
    check();
}
