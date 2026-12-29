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
    // Application de téléphone (mobile/)
    ("1 an", "1 y"),
    ("24 h", "24 h"),
    ("30 j", "30 d"),
    ("7 j", "7 d"),
    ("Ajouter un utilisateur", "Add a user"),
    ("Ajouter, renommer, déplacer, supprimer", "Add, rename, move, delete"),
    ("Aucune salle ne t'est ouverte sur ce serveur.", "No room is open to you on this server."),
    ("Changer le mot de passe", "Change the password"),
    ("Comptes, rôles, mots de passe provisoires", "Accounts, roles, provisional passwords"),
    ("Connexion…", "Signing in…"),
    ("Consigne {0}", "Setpoint {0}"),
    ("Consigne {0}, celle de {1}", "Setpoint {0}, from {1}"),
    ("Donne-lui un nom", "Give it a name"),
    ("En chiffres", "In figures"),
    ("En marche depuis {0}", "Running for {0}"),
    ("Encore une fois", "Once more"),
    ("Enregistré", "Saved"),
    ("Il ne pourra plus se connecter.", "They will no longer be able to sign in."),
    ("Indique l'adresse du serveur", "Enter the address of the server"),
    ("L'installation (sauvegarde, vérifications, redémarrage) se lance depuis l'ordinateur ou l'application officielle.", "The installation (backup, checks, restart) is started from the computer or the official app."),
    ("La langue change au prochain lancement", "The language changes at the next start"),
    ("Le mot de passe actuel est incorrect", "The current password is wrong"),
    ("Le serveur est à jour", "The server is up to date"),
    ("Les {0} dernières modifications", "The last {0} changes"),
    ("Maximum", "Maximum"),
    ("Mesuré {0}", "Measured {0}"),
    ("Minimum", "Minimum"),
    ("Mises à jour indisponibles", "Updates unavailable"),
    ("Mot de passe actuel", "Current password"),
    ("Mot de passe changé", "Password changed"),
    ("Mot de passe à saisir", "Password needed"),
    ("Moyenne", "Average"),
    ("Mémoire Java : {0} Mo sur {1} Mo au plus", "Java memory: {0} MB of {1} MB at most"),
    ("Nom d'utilisateur et mot de passe obligatoires", "Username and password are required"),
    ("Non transmise à : {0}", "Not sent to: {0}"),
    ("Nouveau mot de passe provisoire", "New provisional password"),
    ("Pas de mesure sur cette période.", "No measurement over this period."),
    ("PluginEngine et plugins du serveur", "PluginEngine and the plugins of the server"),
    ("Processeur : {0} % (machine : {1} %)", "Processor: {0}% (machine: {1}%)"),
    ("Processeur, mémoire, threads", "Processor, memory, threads"),
    ("Qui a changé quoi", "Who changed what"),
    ("Rechercher une salle…", "Search for a room…"),
    ("Ressources", "Resources"),
    ("à l'instant", "just now"),
    ("il y a {0} min", "{0} min ago"),
    ("il y a {0} h", "{0} h ago"),
    ("il y a {0} j", "{0} d ago"),
    ("j", "d"),
    ("Le certificat de {0} n'est pas signé par une autorité reconnue par ce système. S'il s'agit bien de ton serveur (certificat auto-signé), compare son empreinte avec celle donnée par ton administrateur.", "The certificate of {0} is not signed by an authority this system knows. If it is your server (self-signed certificate), compare its fingerprint with the one your administrator gave you."),
    ("Empreinte SHA-256", "SHA-256 fingerprint"),
    ("Certificat enregistré", "Certificate saved"),
    ("Aller à une rubrique", "Go to a section"),
    ("Rechercher une salle", "Search for a room"),
    ("Afficher ou masquer le menu", "Show or hide the menu"),
    ("Réponse inattendue du serveur ({0})", "Unexpected answer from the server ({0})"),
    ("Réglage administrateur : s'applique à tout le monde, sur tous les appareils.", "Administrator setting: applies to everyone, on every device."),
    ("Régler", "Set"),
    ("Régler la consigne", "Set the setpoint"),
    ("Salle indisponible", "Room unavailable"),
    ("Se connecter", "Sign in"),
    ("Ses mesures et ses consignes sont supprimées avec lui.", "Its measurements and setpoints are deleted with it."),
    ("Session terminée", "Session ended"),
    ("Supprimer le compte", "Delete the account"),
    ("Supprimer {0} ?", "Delete {0}?"),
    ("ThermoBox {0} (bêta) · composants natifs, NativeUI. L'application officielle reste celle de Thermobox-Ng-Client.", "ThermoBox {0} (beta) · native widgets, NativeUI. The official app is still the one of Thermobox-Ng-Client."),
    ("Threads : {0}", "Threads: {0}"),
    ("Ton mot de passe est provisoire : choisis le tien pour continuer.", "Your password is provisional: choose your own to go on."),
    ("Un autre compte", "Another account"),
    ("Unité de température", "Temperature unit"),
    ("Version installée, versions disponibles", "Installed version, available versions"),
    ("{0} en chauffe", "{0} heating"),
    ("{0} trop chaude(s)", "{0} too warm"),
    ("À donner à {0}, qui devra le changer à sa première connexion.", "For {0}, who will have to change it at the first sign-in."),
    // Plugins (pages/plugins.rs, plugins/)
    ("En marche", "Running"),
    ("PluginEngine n'est pas installé sur ce serveur", "PluginEngine is not installed on this server"),
    ("En attente d'approbation", "Waiting for approval"),
    ("Arrêté", "Stopped"),
    ("Désactivé", "Off"),
    ("Activer les plugins", "Turn plugins on"),
    ("Aller sur Internet (les sites listés uniquement)", "Reach the Internet (the listed sites only)"),
    ("Approuver et démarrer", "Approve and start"),
    ("Approuver la mise à jour", "Approve the update"),
    ("Aucun plugin sur ce serveur", "No plugin on this server"),
    ("Ce plugin demande", "This plugin asks for"),
    ("Ceux de cet appareil et du serveur", "Those of this device and of the server"),
    ("Chaque plugin tourne isolé, ne peut ni modifier ni supprimer les données de ThermoBox, et n'a que les permissions que vous approuvez.", "Each plugin runs isolated, cannot change or delete ThermoBox's data, and has only the permissions you approve."),
    ("Envoyer un plugin serveur", "Send a server plugin"),
    ("Envoyer une archive…", "Upload an archive…"),
    ("Envoyer une partie aux clients qui acceptent les plugins du serveur", "Send a part to the clients that accept the server's plugins"),
    ("Envoyez une archive .tbsplugin : rien ne tourne avant que vous ayez approuvé ce qu'elle demande.", "Upload a .tbsplugin archive: nothing runs before you have approved what it asks for."),
    ("Garder des données dans ses propres tables", "Keep data in its own tables"),
    ("Il faut ThermoBox 27.1 ou plus récent.", "ThermoBox 27.1 or later is needed."),
    ("Installation de PluginEngine", "Installing PluginEngine"),
    ("Installation…", "Installing…"),
    ("Installer PluginEngine", "Install PluginEngine"),
    ("Lancer des tâches à intervalle régulier", "Run tasks at regular intervals"),
    ("Le fichier PluginEngine.jar déposé sur le serveur sera utilisé.", "The PluginEngine.jar file put on the server will be used."),
    ("Le support des plugins du serveur : un paquet à part, installé seulement si vous en voulez. Sans lui, le serveur reste plus léger et aucun plugin ne peut y tourner.", "Plugin support for the server: a separate package, installed only if you want it. Without it, the server stays lighter and no plugin can run on it."),
    ("Le support des plugins est désactivé", "Plugin support is off"),
    ("Les plugins du serveur s'arrêtent et le moteur est supprimé. Les plugins, leurs réglages et leurs données sont gardés : ils repartent si vous le réinstallez.", "The server's plugins stop and the engine is deleted. The plugins, their settings and their data are kept: they start again if you reinstall it."),
    ("Les plugins sont coupés sur ce serveur (THERMOBOX_PLUGINS=false) : PluginEngine ne peut pas être installé d'ici.", "Plugins are turned off on this server (THERMOBOX_PLUGINS=false): PluginEngine cannot be installed from here."),
    ("Lire les bâtiments, étages et salles", "Read the buildings, floors and rooms"),
    ("Lire les températures et les consignes", "Read the temperatures and setpoints"),
    ("Moteur de plugins", "Plugin engine"),
    ("Nouvelle version {0} : elle demande", "New version {0}: it asks for"),
    ("Pas de plugins sur ce serveur", "No plugins on this server"),
    ("PluginEngine installé", "PluginEngine installed"),
    ("PluginEngine non installé", "PluginEngine not installed"),
    ("PluginEngine retiré : aucun plugin ne tourne plus sur le serveur", "PluginEngine removed: no plugin runs on the server any more"),
    ("Plugins serveur", "Server plugins"),
    ("Refuser", "Refuse"),
    ("Retirer", "Remove"),
    ("Retirer PluginEngine", "Remove PluginEngine"),
    ("Retirer PluginEngine ?", "Remove PluginEngine?"),
    ("Rien n'est chargé tant que vous ne l'activez pas.", "Nothing is loaded until you turn it on."),
    ("Répondre aux clients (ses propres adresses de l'API)", "Answer the clients (its own API addresses)"),
    ("Support des plugins", "Plugin support"),
    ("Supprimer", "Delete"),
    ("Supprimer ce plugin du serveur ?", "Delete this plugin from the server?"),
    ("Sur cet appareil. Désactivé, rien des plugins n'est chargé ; ceux déjà installés sont gardés.", "On this device. When off, nothing of the plugins is loaded; those already installed are kept."),
    ("Téléchargé par le serveur depuis la release ThermoBox {0} (environ 40 Mo), vérifié puis essayé. Sans Internet : déposez PluginEngine.jar dans {1} sur le serveur.", "Downloaded by the server from the ThermoBox {0} release (about 40 MB), verified, then tried. Without Internet: put PluginEngine.jar in {1} on the server."),
    ("Un plugin ajoute des pages, des panneaux ou un style à Thermobox. Rien n'est chargé tant que vous ne l'activez pas.", "A plugin adds pages, panels or a style to Thermobox. Nothing is loaded until you turn it on."),
    ("a installé PluginEngine", "installed PluginEngine"),
    ("a installé PluginEngine, le moteur des plugins serveur", "installed PluginEngine, the engine of the server plugins"),
    ("a modifié le plugin serveur {0}", "changed the server plugin {0}"),
    ("a retiré PluginEngine", "removed PluginEngine"),
    ("a retiré PluginEngine, le moteur des plugins serveur", "removed PluginEngine, the engine of the server plugins"),
    ("installé par {0}", "installed by {0}"),
    ("nouveau", "new"),
    ("{0} Mo", "{0} MB"),
    ("{0} sera arrêté et supprimé. Ses données restent dans la base : il les retrouve s'il est réinstallé.", "{0} will be stopped and deleted. Its data stays in the database: it finds it again if reinstalled."),
    ("Accepter les plugins du serveur", "Accept the server's plugins"),
    ("Activez-le dans Plugins.", "Turn it on in Plugins."),
    ("Afficher des notifications", "Show notifications"),
    ("Afficher la suite ({0} salles)", "Show the rest ({0} rooms)"),
    ("Ajouter des pages à la navigation", "Add pages to the navigation"),
    ("Ajouter des panneaux dans l'Aperçu et les salles", "Add panels to the Overview and the rooms"),
    ("Angular et natif", "Angular and native"),
    ("Archive trop grosse (10 Mo, 500 fichiers au plus)", "Archive too big (10 MB, 500 files at most)"),
    ("Aucun plugin", "No plugin"),
    ("Aucune permission", "No permission"),
    ("Aucune permission : il ne fait que s'exécuter, isolé", "No permission: it only runs, isolated"),
    ("Ce fichier n'est pas une archive de plugin (.tbplugin)", "This file is not a plugin archive (.tbplugin)"),
    ("Ce serveur n'envoie aucun plugin", "This server sends no plugin"),
    ("Chemin de fichier invalide dans plugin.json", "Invalid file path in plugin.json"),
    ("Chemin interdit dans l'archive : {0}", "Forbidden path in the archive: {0}"),
    ("Client inconnu dans plugin.json (angular, native)", "Unknown client in plugin.json (angular, native)"),
    ("Connaître votre nom d'utilisateur, votre rôle et le serveur", "Know your username, your role and the server"),
    ("Des fonctionnalités ajoutées à l'application. Chacun tourne isolé, avec les permissions affichées.", "Features added to the app. Each runs isolated, with the permissions shown."),
    ("Erreur", "Error"),
    ("Identifiant de plugin invalide (minuscules, chiffres, points et tirets)", "Invalid plugin identifier (lowercase letters, digits, dots and dashes)"),
    ("Il ne tournera pas ici : il est fait pour le client Angular (thème, HTML, mode ou onglets).", "It will not run here: it is made for the Angular client (theme, HTML, mode or tabs)."),
    ("Installer ce plugin ?", "Install this plugin?"),
    ("Installer un plugin", "Install a plugin"),
    ("Installer une archive…", "Install an archive…"),
    ("Installez une archive .tbplugin, ou acceptez les plugins du serveur.", "Install a .tbplugin archive, or accept the server's plugins."),
    ("Le code du plugin ({0}) manque dans l'archive", "The plugin's code ({0}) is missing from the archive"),
    ("Lecture des plugins du serveur…", "Reading the server's plugins…"),
    ("Les plugins du serveur ne sont pas acceptés sur cet appareil", "The server's plugins are not accepted on this device"),
    ("Les plugins installés sur ce serveur par son administrateur peuvent ajouter des pages et des panneaux à l'application. Ils s'exécutent isolés, comme les autres, avec les permissions affichées ; ils ne tournent que lorsque vous êtes connecté à ce serveur.", "The plugins installed on this server by its administrator can add pages and panels to the app. Like the others, they run isolated, with the permissions shown; they only run while you are connected to this server."),
    ("Lire les données du serveur (salles, températures, consignes…) avec vos droits", "Read the server's data (rooms, temperatures, setpoints…) with your rights"),
    ("Modifier les données du serveur (consignes, salles…) avec vos droits", "Change the server's data (setpoints, rooms…) with your rights"),
    ("Nom de plugin manquant ou trop long", "Plugin name missing or too long"),
    ("Partie client du plugin serveur non installée : {0}", "Client part of the server plugin not installed: {0}"),
    ("Pas pour ce système", "Not for this system"),
    ("Permission inconnue dans plugin.json", "Unknown permission in plugin.json"),
    ("Plugin arrêté", "Plugin stopped"),
    ("Plugin arrêté : {0}", "Plugin stopped: {0}"),
    ("Plugin d'un autre serveur", "Plugin of another server"),
    ("Plugin du client Angular seulement (thème, HTML, mode ou onglets)", "Angular client plugin only (theme, HTML, mode or tabs)"),
    ("Plugin du serveur", "Server plugin"),
    ("Plugins", "Plugins"),
    ("Plugins ThermoBox", "ThermoBox plugins"),
    ("Plugins du serveur indisponibles : {0}", "Server plugins unavailable: {0}"),
    ("Retirer ce plugin ?", "Remove this plugin?"),
    ("Un plugin du serveur porte déjà cet identifiant", "A server plugin already has this identifier"),
    ("Version de plugin invalide (ex. 1.0.0)", "Invalid plugin version (e.g. 1.0.0)"),
    ("l'archive est celle d'un autre plugin", "the archive is another plugin's"),
    ("l'archive reçue n'est pas celle annoncée par le serveur", "the archive received is not the one announced by the server"),
    ("plugin du serveur", "server plugin"),
    ("plugin.json introuvable dans l'archive", "plugin.json not found in the archive"),
    ("plugin.json n'est pas du JSON valide", "plugin.json is not valid JSON"),
    ("plugins du serveur", "server plugins"),
    ("view.render (HTML) n'existe que dans le client Angular : utilisez view.show (composants)", "view.render (HTML) only exists in the Angular client: use view.show (components)"),
    ("{0} demande :", "{0} asks for:"),
    ("{0} et ses données seront supprimés de cet appareil.", "{0} and its data will be removed from this device."),
    ("{0} installé", "{0} installed"),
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
