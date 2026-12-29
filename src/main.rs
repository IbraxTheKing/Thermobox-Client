//! ThermoBox — client natif.
//!
//! Le client Angular/Tauri de ThermoBox recréé avec NativeUI : WinUI 3 sous
//! Windows, GTK 4 / libadwaita sous Linux, AppKit sous macOS. Mêmes écrans,
//! même API (v2), mêmes réglages enregistrés sur l'appareil.

#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod app;
mod audit;
mod chart;
mod colors;
mod format;
mod guide;
mod i18n;
mod model;
mod notify;
mod pages;
mod plugins;
mod store;
mod theme;
mod ui;
mod update;
mod views;
mod work;

use nativeui::prelude::*;

/// Nom de la plateforme affiché (« Thermobox Windows 26.12.0 »).
pub fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

/// Relance l'application (changement de langue).
pub fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
    app::app().app.quit();
}

fn main() {
    let app = Application::new("fr.ibrax.thermobox");
    let prefs = store::Preferences::load();
    i18n::init(&prefs.language, &app.locale());
    format::set_fahrenheit(prefs.unit == "F");
    app.set_quit_on_last_window_closed(true);

    // Style du client puis thème de l'utilisateur, avant les pages.
    views::load_styles();
    if let Err(e) = views::set_user_style(prefs.user_style.as_deref()) {
        eprintln!("ThermoBox : thème personnalisé ignoré : {e}");
    }
    let a = app::App::start(app.clone());
    plugins::init();
    pages::build_all();
    a.win.show();
    a.launch();
    update::start();
    std::process::exit(app.exec());
}
