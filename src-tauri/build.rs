#[cfg(feature = "guest-trial")]
#[path = "src/guest_endpoint.rs"]
mod guest_endpoint;

#[cfg(feature = "guest-trial")]
fn check_guest_endpoint() {
    println!("cargo:rerun-if-env-changed=AURA_GUEST_TRIAL_URL");
    match std::env::var("AURA_GUEST_TRIAL_URL") {
        Err(std::env::VarError::NotPresent) => {}
        Ok(value) if value.is_empty() || guest_endpoint::parse_bundled_endpoint(&value).is_some() => {}
        _ => panic!(
            "AURA_GUEST_TRIAL_URL must be empty or a full HTTPS URL ending in /v1/trial, without credentials, a query, or a fragment."
        ),
    }
}

fn main() {
    // Only companion targets include the private host transport.
    println!("cargo:rustc-check-cfg=cfg(aura_host)");
    #[cfg(feature = "dsh-companion")]
    println!("cargo:rustc-cfg=aura_host");
    #[cfg(feature = "guest-trial")]
    check_guest_endpoint();
    // Only opted-in builds may include the nested guest-trial grants.
    println!("cargo:rerun-if-changed=capabilities");
    println!("cargo:rerun-if-changed=permissions");
    let attrs = tauri_build::Attributes::new();
    let attrs = if cfg!(feature = "guest-trial") {
        attrs
    } else {
        attrs
            .app_manifest(
                tauri_build::AppManifest::new().permissions_path_pattern("permissions/*.json"),
            )
            .capabilities_path_pattern("capabilities/*.json")
    };
    tauri_build::try_build(attrs).expect("Unable to prepare the Aura desktop application")
}
