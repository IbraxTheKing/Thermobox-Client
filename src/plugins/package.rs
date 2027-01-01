//! Les archives de plugins (`.tbplugin`, un zip) — `plugins/plugin-package.ts` et
//! `plugin-model.ts` du client Angular : le même format, les mêmes règles.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::i18n::{tr, tr1};

/// Ce qu'un plugin peut demander (celles du client Angular ; les dernières ne sont que là-bas).
pub const PERMISSIONS: [&str; 9] = [
    "server.read",
    "server.write",
    "account",
    "ui.pages",
    "ui.panels",
    "ui.theme",
    "ui.mode",
    "ui.tabs",
    "notifications",
];
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    /// Ses pages décrites sans code (`view.json`) : il tourne dans les deux clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clients: Option<Vec<String>>,
}

impl Manifest {
    pub fn main(&self) -> &str {
        self.main.as_deref().unwrap_or("main.js")
    }

    /// Il tourne dans ce client : tout y est décrit, rien n'y est du code.
    pub fn universal(&self) -> bool {
        self.view.is_some()
    }

    /// L'index d'un dépôt le dit (`clients`, écrit par `plugin:pack`).
    pub fn for_native(&self) -> bool {
        self.clients.iter().flatten().any(|c| c == "native")
    }

    /// Ses catégories, sinon devinées comme le client Angular.
    pub fn kinds(&self) -> Vec<String> {
        match &self.categories {
            Some(c) if !c.is_empty() => c.clone(),
            _ if self.theme.is_some() || (!self.permissions.is_empty() && self.permissions.iter().all(|p| p == "ui.theme")) => vec!["theme".into()],
            _ => vec!["feature".into()],
        }
    }

    /// Il tourne sur ce système (`platforms` absent : tous).
    pub fn runs_here(&self) -> bool {
        let os = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        self.platforms
            .as_ref()
            .map(|p| p.is_empty() || p.iter().any(|x| x == os))
            .unwrap_or(true)
    }
}

/// Une archive lue : son manifeste, ses fichiers, son SHA-256.
#[derive(Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub files: HashMap<String, Vec<u8>>,
    pub sha256: String,
}

impl Package {
    pub fn text(&self, path: &str) -> Option<String> {
        self.files
            .get(path)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Un chemin dans l'archive : pas de sortie possible.
pub fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() < 200
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.split('/').any(|s| s == ".." || s.is_empty())
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (3..=64).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'.' || *c == b'-')
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
}

fn semver(v: &str) -> bool {
    let core = v.split('-').next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|c| c.is_ascii_digit()))
}

/// Lit une archive (plugin.json à sa racine, ou dans son seul dossier) : le
/// manifeste vérifié, les chemins gardés dans l'archive, les tailles bornées.
pub fn read(bytes: &[u8]) -> Result<Package, String> {
    const MAX_BYTES: u64 = 10 * 1024 * 1024;
    const MAX_FILES: usize = 500;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| tr("Ce fichier n'est pas une archive de plugin (.tbplugin)"))?;
    if zip.len() > MAX_FILES {
        return Err(tr("Archive trop grosse (10 Mo, 500 fichiers au plus)"));
    }
    let mut entries: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut f = zip
            .by_index(i)
            .map_err(|_| tr("Ce fichier n'est pas une archive de plugin (.tbplugin)"))?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().to_string();
        let mut data = Vec::new();
        (&mut f)
            .take(MAX_BYTES + 1 - total.min(MAX_BYTES))
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        total += data.len() as u64;
        if total > MAX_BYTES {
            return Err(tr("Archive trop grosse (10 Mo, 500 fichiers au plus)"));
        }
        entries.insert(name, data);
    }
    let root = if entries.contains_key("plugin.json") {
        String::new()
    } else {
        entries
            .keys()
            .find(|k| k.ends_with("/plugin.json") && k.matches('/').count() == 1)
            .map(|k| k.trim_end_matches("plugin.json").to_string())
            .ok_or_else(|| tr("plugin.json introuvable dans l'archive"))?
    };
    let mut files = HashMap::new();
    for (name, data) in entries {
        let Some(path) = name.strip_prefix(&root) else {
            continue;
        };
        if !safe_path(path) {
            return Err(tr1("Chemin interdit dans l'archive : {0}", &name));
        }
        files.insert(path.to_string(), data);
    }
    let manifest: Manifest = serde_json::from_slice(
        files
            .get("plugin.json")
            .map(|v| v.as_slice())
            .unwrap_or(b""),
    )
    .map_err(|_| tr("plugin.json n'est pas du JSON valide"))?;
    check(&manifest)?;
    let start = manifest.view.as_deref().unwrap_or(manifest.main());
    let Some(first) = files.get(start) else {
        return Err(tr1("{0} manque dans l'archive", start));
    };
    if manifest.view.is_some() {
        super::engine::read(&String::from_utf8_lossy(first))?;
    }
    Ok(Package {
        manifest,
        files,
        sha256: sha256(bytes),
    })
}

pub fn check(m: &Manifest) -> Result<(), String> {
    if !valid_id(&m.id) {
        return Err(tr(
            "Identifiant de plugin invalide (minuscules, chiffres, points et tirets)",
        ));
    }
    if m.name.trim().is_empty() || m.name.chars().count() > 60 {
        return Err(tr("Nom de plugin manquant ou trop long"));
    }
    if !semver(&m.version) {
        return Err(tr("Version de plugin invalide (ex. 1.0.0)"));
    }
    if m.permissions
        .iter()
        .any(|p| !PERMISSIONS.contains(&p.as_str()))
    {
        return Err(tr("Permission inconnue dans plugin.json"));
    }
    if let Some(c) = &m.clients {
        if c.iter().any(|x| x != "angular" && x != "native") {
            return Err(tr("Client inconnu dans plugin.json (angular, native)"));
        }
    }
    for f in [m.main.as_deref(), m.view.as_deref(), m.theme.as_deref(), m.icon.as_deref()]
        .into_iter()
        .flatten()
    {
        if !safe_path(f) {
            return Err(tr("Chemin de fichier invalide dans plugin.json"));
        }
    }
    Ok(())
}

/// Ce que l'utilisateur lit avant d'accepter.
pub fn permission_label(p: &str) -> String {
    match p {
        "server.read" => {
            tr("Lire les données du serveur (salles, températures, consignes…) avec vos droits")
        }
        "server.write" => {
            tr("Modifier les données du serveur (consignes, salles…) avec vos droits")
        }
        "account" => tr("Connaître votre nom d'utilisateur, votre rôle et le serveur"),
        "ui.pages" => tr("Ajouter des pages à la navigation"),
        "ui.panels" => tr("Ajouter des panneaux dans l'Aperçu et les salles"),
        "notifications" => tr("Afficher des notifications"),
        "ui.theme" => tr("Modifier l'apparence de toute l'application"),
        "ui.mode" => tr("Afficher le mode Pro ou Maison sur cet appareil, quel que soit le choix du serveur"),
        "ui.tabs" => tr("Ouvrir les pages dans des onglets"),
        other => other.to_string(),
    }
}
