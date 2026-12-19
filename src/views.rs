//! Vues `.nuiv` et styles `.nuis` du client (dossier `ui/`).
//!
//! Les textes des vues sont écrits en français, comme dans le code : ils
//! passent par la traduction (`i18n::tr`) avant la lecture de la vue. Les
//! styles sont la couche « app » ; le thème choisi par l'utilisateur
//! (Préférences › Apparence) est la couche « user », par-dessus.

use nativeui::markup::Source;
use nativeui::prelude::*;

use crate::i18n::tr;

/// Charge le style du client (au démarrage, avant les pages).
pub fn load_styles() {
    if let Err(e) = nativeui::markup::load_style("app", nativeui::include_ui!("ui/style/app.nuis")) {
        eprintln!("ThermoBox : style du client ignoré : {e}");
    }
}

/// Thème de l'utilisateur (fichier `.nuis` surveillé), ou aucun.
pub fn set_user_style(path: Option<&str>) -> Result<(), String> {
    match path.filter(|p| !p.is_empty()) {
        Some(p) => nativeui::markup::load_style_file("user", p).map_err(|e| e.to_string()),
        None => nativeui::markup::set_style("user", "").map_err(|e| e.to_string()),
    }
}

/// Vue traduite. Une vue invalide est une erreur de programmation.
pub fn view(src: Source) -> View {
    let text = translate(&src.current_text());
    match View::parse(&text) {
        Ok(v) => v,
        Err(e) => panic!("vue invalide : {e}"),
    }
}

/// Traduit les attributs de texte et le contenu texte des éléments.
pub fn translate(src: &str) -> String {
    const ATTRS: [&str; 6] = ["text", "title", "subtitle", "placeholder", "tooltip", "items"];
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(lt) = rest.find('<') {
        // Contenu texte avant la balise.
        let (text, tail) = rest.split_at(lt);
        out.push_str(&translate_text(text));
        if tail.starts_with("<!--") {
            let end = tail.find("-->").map(|i| i + 3).unwrap_or(tail.len());
            out.push_str(&tail[..end]);
            rest = &tail[end..];
            continue;
        }
        let end = tail.find('>').map(|i| i + 1).unwrap_or(tail.len());
        let mut tag = tail[..end].to_string();
        for a in ATTRS {
            tag = translate_attr(&tag, a);
        }
        out.push_str(&tag);
        rest = &tail[end..];
    }
    out.push_str(&translate_text(rest));
    out
}

fn translate_text(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() {
        return text.to_string();
    }
    let lead = &text[..text.len() - text.trim_start().len()];
    let trail = &text[text.trim_end().len()..];
    format!("{lead}{}{trail}", escape(&tr(&unescape(t))))
}

fn translate_attr(tag: &str, name: &str) -> String {
    let pat = format!(" {name}=\"");
    let Some(i) = tag.find(&pat) else { return tag.to_string() };
    let start = i + pat.len();
    let Some(len) = tag[start..].find('"') else { return tag.to_string() };
    let value = &tag[start..start + len];
    let translated = if name == "items" {
        value.split(';').map(|v| escape(&tr(&unescape(v)))).collect::<Vec<_>>().join(";")
    } else {
        escape(&tr(&unescape(value)))
    };
    format!("{}{}{}", &tag[..start], translated, &tag[start + len..])
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_parse() {
        for f in std::fs::read_dir("ui/style").unwrap() {
            let p = f.unwrap().path();
            let s = std::fs::read_to_string(&p).unwrap();
            if let Err(e) = nativeui::StyleSheet::parse(&s) {
                panic!("{} : {e}", p.display());
            }
        }
    }

    #[test]
    fn views_parse() {
        for f in std::fs::read_dir("ui/views").unwrap() {
            let p = f.unwrap().path();
            let s = std::fs::read_to_string(&p).unwrap();
            if let Err(e) = nativeui::markup::parse_view(&translate(&s)) {
                panic!("{} : {e}", p.display());
            }
        }
    }

    #[test]
    fn translation_keeps_markup() {
        let v = translate(r#"<Label class="x" tooltip="Fermer">Bonjour &amp; bienvenue</Label>"#);
        assert!(v.starts_with("<Label class=\"x\" tooltip=\""));
        assert!(v.ends_with("</Label>"));
    }
}
