//! « Sur ce réseau » : les serveurs ThermoBox du réseau local, sur la page de
//! connexion. Ceux qui s'annoncent apparaissent d'eux-mêmes ; un bouton
//! cherche les autres (`discovery.rs`). Partagé par l'ordinateur et le téléphone.

use std::rc::Rc;
use std::time::Duration;

use nativeui::prelude::*;

use crate::app::spawn;
use crate::discovery::{self, Found};
use crate::i18n::tr;
use crate::ui;

/// `build` dessine la liste dans le style de la page.
pub fn list(build: impl Fn(&[Found]) -> VBoxLayout + 'static) -> VBoxLayout {
    let root = VBoxLayout::with_spacing(8);
    let title = Label::styled(&tr("Sur ce réseau"), TextStyle::Strong);
    title.set_visible(false);
    root.add_widget(&title);
    let rows = VBoxLayout::new();
    root.add_widget(&rows);
    let state = ui::dim("");
    state.set_visible(false);
    root.add_widget(&state);
    let look = PushButton::new(&tr("Chercher sur le réseau"));
    look.set_icon(StandardIcon::Search);
    look.set_style(ButtonStyle::Flat);
    look.set_halign(Align::Start);
    root.add_widget(&look);

    let show: Rc<dyn Fn(Vec<Found>)> = Rc::new(move |found| {
        title.set_visible(!found.is_empty());
        rows.clear();
        if !found.is_empty() {
            rows.add_widget(&build(&found));
        }
    });
    let s = show.clone();
    spawn(|| discovery::announced(Duration::from_millis(1200)), move |found| {
        if !found.is_empty() {
            s(found);
        }
    });
    let b = look.clone();
    look.clicked().connect(move |_| {
        b.set_enabled(false);
        state.set_text(tr("Recherche sur le réseau…"));
        state.set_visible(true);
        let (b, state, show) = (b.clone(), state.clone(), show.clone());
        spawn(discovery::search, move |found| {
            b.set_enabled(true);
            state.set_visible(found.is_empty());
            state.set_text(tr("Aucun serveur ThermoBox trouvé. Vérifie que cet appareil est sur le même réseau que lui."));
            if !found.is_empty() {
                show(found);
            }
        });
    });
    root
}

/// Son nom, ou « ThermoBox », et son adresse.
pub fn label(f: &Found) -> (String, String) {
    let name = f.info.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "ThermoBox".into());
    let host = f.base.trim_end_matches("/api").split("://").nth(1).unwrap_or_default();
    let secure = if f.base.starts_with("https:") { ", HTTPS" } else { "" };
    (name, format!("{host}{secure}, ThermoBox {}", f.info.version))
}
