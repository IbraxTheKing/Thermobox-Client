//! Version du client et, sous Windows, icône et manifeste de l'exécutable
//! (Per-Monitor V2, Windows 10/11, sans console en version finale).
//!
//! `THERMOBOX_VERSION` (écrite par la CI : le tag publié, 26.12.1-beta.2,
//! 27.01.0…) est la version affichée et comparée aux releases ; sans elle,
//! celle de Cargo.toml. Cargo.toml garde un semver simple : le tag n'a pas à
//! y être recopié (27.01.0 n'y serait pas accepté).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=THERMOBOX_VERSION");
    println!("cargo:rerun-if-env-changed=THERMOBOX_UPDATER_PUBKEY");
    let version = std::env::var("THERMOBOX_VERSION")
        .ok()
        .map(|v| v.trim().trim_start_matches('v').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=THERMOBOX_VERSION={version}");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "ThermoBox");
        res.set("FileDescription", "ThermoBox");
        res.set("ProductVersion", &version);
        res.set("FileVersion", version.split('-').next().unwrap_or(&version));
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#,
        );
        let _ = res.compile();
    }
}
