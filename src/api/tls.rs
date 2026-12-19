//! Les serveurs ThermoBox dont le système ne connaît pas le certificat
//! (auto-signé, créé par le serveur lui-même) : l'utilisateur compare son
//! empreinte SHA-256 avec celle que le serveur affiche au démarrage et lui
//! fait confiance ; ce certificat-là, et lui seul, est alors accepté pour ce
//! nom d'hôte (« épinglé »). Un certificat que le système connaît (autorité
//! publique, ou installée sur la machine comme celle de mkcert) est accepté
//! comme d'habitude. Même règle que `src-tauri/src/tls.rs`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};

/// « AB:CD:… » : SHA-256 d'un certificat, comme le serveur l'affiche.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

#[derive(Default)]
struct Shared {
    /// Hôte → empreinte à laquelle l'utilisateur fait confiance.
    pins: RwLock<HashMap<String, String>>,
    /// Hôte → empreinte du dernier certificat présenté.
    seen: Mutex<HashMap<String, String>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shared")
    }
}

#[derive(Debug)]
struct Verifier {
    inner: Arc<WebPkiServerVerifier>,
    provider: Arc<CryptoProvider>,
    shared: Arc<Shared>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let host = server_name.to_str().to_lowercase();
        let fp = fingerprint(end_entity.as_ref());
        if let Ok(mut seen) = self.shared.seen.lock() {
            seen.insert(host.clone(), fp.clone());
        }
        match self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now) {
            Ok(v) => Ok(v),
            Err(e) => {
                let pinned = self.shared.pins.read().map(|p| p.get(&host) == Some(&fp)).unwrap_or(false);
                if pinned {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();

fn shared() -> Arc<Shared> {
    SHARED.get_or_init(|| Arc::new(Shared::default())).clone()
}

/// Configuration TLS de l'agent HTTP (créée au premier appel).
pub fn config() -> Result<Arc<rustls::ClientConfig>, String> {
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .map_err(|e| e.to_string())?;
            let verifier = Arc::new(Verifier { inner, provider: provider.clone(), shared: shared() });
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

/// Remplace les serveurs auxquels l'utilisateur fait confiance.
pub fn set_pins(pins: &HashMap<String, String>) {
    if let Ok(mut p) = shared().pins.write() {
        *p = pins.iter().map(|(h, f)| (h.to_lowercase(), f.to_uppercase())).collect();
    }
}

/// Empreinte du dernier certificat présenté par `host`.
pub fn seen(host: &str) -> Option<String> {
    shared().seen.lock().ok().and_then(|s| s.get(&host.to_lowercase()).cloned())
}
