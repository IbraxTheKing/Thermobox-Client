//! Langues : les textes sont écrits en français dans le code et traduits à
//! l'exécution (comme le client Angular, `src/locale/en.json`). La langue
//! est celle du système par défaut (français s'il est en français, anglais
//! sinon), ou celle choisie dans Préférences › Langue (l'app redémarre).
//!
//! Les valeurs se placent avec `{0}`, `{1}`… : `tr1("{0} salles", n)`.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);
static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();

fn catalog() -> &'static HashMap<String, String> {
    CATALOG.get_or_init(|| {
        let mut m: HashMap<String, String> = serde_json::from_str(include_str!("../assets/en.json")).unwrap_or_default();
        for (fr, en) in EXTRA {
            m.insert((*fr).to_string(), (*en).to_string());
        }
        m
    })
}

/// Choisit la langue : `choice` = "auto" | "fr" | "en", `system` = langue du système.
pub fn init(choice: &str, system: &str) {
    let en = match choice {
        "fr" => false,
        "en" => true,
        _ => !system.to_lowercase().starts_with("fr"),
    };
    ENGLISH.store(en, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Texte traduit.
pub fn tr(fr: &str) -> String {
    if english() {
        if let Some(en) = catalog().get(fr) {
            return en.clone();
        }
    }
    fr.to_string()
}

/// Texte traduit avec des valeurs (`{0}`, `{1}`…).
pub fn trf(fr: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut s = tr(fr);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), &a.to_string());
    }
    s
}

pub fn tr1(fr: &str, a: impl std::fmt::Display) -> String {
    trf(fr, &[&a])
}

pub fn tr2(fr: &str, a: impl std::fmt::Display, b: impl std::fmt::Display) -> String {
    trf(fr, &[&a, &b])
}

/// Séparateur décimal de la langue.
pub fn decimal() -> char {
    if english() {
        '.'
    } else {
        ','
    }
}

/// Textes propres au client natif (absents du catalogue Angular).
const EXTRA: &[(&str, &str)] = &[
    ("Comptes", "Accounts"),
    ("Ajouter un compte", "Add an account"),
    ("Changer de compte", "Switch account"),
    ("Se déconnecter", "Sign out"),
    ("Effets de transparence", "Transparency effects"),
    ("Mica derrière la barre de navigation et la barre de titre. Désactivés, la fenêtre est opaque.", "Mica behind the navigation pane and the title bar. Off, the window is opaque."),
    ("Faire confiance", "Trust"),
    ("Certificat inconnu", "Unknown certificate"),
    ("Le serveur présente un certificat que ce système ne connaît pas. Compare son empreinte SHA-256 avec celle que le serveur affiche au démarrage avant de lui faire confiance.", "The server presents a certificate this system does not know. Compare its SHA-256 fingerprint with the one the server prints at startup before trusting it."),
    ("Le certificat de ce serveur a changé depuis la dernière fois. Vérifie son empreinte avant de lui faire confiance à nouveau.", "The certificate of this server changed since last time. Check its fingerprint before trusting it again."),
    ("Enregistrer le fichier CSV", "Save the CSV file"),
    ("Choisir une photo", "Choose a photo"),
    ("Choisir un fichier", "Choose a file"),
    ("Images", "Images"),
    ("Fichier exporté", "File exported"),
    ("Copié", "Copied"),
    ("Monter", "Move up"),
    ("Descendre", "Move down"),
    ("Thermobox pour Windows", "Thermobox for Windows"),
    ("Thermobox pour Linux", "Thermobox for Linux"),
    ("Thermobox pour macOS", "Thermobox for macOS"),
    ("Interface native", "Native interface"),
    ("Redémarrer", "Restart"),
    ("La langue changera au prochain démarrage.", "The language will change at the next start."),
    ("Déplacer vers…", "Move to…"),
    ("À la racine", "At the root"),
];
