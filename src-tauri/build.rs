#[path = "src/guest_endpoint.rs"]
mod guest_endpoint;

fn main() {
    println!("cargo:rerun-if-env-changed=AURA_GUEST_TRIAL_URL");
    match std::env::var("AURA_GUEST_TRIAL_URL") {
        Err(std::env::VarError::NotPresent) => {}
        Ok(value) if value.is_empty() || guest_endpoint::parse_bundled_endpoint(&value).is_some() => {}
        _ => panic!(
            "AURA_GUEST_TRIAL_URL must be empty or a full HTTPS URL ending in /v1/trial, without credentials, a query, or a fragment."
        ),
    }
    tauri_build::build()
}
