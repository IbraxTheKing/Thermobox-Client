//! Version de l'application : `THERMOBOX_VERSION` (le tag publié), sinon celle de Cargo.toml.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=THERMOBOX_VERSION");
    let version = std::env::var("THERMOBOX_VERSION")
        .ok()
        .map(|v| v.trim().trim_start_matches('v').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=THERMOBOX_VERSION={version}");
}
