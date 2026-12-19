//! Client de l'API v2 de ThermoBox (bloquant : appelé depuis des fils de
//! travail, voir `app::spawn`). Les adresses suivent celles du client
//! Angular (`core/api.config.ts`) : `https://hôte:port/api` + `/v2/…`.

pub mod models;
pub mod tls;

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::i18n::{tr, tr1};

#[derive(Clone, Debug)]
pub struct ApiError {
    /// 0 : le serveur n'a pas répondu.
    pub status: u16,
    pub message: String,
    pub code: Option<String>,
    /// Certificat inconnu du système : (hôte, empreinte).
    pub certificate: Option<(String, String)>,
}

impl ApiError {
    fn network(why: String, url: &str) -> Self {
        let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_lowercase()));
        let unknown = why.contains("UnknownIssuer")
            || why.contains("invalid peer certificate")
            || why.contains("NotValidForName")
            || why.contains("certificate");
        let certificate = if unknown {
            host.as_ref().and_then(|h| tls::seen(h).map(|fp| (h.clone(), fp)))
        } else {
            None
        };
        let base = tr("Le serveur ThermoBox ne répond pas");
        let message = if why.is_empty() { base } else { format!("{base} ({why})") };
        Self { status: 0, message, code: None, certificate }
    }

    pub fn is(&self, status: u16) -> bool {
        self.status == status
    }

    /// 404 / 405 : le serveur ne connaît pas cette fonction (version plus ancienne).
    pub fn missing(&self) -> bool {
        self.status == 404 || self.status == 405
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let mut b = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            // Une redirection vers un autre hôte y porterait le jeton.
            .redirects(0)
            .user_agent(concat!("ThermoBox-Native/", env!("CARGO_PKG_VERSION")));
        if let Ok(cfg) = tls::config() {
            b = b.tls_config(cfg);
        }
        b.build()
    })
}

/// « thermobox.exemple.fr:8443 » → « https://thermobox.exemple.fr:8443/api ».
pub fn to_base(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_lowercase();
    let mut url = if lower.starts_with("http://") || lower.starts_with("https://") { raw.to_string() } else { format!("https://{raw}") };
    while url.ends_with('/') {
        url.pop();
    }
    if !url.to_lowercase().ends_with("/api") {
        url.push_str("/api");
    }
    Some(url)
}

/// « https://thermobox.exemple.fr/api » → « thermobox.exemple.fr ».
pub fn readable(base: &str) -> String {
    let mut s = base.trim().to_string();
    if s.to_lowercase().starts_with("https://") {
        s = s[8..].to_string();
    }
    if s.to_lowercase().ends_with("/api") {
        s.truncate(s.len() - 4);
    }
    s.trim_end_matches('/').to_string()
}

/// Accès à un serveur, avec ou sans jeton.
#[derive(Clone, Debug)]
pub struct Api {
    pub base: String,
    pub token: Option<String>,
}

impl Api {
    pub fn new(base: &str, token: Option<&str>) -> Self {
        Self { base: base.to_string(), token: token.map(str::to_string) }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}/v2{}", self.base, path)
    }

    fn request(&self, method: &str, path: &str, query: &[(&str, String)]) -> ureq::Request {
        let mut r = agent().request(method, &self.url(path)).set("Accept", "application/json");
        for (k, v) in query {
            r = r.query(k, v);
        }
        if let Some(t) = &self.token {
            r = r.set("Authorization", &format!("Bearer {t}"));
        }
        r
    }

    fn finish(resp: Result<ureq::Response, ureq::Error>, url: &str) -> ApiResult<(Vec<u8>, Option<String>, Option<String>)> {
        match resp {
            Ok(r) => {
                let total = r.header("X-Total-Count").map(str::to_string);
                let ctype = r.header("Content-Type").map(str::to_string);
                let mut body = Vec::new();
                r.into_reader().take(64 * 1024 * 1024).read_to_end(&mut body).map_err(|e| ApiError::network(e.to_string(), url))?;
                Ok((body, total, ctype))
            }
            Err(ureq::Error::Status(status, r)) => {
                let text = r.into_string().unwrap_or_default();
                Err(error_of(status, &text))
            }
            Err(ureq::Error::Transport(t)) => {
                let mut why = t.to_string();
                if let Some(src) = std::error::Error::source(&t) {
                    why = format!("{why}: {src}");
                }
                Err(ApiError::network(why, url))
            }
        }
    }

    fn decode<T: DeserializeOwned>(body: &[u8]) -> ApiResult<T> {
        let text = if body.iter().all(|b| b.is_ascii_whitespace()) { &b"null"[..] } else { body };
        serde_json::from_slice(text).map_err(|e| ApiError {
            status: 200,
            message: tr1("Réponse inattendue du serveur ({0})", e),
            code: None,
            certificate: None,
        })
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> ApiResult<T> {
        let url = self.url(path);
        let (b, _, _) = Self::finish(self.request("GET", path, query).call(), &url)?;
        Self::decode(&b)
    }

    /// GET avec l'en-tête `X-Total-Count` (pagination).
    pub fn get_counted<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> ApiResult<(T, Option<u64>)> {
        let url = self.url(path);
        let (b, total, _) = Self::finish(self.request("GET", path, query).call(), &url)?;
        Ok((Self::decode(&b)?, total.and_then(|t| t.parse().ok())))
    }

    pub fn get_bytes(&self, path: &str, query: &[(&str, String)]) -> ApiResult<Vec<u8>> {
        let url = self.url(path);
        Self::finish(self.request("GET", path, query).call(), &url).map(|(b, _, _)| b)
    }

    pub fn send<B: Serialize, T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<&B>) -> ApiResult<T> {
        self.send_q(method, path, &[], body)
    }

    pub fn send_q<B: Serialize, T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, String)],
        body: Option<&B>,
    ) -> ApiResult<T> {
        let url = self.url(path);
        let r = self.request(method, path, query);
        let resp = match body {
            Some(b) => r.send_json(serde_json::to_value(b).unwrap_or(Value::Null)),
            None => r.call(),
        };
        let (b, _, _) = Self::finish(resp, &url)?;
        Self::decode(&b)
    }

    pub fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        self.send("POST", path, Some(body))
    }

    pub fn put<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        self.send("PUT", path, Some(body))
    }

    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        self.send::<Value, T>("DELETE", path, None)
    }

    /// Corps binaire (photo, logo, fichier d'import).
    pub fn send_bytes<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, String)],
        bytes: &[u8],
        content_type: &str,
    ) -> ApiResult<T> {
        let url = self.url(path);
        let r = self.request(method, path, query).set("Content-Type", content_type);
        let (b, _, _) = Self::finish(r.send_bytes(bytes), &url)?;
        Self::decode(&b)
    }
}

/// Message d'erreur d'une réponse du serveur (comme `errorMessage`).
fn error_of(status: u16, text: &str) -> ApiError {
    let mut code = None;
    let mut message = None;
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        code = v.get("code").and_then(|c| c.as_str()).map(str::to_string);
        message = v
            .get("error")
            .and_then(|c| c.as_str())
            .or_else(|| v.get("message").and_then(|c| c.as_str()))
            .map(str::to_string);
    } else if !text.trim().is_empty() && !text.trim_start().starts_with('<') {
        message = Some(text.trim().to_string());
    }
    let message = message.unwrap_or_else(|| match status {
        403 => tr("Action non autorisée"),
        404 => tr("Élément introuvable"),
        _ => format!("{} ({status})", tr("Erreur inattendue")),
    });
    ApiError { status, message, code, certificate: None }
}

/// Informations publiques d'un serveur (`GET /api/server`, 26.11 et plus).
pub fn server_info(base: &str) -> ApiResult<models::ServerInfo> {
    let url = format!("{base}/server");
    let (b, _, _) = Api::finish(agent().get(&url).set("Accept", "application/json").call(), &url)?;
    Api::decode(&b)
}

/// Logo du serveur (26.12), en octets.
pub fn server_logo(base: &str, size: u32) -> ApiResult<Vec<u8>> {
    Api::new(base, None).get_bytes("/server/logo", &[("size", size.to_string())])
}

/// Version publiée du client sur GitHub (Releases).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
}

/// Dernières versions publiées du client (`Thermobox-Ng-Client`).
pub fn client_releases() -> Result<Vec<GhRelease>, String> {
    agent()
        .get("https://api.github.com/repos/IbraxTheKing/Thermobox-Ng-Client/releases?per_page=20")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .into_json::<Vec<GhRelease>>()
        .map_err(|e| e.to_string())
}

/// « v26.12.1 » → (26, 12, 1) pour comparer les versions.
pub fn version_key(tag: &str) -> Vec<u32> {
    tag.trim_start_matches(['v', 'V'])
        .split(['.', '-'])
        .map_while(|p| p.parse().ok())
        .collect()
}
