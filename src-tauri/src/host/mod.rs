#[cfg(windows)]
pub(crate) use aura_runtime::host::PROFILE;
pub(crate) use aura_runtime::host::{attach, ready};
pub fn handshake() -> bool {
    if !aura_runtime::host::handshake() {
        return false;
    }
    // A missing runtime can open a blocking native dialog in production.
    // Tell the parent before it receives ready or the app opens any data.
    #[cfg(windows)]
    if tauri::webview_version().is_err() {
        use std::io::{self, Write};
        const PROTOCOL: u8 = 2;
        let failure = serde_json::json!({
            "type": "unavailable", "protocol": PROTOCOL, "host": PROFILE.id, "code": "webview"
        });
        let _ = writeln!(io::stdout(), "{failure}");
        return false;
    }
    true
}

// Exercise the actual Windows GUI binary and pipes with a synthetic parent,
// before Tauri creates windows, registers shortcuts or opens any user data.
#[cfg(debug_assertions)]
pub(crate) fn check_development_pipes(runtime: &aura_runtime::Runtime) {
    attach(|| std::process::exit(2)).expect("host test pipe");
    ready().expect("host ready");
    tauri::async_runtime::block_on(async {
        let mut config = crate::AppConfig::default();
        assert!(config.desktop.local_only && !config.aura_mode_enabled);
        assert!(crate::desktop::validate_service(&config).is_err());
        config.desktop.local_only = false;
        assert!(runtime.probe(config.clone()).await.unwrap().ok);
        let sample = runtime.sample(config).await.unwrap();
        assert!(sample.ok && sample.translated_text.is_some_and(|s| !s.is_empty()));
    });
}
