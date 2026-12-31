use crate::hotkey;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Supported translation provider identifiers.
/// Each variant maps to a predefined API base URL and auth scheme.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    DeepSeek,
    OpenRouter,
    Ollama,
    Compatible,
    Mcp,
    #[cfg(feature = "dsh")]
    #[cfg_attr(feature = "dsh", serde(rename = "dsh"))]
    Host,
}

impl Provider {
    /// Returns the default API base URL for this provider.
    pub fn default_base_url(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "https://api.deepseek.com",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Compatible => "http://127.0.0.1:1234/v1",
            Provider::Mcp => "http://127.0.0.1:8000/mcp",
            #[cfg(feature = "dsh")]
            Provider::Host => crate::host::PROFILE.endpoint,
            Provider::Ollama => "http://localhost:11434/v1",
        }
    }

    /// Upgrade only the built-in bases shipped before they included the API version.
    pub fn canonical_base_url<'a>(&self, base_url: &'a str) -> &'a str {
        // MCP endpoints and stdio commands are exact authorization identities.
        if self == &Self::Mcp {
            return base_url.trim();
        }
        let base_url = base_url.trim().trim_end_matches('/');
        let base_url = base_url
            .trim_end_matches("/chat/completions")
            .trim_end_matches('/');
        if matches!(self, Self::Ollama | Self::OpenRouter) {
            if let Ok(url) = url::Url::parse(base_url) {
                let normalized = url.as_str().trim_end_matches('/');
                let preset = self.default_base_url();
                if normalized == preset || Some(normalized) == preset.strip_suffix("/v1") {
                    return preset;
                }
            }
        }
        base_url
    }

    pub fn chat_completions_url(&self, base_url: &str) -> String {
        format!("{}/chat/completions", self.canonical_base_url(base_url))
    }

    /// Returns the default model list for this provider.
    pub fn default_models(&self) -> Vec<String> {
        match self {
            Provider::DeepSeek => {
                vec!["deepseek-chat".to_string(), "deepseek-reasoner".to_string()]
            }
            Provider::OpenRouter => vec![
                "mistralai/mistral-7b-instruct".to_string(),
                "google/gemma-3-27b-it".to_string(),
                "meta-llama/llama-3.3-70b-instruct".to_string(),
            ],
            Provider::Compatible => vec![],
            Provider::Mcp => vec!["translate".into()],
            #[cfg(feature = "dsh")]
            Provider::Host => vec![crate::host::PROFILE.model.into()],
            Provider::Ollama => vec![
                "mistral".to_string(),
                "llama3".to_string(),
                "qwen2.5".to_string(),
            ],
        }
    }

    pub fn requires_api_key(&self) -> bool {
        matches!(self, Provider::DeepSeek | Provider::OpenRouter)
    }
    pub fn supports_key(&self) -> bool {
        #[cfg(feature = "dsh")]
        if crate::scope::host_managed() || self == &Self::Host {
            return false;
        }
        !matches!(self, Provider::Ollama)
    }

    /// Returns a stable lowercase identifier for diagnostics and request identity.
    /// Matches the persisted `serde` representation so identity comparisons stay readable.
    pub fn as_str(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "deepseek",
            Provider::OpenRouter => "openrouter",
            Provider::Ollama => "ollama",
            Provider::Compatible => "compatible",
            Provider::Mcp => "mcp",
            #[cfg(feature = "dsh")]
            Provider::Host => crate::host::PROFILE.id,
        }
    }

    pub fn secret_account_name(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "provider:deepseek",
            Provider::OpenRouter => "provider:openrouter",
            Provider::Ollama => "provider:ollama",
            Provider::Compatible => "provider:compatible",
            Provider::Mcp => "provider:mcp",
            #[cfg(feature = "dsh")]
            Provider::Host => crate::host::SECRET_ACCOUNT,
        }
    }

    pub fn profile_secret_account_name(&self, profile_id: &str) -> String {
        format!("profile:{}:{}", profile_id, self.secret_account_name())
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyStorage {
    #[default]
    System,
    PlaintextFallback,
    LegacyPlaintext,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowPlacement {
    pub x: f64,
    pub y: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub monitor: Option<String>,
}

/// Application configuration stored as JSON preferences.
/// Provider API keys use the system credential store by default and only fall back
/// to plaintext JSON when the user explicitly selects that storage mode.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AppConfig {
    pub desktop: crate::desktop::Preferences,
    pub recipe: crate::desktop::Recipe,
    pub api_key: String,
    pub api_key_storage: ApiKeyStorage,
    pub active_profile_id: String,
    pub model: String,
    pub source_lang: String,
    pub target_lang: String,
    pub hotkey: String,
    /// Translate-on-copy preference (legacy wire name). Never derive this from
    /// desktop.mode (presentation) or desktop.selection (native selection access).
    pub aura_mode_enabled: bool,
    /// Whether automatic translation should skip text that looks like credentials.
    pub aura_guard_enabled: bool,
    /// Whether the translation window should stay pinned above other windows.
    pub window_pinned: bool,
    /// The active translation provider.
    pub provider: Provider,
    /// The API base URL for the active provider.
    /// Defaults to the provider's canonical URL but can be overridden (e.g. for custom Ollama ports).
    pub api_base_url: String,
    /// The ordered list of model identifiers shown in the Settings dropdown.
    /// Populated from the provider's defaults on first load.
    pub available_models: Vec<String>,
    /// Last known placement for the settings tool window.
    pub settings_window_placement: Option<WindowPlacement>,
    /// Last known placement for the pinned translation window.
    pub pinned_translation_placement: Option<WindowPlacement>,
    /// Whether the user has completed first-run setup.
    ///
    /// This is an explicit flag rather than an inference from window placement, so onboarding
    /// shows exactly once and upgrading users are never re-onboarded.
    pub setup_completed: bool,
    /// Whether background translation events may raise system notifications.
    /// Translation chatter only; startup configuration failures are always reported.
    pub notifications_enabled: bool,
}

// Custom Deserialize so provider-dependent defaults keep following the selected provider.
impl<'de> Deserialize<'de> for AppConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Helper {
            desktop: Option<crate::desktop::Preferences>,
            #[serde(default)]
            recipe: crate::desktop::Recipe,
            #[serde(default)]
            api_key: String,
            api_key_storage: Option<ApiKeyStorage>,
            #[serde(
                default = "default_active_profile_id",
                deserialize_with = "crate::profiles::deserialize_profile_id"
            )]
            active_profile_id: String,
            model: Option<String>,
            #[serde(default = "default_source_lang")]
            source_lang: String,
            #[serde(default = "default_target_lang")]
            target_lang: String,
            #[serde(default)]
            hotkey: String,
            #[serde(default)]
            aura_mode_enabled: bool,
            #[serde(default = "default_aura_guard_enabled")]
            aura_guard_enabled: bool,
            #[serde(default)]
            window_pinned: bool,
            #[serde(default)]
            provider: Provider,
            api_base_url: Option<String>,
            available_models: Option<Vec<String>>,
            settings_window_placement: Option<WindowPlacement>,
            pinned_translation_placement: Option<WindowPlacement>,
            setup_completed: Option<bool>,
            notifications_enabled: Option<bool>,
        }

        fn default_source_lang() -> String {
            "auto".to_string()
        }
        fn default_target_lang() -> String {
            "Chinese".to_string()
        }
        fn default_active_profile_id() -> String {
            "default".to_string()
        }
        fn default_aura_guard_enabled() -> bool {
            true
        }
        fn default_notifications_enabled() -> bool {
            true
        }

        let helper = Helper::deserialize(deserializer)?;
        let provider = helper.provider;
        let api_base_url = helper
            .api_base_url
            .map(|base_url| provider.canonical_base_url(&base_url).to_string())
            .unwrap_or_else(|| provider.default_base_url().to_string());
        let available_models = helper
            .available_models
            .unwrap_or_else(|| provider.default_models());
        let model = helper
            .model
            .unwrap_or_else(|| available_models.first().cloned().unwrap_or_default());
        let desktop = helper
            .desktop
            .unwrap_or_else(|| crate::desktop::Preferences::legacy(helper.aura_mode_enabled));
        if desktop.version != crate::desktop::Preferences::default().version {
            return Err(serde::de::Error::custom("不支持的桌面偏好版本"));
        }
        let api_key_storage = helper.api_key_storage.unwrap_or_else(|| {
            if helper.api_key.trim().is_empty() {
                ApiKeyStorage::System
            } else {
                ApiKeyStorage::LegacyPlaintext
            }
        });
        let hotkey = hotkey::normalize_persisted_hotkey(&helper.hotkey);
        let notifications_enabled = helper
            .notifications_enabled
            .unwrap_or_else(default_notifications_enabled);
        // An explicit flag always wins. When it is absent the installation predates M1, so
        // completion is inferred from observable setup progress. Getting this wrong in the safe
        // direction means never re-onboarding someone who already configured Aura.
        let setup_completed = helper.setup_completed.unwrap_or_else(|| {
            let configured_credential = provider == Provider::Ollama
                || api_key_storage == ApiKeyStorage::LegacyPlaintext
                || !helper.api_key.trim().is_empty();
            let ready_to_translate = !api_base_url.trim().is_empty()
                && !model.trim().is_empty()
                && configured_credential;
            ready_to_translate || helper.settings_window_placement.is_some()
        });

        let config = AppConfig {
            desktop,
            recipe: helper.recipe,
            api_key: helper.api_key,
            api_key_storage,
            active_profile_id: helper.active_profile_id,
            model,
            source_lang: helper.source_lang,
            target_lang: helper.target_lang,
            hotkey,
            aura_mode_enabled: helper.aura_mode_enabled,
            aura_guard_enabled: helper.aura_guard_enabled,
            window_pinned: helper.window_pinned,
            provider,
            api_base_url,
            available_models,
            settings_window_placement: helper.settings_window_placement,
            pinned_translation_placement: helper.pinned_translation_placement,
            setup_completed,
            notifications_enabled,
        };
        #[cfg(feature = "dsh")]
        if crate::scope::host_managed() {
            crate::host::validate(&config).map_err(serde::de::Error::custom)?;
        }
        Ok(config)
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let provider = Provider::default();
        #[cfg(feature = "dsh")]
        let provider = if crate::scope::host_managed() {
            Provider::Host
        } else {
            provider
        };
        let api_base_url = provider.default_base_url().to_string();
        let available_models = provider.default_models();
        Self {
            api_key: String::new(),
            api_key_storage: ApiKeyStorage::System,
            active_profile_id: "default".to_string(),
            model: available_models.first().cloned().unwrap_or_default(),
            source_lang: "auto".to_string(),
            target_lang: "Chinese".to_string(),
            desktop: crate::desktop::Preferences {
                local_only: crate::scope::host_managed(),
                ..Default::default()
            },
            recipe: Default::default(),
            hotkey: hotkey::default_hotkey().into(),
            aura_mode_enabled: false,
            aura_guard_enabled: true,
            window_pinned: false,
            provider,
            api_base_url,
            available_models,
            settings_window_placement: None,
            pinned_translation_placement: None,
            // A brand-new install has not been through onboarding yet.
            setup_completed: false,
            notifications_enabled: true,
        }
    }
}

impl AppConfig {
    pub fn clipboard_monitor_enabled(&self) -> bool {
        self.aura_mode_enabled && !self.desktop.paused()
    }

    /// Get the path to the config file in the user's config directory.
    pub(crate) fn config_path() -> PathBuf {
        settings_dir().join("config.json")
    }

    pub fn load_with_issues() -> (Self, Vec<String>) {
        Self::load_from_path(&Self::config_path())
    }

    fn load_from_path(path: &Path) -> (Self, Vec<String>) {
        match read_json(path) {
            Ok(Some(config)) => {
                #[cfg(windows)]
                let config = {
                    let mut current: Self = config;
                    crate::desktop::windows_apps::normalize(&mut current.desktop.rules);
                    current
                };
                (config, vec![])
            }
            Ok(None) => {
                let config = Self::default();
                let issues = config.save_to_path(path).err().into_iter().collect();
                (config, issues)
            }
            Err(error) => {
                // Never apply default retention or permit remote requests when
                // the user's actual privacy policy could not be recovered.
                (Self::recovery_defaults(), vec![error])
            }
        }
    }

    pub(crate) fn recovery_defaults() -> Self {
        Self {
            desktop: crate::desktop::Preferences {
                history: "none".into(),
                local_only: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to_path(&Self::config_path())
    }

    fn save_to_path(&self, path: &Path) -> Result<(), String> {
        // Never replace an unreadable or newer file with startup defaults.
        read_json::<Self>(path)?;
        write_json(path, &self.stored_value()?)
    }

    pub(crate) fn stored_value(&self) -> Result<serde_json::Value, String> {
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if self.api_key_storage == ApiKeyStorage::System {
            value.as_object_mut().unwrap().remove("api_key");
        }
        Ok(value)
    }
}

pub fn settings_dir() -> PathBuf {
    crate::scope::context().settings.clone()
}
pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    crate::scope::check(path)?;
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data).map(Some).map_err(|err| {
            // Serde errors may contain literal values from the input.
            format!(
                "{} 解析失败（第 {} 行，第 {} 列）",
                path.display(),
                err.line(),
                err.column()
            )
        }),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{} 读取失败：{}", path.display(), err)),
    }
}

fn replace_file(
    from: &Path,
    to: &Path,
    mut validate: impl FnMut() -> std::io::Result<()>,
) -> std::io::Result<()> {
    // A scanner can briefly hold the destination without FILE_SHARE_DELETE.
    // Recheck any recovery precondition after each delay. The file may have
    // changed while we were waiting for the scanner to release its handle.
    validate()?;
    #[cfg(windows)]
    for delay in [10, 20, 40, 80] {
        match fs::rename(from, to) {
            Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                validate()?;
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    write_json_checked(path, value, || Ok(()))
}

pub(crate) fn write_json_checked(
    path: &Path,
    value: &impl Serialize,
    validate: impl FnMut() -> std::io::Result<()>,
) -> Result<(), String> {
    write_atomic(
        path,
        |file| Ok(serde_json::to_writer_pretty(file, value)?),
        validate,
    )
}

#[cfg(feature = "legacy")]
pub fn write_backup(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic(path, |file| file.write_all(bytes), || Ok(()))
}
fn write_atomic(
    path: &Path,
    encode: impl FnOnce(&mut std::io::BufWriter<fs::File>) -> std::io::Result<()>,
    validate: impl FnMut() -> std::io::Result<()>,
) -> Result<(), String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    crate::scope::check(path)?;
    let tmp = path.with_extension(format!(
        "json.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let failure = |e: std::io::Error| format!("{} 保存失败：{}", path.display(), e);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failure)?;
    }
    // A competing writer must never truncate or remove another pending save.
    crate::scope::check(path)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(failure)?;
    let write = || -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(file);
        encode(&mut file)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        #[cfg(test)]
        crate::settings_commit_tests::before_replace(path)?;
        let mut validate = validate;
        replace_file(&tmp, path, || {
            crate::scope::check(path).map_err(std::io::Error::other)?;
            validate()
        })
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        failure(e)
    })
}

#[cfg(any(test, feature = "test-support"))]
pub struct TestDirectory(pub PathBuf);

#[cfg(any(test, feature = "test-support"))]
impl TestDirectory {
    pub fn new() -> Self {
        Self::at(settings_dir())
    }
    pub(crate) fn at(root: PathBuf) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = root.join(format!(
            "aura-settings-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn checked_replacement_revalidates_after_windows_sharing_violations() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        fs::write(&path, b"damaged").unwrap();
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let mut checks = 0;
        let result = write_json_checked(&path, &2, || {
            checks += 1;
            if fs::read(&path)? != b"damaged" {
                return Err(ErrorKind::InvalidData.into());
            }
            // Simulate an edit immediately after the first validation.
            // The open handle prevents that attempt from replacing the file.
            fs::write(&path, b"changed")?;
            Ok(())
        });
        drop(handle);
        assert!(result.is_err());
        assert_eq!(checks, 2);
        assert_eq!(fs::read(&path).unwrap(), b"changed");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn atomic_replace_waits_for_a_temporary_windows_file_lock() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        write_json(&path, &1).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(lock);
        });
        let result = write_json(&path, &2);
        release.join().unwrap();
        result.unwrap();
        assert_eq!(read_json::<i32>(&path).unwrap(), Some(2));
    }

    #[cfg(windows)]
    #[test]
    fn atomic_replace_preserves_original_and_cleans_temp_if_still_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TestDirectory::new();
        let path = dir.0.join("history.json");
        write_json(&path, &1).unwrap();
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        assert!(write_json(&path, &2).is_err());
        assert_eq!(read_json::<i32>(&path).unwrap(), Some(1));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn default_config_is_valid() {
        let c = AppConfig::default();
        assert_eq!(c.model, "deepseek-chat");
        assert!(c.hotkey.is_empty());
        assert_eq!(c.api_base_url, "https://api.deepseek.com");
        assert_eq!(c.api_key_storage, ApiKeyStorage::System);
        assert_eq!(c.active_profile_id, "default");
        assert!(!c.aura_mode_enabled);
        assert!(c.aura_guard_enabled);
        assert!(!c.window_pinned);
        assert!(!c.available_models.is_empty());
        assert!(c.settings_window_placement.is_none());
        assert!(c.pinned_translation_placement.is_none());
    }

    #[test]
    fn missing_new_fields_fall_back_to_defaults() {
        let legacy_json = r#"{
            "api_key": "sk-test",
            "model": "deepseek-v4-flash",
            "source_lang": "auto",
            "target_lang": "Chinese",
            "hotkey": "CmdOrCtrl+T"
        }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert_eq!(config.provider, Provider::DeepSeek);
        assert_eq!(config.api_key_storage, ApiKeyStorage::LegacyPlaintext);
        assert_eq!(config.active_profile_id, "default");
        assert_eq!(config.api_base_url, "https://api.deepseek.com");
        assert!(!config.aura_mode_enabled);
        assert!(config.aura_guard_enabled);
        assert!(!config.window_pinned);
        assert!(config.settings_window_placement.is_none());
        assert!(config.pinned_translation_placement.is_none());
        assert!(!config.available_models.is_empty());
        // M1 fields are absent from this pre-M1 file. The credential is present, so the user has
        // clearly set Aura up and must not be shown onboarding again.
        assert!(
            config.setup_completed,
            "an existing configured install must not be re-onboarded"
        );
        assert!(config.notifications_enabled);
    }

    #[test]
    fn default_config_has_not_completed_setup() {
        let config = AppConfig::default();
        assert!(!config.setup_completed);
        assert!(config.notifications_enabled);
    }

    #[test]
    fn bare_pre_m1_config_without_credential_or_placement_needs_setup() {
        let legacy_json = r#"{
            "api_key": "",
            "model": "deepseek-chat",
            "source_lang": "auto",
            "target_lang": "Chinese"
        }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert!(
            !config.setup_completed,
            "nothing indicates this install was ever configured"
        );
    }

    #[test]
    fn saved_settings_placement_implies_completed_setup_for_existing_installs() {
        let legacy_json = r#"{
            "api_key": "",
            "model": "deepseek-chat",
            "settings_window_placement": { "x": 10.0, "y": 20.0, "width": null, "height": null, "monitor": null }
        }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert!(
            config.setup_completed,
            "an install that already opened and positioned Settings has been set up"
        );
    }

    #[test]
    fn explicit_setup_flag_overrides_inference_in_both_directions() {
        // Opting in explicitly, even without a credential yet.
        let explicit_true = r#"{ "api_key": "", "setup_completed": true }"#;
        let config: AppConfig = serde_json::from_str(explicit_true).expect("should parse");
        assert!(config.setup_completed);

        // And opting out explicitly, even with a credential present.
        let explicit_false = r#"{ "api_key": "sk-test", "setup_completed": false }"#;
        let config: AppConfig = serde_json::from_str(explicit_false).expect("should parse");
        assert!(!config.setup_completed);
    }

    #[test]
    fn ollama_install_counts_as_configured_without_an_api_key() {
        let legacy_json = r#"{ "provider": "ollama", "model": "mistral", "api_key": "" }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert!(
            config.setup_completed,
            "Ollama needs no credential, so an existing local setup is already configured"
        );
    }

    #[test]
    fn existing_hotkey_is_preserved_on_load() {
        let legacy_json = r#"{
            "api_key": "",
            "model": "deepseek-chat",
            "source_lang": "auto",
            "target_lang": "Chinese",
            "hotkey": "CmdOrCtrl+T"
        }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert_eq!(config.hotkey, "CmdOrCtrl+T");
    }

    #[test]
    fn full_config_round_trips() {
        let original = AppConfig {
            desktop: Default::default(),
            recipe: Default::default(),
            api_key: "sk-abc".to_string(),
            api_key_storage: ApiKeyStorage::PlaintextFallback,
            active_profile_id: "focus-jp".to_string(),
            model: "mistral".to_string(),
            source_lang: "English".to_string(),
            target_lang: "Japanese".to_string(),
            hotkey: "Alt+Shift+T".to_string(),
            aura_mode_enabled: true,
            aura_guard_enabled: false,
            window_pinned: true,
            provider: Provider::Ollama,
            api_base_url: "http://localhost:11434/v1".to_string(),
            available_models: vec!["mistral".to_string(), "llama3".to_string()],
            settings_window_placement: Some(WindowPlacement {
                x: 120.0,
                y: 220.0,
                width: Some(430.0),
                height: Some(620.0),
                monitor: Some("Monitor 1".to_string()),
            }),
            pinned_translation_placement: Some(WindowPlacement {
                x: 640.0,
                y: 160.0,
                width: Some(360.0),
                height: Some(260.0),
                monitor: None,
            }),
            setup_completed: true,
            notifications_enabled: false,
        };
        let json = serde_json::to_string(&original).unwrap();
        let restored: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.provider, Provider::Ollama);
        assert_eq!(restored.api_key_storage, ApiKeyStorage::PlaintextFallback);
        assert_eq!(restored.active_profile_id, "focus-jp");
        assert!(restored.aura_mode_enabled);
        assert!(!restored.aura_guard_enabled);
        assert!(restored.window_pinned);
        assert!(restored.setup_completed);
        assert!(!restored.notifications_enabled);
        assert_eq!(restored.api_base_url, "http://localhost:11434/v1");
        assert_eq!(restored.available_models, vec!["mistral", "llama3"]);
        assert_eq!(
            restored.settings_window_placement.unwrap().width,
            Some(430.0)
        );
        assert_eq!(
            restored.pinned_translation_placement.unwrap().height,
            Some(260.0)
        );
    }

    #[test]
    fn provider_default_base_urls_are_correct() {
        assert_eq!(
            Provider::DeepSeek.default_base_url(),
            "https://api.deepseek.com"
        );
        assert_eq!(
            Provider::OpenRouter.default_base_url(),
            "https://openrouter.ai/api/v1"
        );
        assert_eq!(
            Provider::Ollama.default_base_url(),
            "http://localhost:11434/v1"
        );
    }

    #[test]
    fn persisted_stock_urls_load_with_the_same_identity_as_current_defaults() {
        for (provider, old_url) in [
            (Provider::Ollama, "http://localhost:11434/"),
            (Provider::OpenRouter, "https://openrouter.ai/api"),
        ] {
            let legacy: AppConfig = serde_json::from_value(serde_json::json!({
                "provider": provider,
                "api_base_url": old_url,
            }))
            .unwrap();
            let current: AppConfig = serde_json::from_value(serde_json::json!({
                "provider": provider,
            }))
            .unwrap();
            assert_eq!(legacy.api_base_url, provider.default_base_url());
            assert_eq!(
                crate::interaction::RequestIdentity::from_config("sample", &legacy),
                crate::interaction::RequestIdentity::from_config("sample", &current)
            );
        }
    }

    #[test]
    fn equivalent_preset_urls_use_one_version_for_discovery_and_translation() {
        for (provider, input) in [
            (Provider::Ollama, "http://LOCALHOST:11434"),
            (Provider::Ollama, "http://LocalHost:11434/v1/"),
            (Provider::OpenRouter, "https://openrouter.ai:443/api"),
            (Provider::OpenRouter, "https://OpenRouter.ai:443/api///"),
            (
                Provider::OpenRouter,
                "https://OPENROUTER.ai/api/v1/chat/completions/",
            ),
        ] {
            let base = provider.default_base_url();
            let saved: AppConfig = serde_json::from_value(serde_json::json!({
                "provider": provider, "api_base_url": input,
            }))
            .unwrap();
            assert_eq!(saved.api_base_url, base);
            assert_eq!(provider.canonical_base_url(input), base);
            assert_eq!(
                provider.chat_completions_url(input),
                format!("{base}/chat/completions")
            );
        }
        for (provider, input) in [
            (Provider::Compatible, "https://openrouter.ai:443/api"),
            (Provider::OpenRouter, "https://openrouter.ai:444/api"),
            (Provider::OpenRouter, "https://openrouter.ai:443/API"),
            (Provider::Ollama, "http://LOCALHOST:11434/proxy"),
        ] {
            assert_eq!(provider.canonical_base_url(input), input);
        }
    }

    #[test]
    fn stock_chat_completion_urls_accept_legacy_and_versioned_bases() {
        for (provider, legacy, expected) in [
            (
                Provider::Ollama,
                "http://localhost:11434/",
                "http://localhost:11434/v1/chat/completions",
            ),
            (
                Provider::OpenRouter,
                "https://openrouter.ai/api/",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                Provider::DeepSeek,
                "https://api.deepseek.com/",
                "https://api.deepseek.com/chat/completions",
            ),
        ] {
            assert_eq!(provider.chat_completions_url(legacy), expected);
            assert_eq!(
                provider.chat_completions_url(provider.default_base_url()),
                expected
            );
        }
    }

    #[test]
    fn preserves_custom_base_paths_and_loopback_hosts() {
        for (provider, input, expected_base) in [
            (
                Provider::Ollama,
                "http://localhost:11434/local-compat/",
                "http://localhost:11434/local-compat",
            ),
            (
                Provider::Ollama,
                "http://127.0.0.1:11434/",
                "http://127.0.0.1:11434",
            ),
            (
                Provider::OpenRouter,
                "https://openrouter.ai/api/custom/",
                "https://openrouter.ai/api/custom",
            ),
            (
                Provider::OpenRouter,
                "http://[::1]:8080/proxy/v2/",
                "http://[::1]:8080/proxy/v2",
            ),
        ] {
            let config: AppConfig = serde_json::from_value(serde_json::json!({
                "provider": provider,
                "api_base_url": input,
            }))
            .unwrap();
            assert_eq!(config.api_base_url, expected_base);
            assert_eq!(
                provider.chat_completions_url(input),
                format!("{expected_base}/chat/completions")
            );
        }
    }

    #[test]
    fn legacy_copy_setting_never_enables_selection_or_creates_a_shortcut() {
        for (enabled, mode) in [(false, "normal"), (true, "aura")] {
            let mut config: AppConfig = serde_json::from_value(serde_json::json!({
                "aura_mode_enabled": enabled
            }))
            .unwrap();
            assert_eq!(config.aura_mode_enabled, enabled);
            assert_eq!(config.desktop.mode, mode);
            assert_eq!(config.desktop.selection, "off");
            assert_eq!(config.desktop.version, 1);
            assert!(config.hotkey.is_empty());
            config.desktop.mode = if enabled { "normal" } else { "aura" }.into();
            config.desktop.history = "manual".into();
            let restored: AppConfig =
                serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
            assert_eq!(restored.desktop, config.desktop);
            assert_eq!(restored.aura_mode_enabled, enabled);
            assert!(restored.hotkey.is_empty());
        }
    }

    #[test]
    fn restart_keeps_copy_selection_and_presentation_independent() {
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        let (mut config, issues) = AppConfig::load_from_path(&path);
        assert!(issues.is_empty());
        assert!(config.hotkey.is_empty());
        assert!(!config.clipboard_monitor_enabled());
        assert_eq!(config.desktop.trigger("reader"), "off");
        config.desktop.face = "serif".into();
        config.desktop.font = 22;
        config.desktop.opacity = 81;
        config.desktop.theme = "dark".into();
        config.desktop.reduced = true;
        config.desktop.dictionary = true;
        config.desktop.hide_on_close = false;
        config.desktop.history = "none".into();
        config.desktop.keep = 20;
        config.desktop.days = 7;
        config.desktop.limit = 500;
        config.desktop.modifier = "Shift".into();
        config.desktop.delay = 550;
        config.notifications_enabled = false;
        config.aura_guard_enabled = false;

        for copy in [true, false] {
            for selection in ["instant", "icon", "modifier", "off"] {
                for mode in ["normal", "aura"] {
                    config.aura_mode_enabled = copy;
                    config.desktop.selection = selection.into();
                    config.desktop.mode = mode.into();
                    config.save_to_path(&path).unwrap();

                    let (saved, issues) = AppConfig::load_from_path(&path);
                    assert!(issues.is_empty());
                    assert_eq!(saved, config);
                    assert_eq!(saved.clipboard_monitor_enabled(), copy);
                    assert_eq!(saved.desktop.trigger("reader"), selection);
                    assert!(saved.hotkey.is_empty());
                }
            }
        }
    }

    #[test]
    fn compatible_urls_preserve_proxy_prefixes_and_mcp_authorization() {
        let base = "http://[::1]:1234/custom/v1";
        let full = format!("{base}/chat/completions");
        for input in [
            base.to_owned(),
            format!(" {full}/ "),
            format!("{full}/chat/completions"),
        ] {
            assert_eq!(Provider::Compatible.chat_completions_url(&input), full);
            let c: AppConfig = serde_json::from_value(serde_json::json!({
                "provider":"compatible", "api_base_url":input
            }))
            .unwrap();
            assert_eq!(c.api_base_url, base);
            assert!(c.model.is_empty());
        }
        for endpoint in ["stdio:/opt/chat/completions", "https://example.test/mcp/"] {
            assert_eq!(Provider::Mcp.canonical_base_url(endpoint), endpoint);
        }
    }

    #[test]
    fn disk_round_trip_preserves_settings_and_only_explicit_plaintext() {
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        let (mut config, issues) = AppConfig::load_from_path(&path);
        assert!(issues.is_empty());
        assert_eq!(config.desktop, crate::desktop::Preferences::default());
        config.api_key = "synthetic-key".into();
        config.desktop.selection = "icon".into();
        config.desktop.local_only = true;
        config.desktop.rules.insert(
            "sample".into(),
            crate::desktop::Rule {
                enabled: Some(false),
                profile: "p2".into(),
                ..Default::default()
            },
        );
        config.recipe.args = vec!["--test".into()];
        config.recipe.terms = "test".into();
        config.recipe.timeout = 42;
        config.model.clear();
        for storage in [
            ApiKeyStorage::System,
            ApiKeyStorage::PlaintextFallback,
            ApiKeyStorage::LegacyPlaintext,
        ] {
            config.api_key_storage = storage;
            config.save_to_path(&path).unwrap();
            let file = fs::read_to_string(&path).unwrap();
            let (restored, issues) = AppConfig::load_from_path(&path);
            assert!(issues.is_empty());
            let mut expected = config.clone();
            if config.api_key_storage == ApiKeyStorage::System {
                assert!(!file.contains("synthetic-key"));
                assert!(!file.contains("\"api_key\""));
                expected.api_key.clear();
            }
            assert_eq!(
                serde_json::to_value(restored).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
    }

    #[test]
    fn failed_serialization_keeps_previous_file_and_removes_partial_write() {
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        AppConfig::default().save_to_path(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let invalid = std::collections::BTreeMap::from([((1, 2), "synthetic")]);
        assert!(write_json(&path, &invalid).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn unreadable_or_newer_settings_are_not_replaced_with_defaults() {
        let dir = TestDirectory::new();
        let path = dir.0.join("config.json");
        for data in [
            r#"{"provider":"private-value"}"#,
            r#"{"desktop":{"version":99}}"#,
        ] {
            fs::write(&path, data).unwrap();
            let (fallback, issues) = AppConfig::load_from_path(&path);
            assert_eq!(issues.len(), 1);
            assert!(!issues[0].contains("private-value"));
            assert!(fallback.desktop.local_only);
            assert_eq!(fallback.desktop.history, "none");
            assert!(fallback.save_to_path(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), data);
        }
    }
}
