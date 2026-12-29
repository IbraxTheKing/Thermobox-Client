//! ThermoBox pour téléphone, en composants natifs (NativeUI) : bêta, à côté
//! de l'application Angular (Capacitor), qui reste l'officielle.
//!
//! L'API, les couleurs, les courbes, les textes et les réglages sont ceux du
//! client d'ordinateur (`../src`), pas des copies. Seuls les écrans changent :
//! onglets en bas, piles d'écrans, retour du système.
//!
//! Android peut relancer [`launch`] dans le même processus : tout l'état vit dans
//! [`app::App`], recréé à chaque lancement.

#![allow(dead_code)] // les modules partagés servent aussi à l'ordinateur

#[path = "../../src/api/mod.rs"]
pub mod api;
#[path = "../../src/audit.rs"]
pub mod audit;
#[path = "../../src/chart.rs"]
pub mod chart;
#[path = "../../src/colors.rs"]
pub mod colors;
#[path = "../../src/format.rs"]
pub mod format;
#[path = "../../src/i18n.rs"]
pub mod i18n;
#[path = "../../src/model.rs"]
pub mod model;
#[path = "../../src/pages/server_plugins.rs"]
pub mod server_plugins;
#[path = "../../src/store.rs"]
pub mod store;
#[path = "../../src/theme.rs"]
pub mod theme;
#[path = "../../src/ui.rs"]
pub mod ui;
#[path = "../../src/work.rs"]
pub mod work;

mod account;
#[path = "app.rs"]
pub mod app;
mod login;
mod manage;
mod measurements;
mod overview;
mod room;
mod server;

/// Les plugins universels ne tournent pas dans cette version : seulement leur
/// gestion sur le serveur (`server_plugins`).
pub mod plugins {
    pub fn start_all() {}
}

use nativeui::prelude::*;

/// Lance l'application (Android : appelée par l'activité).
pub fn launch() {
    let app = Application::new("fr.ibrax.thermobox.mobile");
    #[cfg(target_os = "android")]
    if let Some(d) = files_dir() {
        store::set_dir(d);
    }
    #[cfg(target_os = "android")]
    theme::SYSTEM_COLORS.store(sdk() >= 31, std::sync::atomic::Ordering::Relaxed);
    let prefs = store::Preferences::load();
    i18n::init(&prefs.language, &app.locale());
    format::set_fahrenheit(prefs.unit == "F");
    if let Err(e) = nativeui::markup::load_style("app", nativeui::include_ui!("ui.nuis")) {
        eprintln!("ThermoBox : style ignoré : {e}");
    }
    app::App::start(app.clone(), prefs);
    app.exec();
}

/// `Context.getFilesDir()` : le dossier privé de l'application.
#[cfg(target_os = "android")]
fn files_dir() -> Option<std::path::PathBuf> {
    use nativeui_mobile::entry::android::jni::objects::JString;
    nativeui::native::android::with_activity(|env, activity| {
        let dir = env.call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
        let path = JString::from(env.call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?);
        let path: String = env.get_string(&path)?.into();
        Ok(path)
    })
    .ok()
    .map(Into::into)
}

nativeui_mobile::entry_point!(launch);

/// Version d'Android (30 : Android 11).
#[cfg(target_os = "android")]
fn sdk() -> i32 {
    nativeui::native::android::with_activity(|env, _| env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()).unwrap_or(30)
}

/// Une page qui défile. Son titre est celui de l'écran, dans la barre du haut.
pub(crate) fn page(subtitle: &str) -> (ScrollArea, VBoxLayout) {
    let scroll = ScrollArea::new();
    let body = VBoxLayout::with_spacing(12);
    body.set_margins(Margins { left: 16, top: 8, right: 16, bottom: 24 });
    if !subtitle.is_empty() {
        body.add_widget(&ui::dim(subtitle));
    }
    scroll.set_widget(&body);
    (scroll, body)
}

/// Page sans barre du haut (connexion) : grand titre, sous-titre, contenu.
pub(crate) fn titled(title: &str, subtitle: &str) -> (ScrollArea, VBoxLayout) {
    let scroll = ScrollArea::new();
    let body = VBoxLayout::with_spacing(14);
    body.set_margins(Margins { left: 16, top: 14, right: 16, bottom: 24 });
    let head = VBoxLayout::with_spacing(2);
    let t = Label::styled(title, TextStyle::LargeTitle);
    t.set_word_wrap(true);
    head.add_widget(&t);
    if !subtitle.is_empty() {
        head.add_widget(&ui::dim(subtitle));
    }
    body.add_widget(&head);
    scroll.set_widget(&body);
    (scroll, body)
}

/// Une ligne à toucher : icône, titre, détail, chevron.
pub(crate) fn row(icon: StandardIcon, title: &str, detail: &str, go: Option<Box<dyn Fn()>>) -> HBoxLayout {
    let r = HBoxLayout::with_spacing(16);
    r.set_minimum_size(0, 56);
    let i = Icon::sized(icon, 24);
    i.set_tone(Tone::Dim);
    i.set_valign(Align::Center);
    r.add_widget(&i);
    let t = VBoxLayout::with_spacing(1);
    t.set_hexpand(true);
    t.set_valign(Align::Center);
    let l = Label::styled(title, TextStyle::Heading);
    l.set_word_wrap(true);
    t.add_widget(&l);
    if !detail.is_empty() {
        t.add_widget(&ui::dim(detail));
    }
    r.add_widget(&t);
    if let Some(go) = go {
        let c = Icon::sized(StandardIcon::ChevronRight, 16);
        c.set_tone(Tone::Dim);
        c.set_valign(Align::Center);
        r.add_widget(&c);
        r.on_click(go);
    }
    r
}

/// Champ avec son étiquette, reliés pour les lecteurs d'écran.
pub(crate) fn labelled(layout: &VBoxLayout, text: &str, field: &impl Widget) {
    let g = VBoxLayout::with_spacing(4);
    let l = ui::dim(text);
    g.add_widget(&l);
    g.add_widget(field);
    field.set_accessible_labelled_by(&l);
    layout.add_widget(&g);
}
