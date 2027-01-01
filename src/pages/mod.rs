//! Les écrans de l'application (`src/app/pages/` du client Angular).

use std::cell::RefCell;
use std::rc::Rc;

pub mod about;
pub mod dashboard;
pub mod login;
pub mod management;
pub mod measurements;
pub mod plugins;
pub mod preferences;
pub mod profile;
pub mod room;
pub mod rooms;
pub mod server;
pub mod server_plugins;
pub mod updates;

thread_local! {
    static DASHBOARD: RefCell<Option<Rc<dashboard::Dashboard>>> = const { RefCell::new(None) };
}

pub fn dashboard_page() -> Rc<dashboard::Dashboard> {
    DASHBOARD.with(|d| d.borrow().clone().expect("aperçu"))
}

/// Crée toutes les pages (cachées) de la fenêtre.
pub fn build_all() {
    let l = login::Login::new();
    login::Login::register(&l);
    let r = login::Register::new();
    login::Register::register(&r);
    let p = login::Password::new();
    login::Password::register(&p);
    login::set_password_page(p);

    let d = dashboard::Dashboard::new();
    dashboard::Dashboard::register(&d);
    DASHBOARD.with(|x| *x.borrow_mut() = Some(d));

    room::build();
    rooms::build();
    measurements::build();
    management::build();
    server::build();
    preferences::build();
    profile::build();
    about::build();
    plugins::build();
}
