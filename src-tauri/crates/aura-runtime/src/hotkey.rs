pub fn default_hotkey() -> &'static str {
    ""
}

pub fn normalize_persisted_hotkey(hotkey: &str) -> String {
    hotkey.trim().to_owned()
}
