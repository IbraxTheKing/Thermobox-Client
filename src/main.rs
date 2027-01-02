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
mod discovery;
mod format;
mod guide;
mod https;
mod i18n;
mod invitations;
mod model;
mod nearby;
mod notify;
mod pages;
mod plugins;
mod store;
mod table;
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

/// Linux : l'interface se dessine sans carte graphique (cairo). Des cartes, du
/// texte et quelques courbes n'en ont pas besoin, et le pilote OpenGL prendrait
/// à lui seul plus de mémoire que toute l'application (voir
/// scripts/measure.py : 62 Mo au lieu de 230 sur une machine sans GPU).
/// `GSK_RENDERER` déjà choisi par l'utilisateur : respecté.
#[cfg(target_os = "linux")]
const LIGHT: [(&str, &str); 4] =
    [("GSK_RENDERER", "cairo"), ("GDK_DEBUG", "gl-disable,vulkan-disable"), ("GDK_DISABLE", "gl,vulkan"), ("MALLOC_ARENA_MAX", "2")];

fn main() {
    #[cfg(target_os = "linux")]
    let light: Vec<&str> = if std::env::var_os("GSK_RENDERER").is_some() {
        Vec::new()
    } else {
        LIGHT.into_iter().filter(|(k, _)| std::env::var_os(k).is_none()).map(|(k, v)| (std::env::set_var(k, v), k).1).collect()
    };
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
    // Lus par GTK : retirés, pour ne pas les imposer au navigateur ou aux
    // applications que ThermoBox ouvre.
    #[cfg(target_os = "linux")]
    light.into_iter().for_each(|k| std::env::remove_var(k));
    a.launch();
    update::start();
    std::process::exit(app.exec());
}
