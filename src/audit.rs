//! Le journal des modifications, en phrases.

use crate::format;
use crate::i18n::{tr, tr1, tr2};

pub fn describe(e: &crate::api::models::AuditEntry) -> String {
    let name = e.target_name.clone().or(e.target_id.map(|i| format!("#{i}"))).unwrap_or_default();
    let (domain, act) = e.action.split_once('.').unwrap_or((e.action.as_str(), ""));
    let changes = e.details.as_ref().and_then(|d| d.get("changes")).cloned().unwrap_or(serde_json::Value::Null);
    let t = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_f64()).map(|x| format::with_symbol(Some(x))).unwrap_or_else(|| "—".into());
    let verb = match act {
        "create" => tr("a créé"),
        "delete" => tr("a supprimé"),
        "move" => tr("a déplacé"),
        "enable" => tr("a activé"),
        "disable" => tr("a désactivé"),
        _ => tr("a modifié"),
    };
    match domain {
        "setpoint" => tr2("a réglé la consigne de {0} sur {1}", &name, t(changes.get("value").or(changes.get("setpoint")))),
        "element" => format!("{verb} {name}"),
        "measurement" | "roomtemp" => format!("{verb} {} {name}", tr("une mesure de")),
        "user" => format!("{verb} {} {name}", tr("le compte")),
        "users" => tr("a importé des comptes"),
        "invitation" => if act == "create" { tr("a créé une invitation") } else { tr("a supprimé une invitation") },
        "group" => format!("{verb} {} {name}", tr("le groupe")),
        "channel" => format!("{verb} {} {name}", tr("le canal")),
        "rule" => format!("{verb} {} {name}", tr("la règle")),
        "logo" => tr("a changé le logo du serveur"),
        "limits" => tr("a changé les températures acceptées"),
        "https" => match changes.get("enabled").or(e.details.as_ref().and_then(|d| d.get("enabled"))).and_then(|v| v.as_bool()) {
            Some(false) => tr("a désactivé HTTPS"),
            _ => tr("a activé HTTPS"),
        },
        "name" => tr("a changé le nom du serveur"),
        "style" => tr("a changé le style"),
        "update" => tr1("a lancé l'installation de {0}", &name),
        "account" => tr("a changé un mot de passe"),
        "engine" => if e.action.ends_with("remove") { tr("a retiré PluginEngine") } else { tr("a installé PluginEngine") },
        "plugin" => tr1("a modifié le plugin serveur {0}", &name),
        "audit" => tr("a changé la conservation du journal"),
        _ => format!("{} {name}", e.action),
    }
}
