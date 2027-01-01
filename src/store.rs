//! Ce que l'app garde sur l'appareil, dans le dossier des réglages du
//! système (`%APPDATA%\ThermoBox`, `~/.config/thermobox`,
//! `~/Library/Application Support/ThermoBox`) : comptes, préférences,
//! certificats de confiance, état des notifications. Comme le
//! `localStorage` du client Angular (`tb-accounts`, `tb-preferences`…).

use std::collections::HashMap;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::api::models::User;

static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Dossier donné par le système (Android : celui de l'application, inconnu
/// de l'environnement).
#[allow(dead_code)]
pub fn set_dir(d: PathBuf) {
    let _ = DIR.set(d);
}

pub fn dir() -> PathBuf {
    if let Some(d) = DIR.get() {
        return d.clone();
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join(if cfg!(target_os = "linux") { "thermobox" } else { "ThermoBox" })
}

pub fn read<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read(dir().join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn write<T: Serialize>(name: &str, v: &T) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        // Écrit à côté puis remplace : jamais de fichier à moitié écrit.
        let tmp = d.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, d.join(name));
        }
    }
}

// ── Comptes ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// « base|nom » en minuscules.
    pub key: String,
    pub server: String,
    pub user: User,
    pub token: Option<String>,
    pub expires_at: Option<String>,
    /// Dernière ouverture (ms) : la liste est triée par usage.
    pub seen: i64,
}

impl Account {
    pub fn key_of(server: &str, username: &str) -> String {
        format!("{server}|{}", username.to_lowercase())
    }

    /// Jeton présent et non expiré.
    pub fn openable(&self) -> bool {
        if self.token.is_none() {
            return false;
        }
        match self.expires_at.as_deref().and_then(crate::format::parse_str) {
            Some(end) => end > chrono::Local::now(),
            None => true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Accounts {
    pub list: Vec<Account>,
    pub active: Option<String>,
}

impl Accounts {
    pub fn load() -> Self {
        read("accounts.json")
    }
    pub fn save(&self) {
        write("accounts.json", self);
    }
    pub fn sorted(&self) -> Vec<Account> {
        let mut v = self.list.clone();
        v.sort_by(|a, b| b.seen.cmp(&a.seen));
        v
    }
}

// ── Préférences ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// "auto" | "light" | "dark".
    pub theme: String,
    /// La page prend la couleur de l'état / de la pièce.
    pub tint: bool,
    /// "C" | "F".
    pub unit: String,
    /// Raccourcis clavier.
    pub keyboard: bool,
    pub sidebar_collapsed: bool,
    /// "delta" | "temperature" (couleurs des pièces, « Maison »).
    pub home_colors: String,
    /// Mode daltonien : "none" | "red-green" | "blue-yellow".
    pub color_vision: String,
    /// Tri de l'aperçu (téléphone) : "place" | "name" | "delta" | "temperature".
    pub sort: String,
    /// Couleurs du téléphone (Android 12 et plus récent).
    pub system_colors: bool,
    /// "default" | "system" | id de palette.
    pub accent: String,
    /// Écart qui colore une salle à moitié (Panneau).
    pub tolerance: f64,
    /// Taille des cartes (0,75 – 1,6).
    pub card_size: f64,
    /// Ordre des bâtiments (clés des sections).
    pub building_order: Vec<String>,
    /// Sections repliées de l'aperçu.
    pub folded: Vec<String>,
    pub seasons: bool,
    pub notifications: bool,
    /// "favorites" | "all".
    pub notify_rooms: String,
    /// "auto" | "fr" | "en".
    pub language: String,
    /// Windows : effets de transparence (Mica).
    pub blur: bool,
    /// Guides de première visite déjà vus (clés de compte).
    pub guided: Vec<String>,
    /// Thème personnalisé : fichier `.nuis` appliqué par-dessus le style du
    /// client (rechargé dès qu'il change).
    pub user_style: Option<String>,
    /// Support des plugins sur cet appareil ; None : jamais choisi (désactivé,
    /// sauf si des plugins étaient déjà là).
    pub plugins: Option<bool>,
    /// Canal des mises à jour du client : "stable" | "beta" | "alpha" |
    /// "nightly" ; None : celui de la version installée (src/update.rs).
    pub update_channel: Option<String>,
    /// Chercher les nouvelles versions au démarrage puis une fois par jour.
    pub update_check: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "auto".into(),
            tint: true,
            unit: "C".into(),
            keyboard: true,
            sidebar_collapsed: false,
            home_colors: "delta".into(),
            color_vision: "none".into(),
            sort: "place".into(),
            system_colors: true,
            accent: "default".into(),
            tolerance: 1.0,
            card_size: 1.0,
            building_order: Vec::new(),
            folded: Vec::new(),
            seasons: true,
            notifications: false,
            notify_rooms: "favorites".into(),
            language: "auto".into(),
            blur: true,
            guided: Vec::new(),
            user_style: None,
            plugins: None,
            update_channel: None,
            update_check: true,
        }
    }
}

impl Preferences {
    pub fn load() -> Self {
        read("preferences.json")
    }
    pub fn save(&self) {
        write("preferences.json", self);
    }
}

// ── Serveurs connus, certificats, notifications ─────────────────────────

/// Base → informations (nom affiché, versions d'API, fonctions).
pub type Servers = HashMap<String, crate::api::models::ServerInfo>;

pub fn load_pins() -> HashMap<String, String> {
    read("certificates.json")
}

pub fn save_pins(p: &HashMap<String, String>) {
    write("certificates.json", p);
}

/// Compte → dernier instant vu par le serveur (`/notifications/setpoints`).
pub fn notify_since() -> HashMap<String, String> {
    read("notifications.json")
}

pub fn save_notify_since(m: &HashMap<String, String>) {
    write("notifications.json", m);
}
