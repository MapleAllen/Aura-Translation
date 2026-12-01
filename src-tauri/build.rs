fn main() {
    println!("cargo:rerun-if-env-changed=AURA_GUEST_TRIAL_URL");
    tauri_build::build()
}
