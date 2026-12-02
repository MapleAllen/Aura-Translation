use crate::hotkey;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Supported translation provider identifiers.
/// Each variant maps to a predefined API base URL and auth scheme.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    DeepSeek,
    OpenRouter,
    Ollama,
}

impl Provider {
    /// Returns the default API base URL for this provider.
    pub fn default_base_url(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "https://api.deepseek.com",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Ollama => "http://localhost:11434/v1",
        }
    }

    /// Upgrade only the built-in bases shipped before they included the API version.
    pub fn canonical_base_url<'a>(&self, base_url: &'a str) -> &'a str {
        let base_url = base_url.trim().trim_end_matches('/');
        match (self, base_url) {
            (Self::OpenRouter, "https://openrouter.ai/api")
            | (Self::Ollama, "http://localhost:11434") => self.default_base_url(),
            _ => base_url,
        }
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
            Provider::Ollama => vec![
                "mistral".to_string(),
                "llama3".to_string(),
                "qwen2.5".to_string(),
            ],
        }
    }

    pub fn requires_api_key(&self) -> bool {
        !matches!(self, Provider::Ollama)
    }

    /// Returns a stable lowercase identifier for diagnostics and request identity.
    /// Matches the persisted `serde` representation so identity comparisons stay readable.
    pub fn as_str(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "deepseek",
            Provider::OpenRouter => "openrouter",
            Provider::Ollama => "ollama",
        }
    }

    pub fn secret_account_name(&self) -> &'static str {
        match self {
            Provider::DeepSeek => "provider:deepseek",
            Provider::OpenRouter => "provider:openrouter",
            Provider::Ollama => "provider:ollama",
        }
    }

    pub fn profile_secret_account_name(&self, profile_id: &str) -> String {
        format!("profile:{}:{}", profile_id, self.secret_account_name())
    }
}

impl Default for Provider {
    fn default() -> Self {
        Provider::DeepSeek
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyStorage {
    System,
    PlaintextFallback,
    LegacyPlaintext,
}

impl Default for ApiKeyStorage {
    fn default() -> Self {
        ApiKeyStorage::System
    }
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
#[derive(Debug, Clone, Serialize)]
pub struct AppConfig {
    pub api_key: String,
    pub api_key_storage: ApiKeyStorage,
    pub active_profile_id: String,
    pub model: String,
    pub source_lang: String,
    pub target_lang: String,
    pub hotkey: String,
    /// Whether clipboard changes should trigger translation automatically on Windows.
    pub aura_mode_enabled: bool,
    /// Whether Aura mode should skip clipboard text that looks like credentials.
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
            #[serde(default)]
            api_key: String,
            api_key_storage: Option<ApiKeyStorage>,
            #[serde(default = "default_active_profile_id")]
            active_profile_id: String,
            #[serde(default)]
            model: String,
            #[serde(default = "default_source_lang")]
            source_lang: String,
            #[serde(default = "default_target_lang")]
            target_lang: String,
            #[serde(default = "default_hotkey")]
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
        fn default_hotkey() -> String {
            hotkey::default_hotkey().to_string()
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
        let model = if helper.model.is_empty() {
            available_models
                .first()
                .cloned()
                .unwrap_or_else(|| "deepseek-chat".to_string())
        } else {
            helper.model
        };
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

        Ok(AppConfig {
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
        })
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let provider = Provider::default();
        let api_base_url = provider.default_base_url().to_string();
        let available_models = provider.default_models();
        Self {
            api_key: String::new(),
            api_key_storage: ApiKeyStorage::System,
            active_profile_id: "default".to_string(),
            model: "deepseek-chat".to_string(),
            source_lang: "auto".to_string(),
            target_lang: "Chinese".to_string(),
            hotkey: hotkey::default_hotkey().to_string(),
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
    /// Get the path to the config file in the user's config directory.
    fn config_path() -> PathBuf {
        let config_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("aura-translation");
        fs::create_dir_all(&config_dir).ok();
        config_dir.join("config.json")
    }

    /// Load config from disk, or return defaults if not found.
    /// Returns startup issues for later structured surfacing.
    pub fn load_with_issues() -> (Self, Vec<String>) {
        let path = Self::config_path();
        let mut issues = Vec::new();
        if path.exists() {
            match fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str(&content) {
                    Ok(config) => (config, issues),
                    Err(e) => {
                        issues.push(format!(
                            "配置文件 {} 解析失败：{}。Aura 已回退到默认配置。",
                            path.display(),
                            e
                        ));
                        (Self::default(), issues)
                    }
                },
                Err(e) => {
                    issues.push(format!(
                        "配置文件 {} 读取失败：{}。Aura 已回退到默认配置。",
                        path.display(),
                        e
                    ));
                    (Self::default(), issues)
                }
            }
        } else {
            let config = Self::default();
            config.save().ok();
            (config, issues)
        }
    }

    /// Save config to disk atomically via write-then-rename.
    pub fn save(&self) -> Result<(), String> {
        #[derive(Serialize)]
        struct PersistedConfig<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            api_key: Option<&'a str>,
            api_key_storage: ApiKeyStorage,
            active_profile_id: &'a str,
            model: &'a str,
            source_lang: &'a str,
            target_lang: &'a str,
            hotkey: &'a str,
            aura_mode_enabled: bool,
            aura_guard_enabled: bool,
            window_pinned: bool,
            provider: &'a Provider,
            api_base_url: &'a str,
            available_models: &'a [String],
            settings_window_placement: &'a Option<WindowPlacement>,
            pinned_translation_placement: &'a Option<WindowPlacement>,
            setup_completed: bool,
            notifications_enabled: bool,
        }

        let persisted = PersistedConfig {
            api_key: if matches!(
                self.api_key_storage,
                ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext
            ) {
                Some(self.api_key.as_str())
            } else {
                None
            },
            api_key_storage: self.api_key_storage.clone(),
            active_profile_id: &self.active_profile_id,
            model: &self.model,
            source_lang: &self.source_lang,
            target_lang: &self.target_lang,
            hotkey: &self.hotkey,
            aura_mode_enabled: self.aura_mode_enabled,
            aura_guard_enabled: self.aura_guard_enabled,
            window_pinned: self.window_pinned,
            provider: &self.provider,
            api_base_url: &self.api_base_url,
            available_models: &self.available_models,
            settings_window_placement: &self.settings_window_placement,
            pinned_translation_placement: &self.pinned_translation_placement,
            setup_completed: self.setup_completed,
            notifications_enabled: self.notifications_enabled,
        };

        let path = Self::config_path();
        let content = serde_json::to_string_pretty(&persisted).map_err(|e| e.to_string())?;
        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, content).map_err(|e| e.to_string())?;
        fs::rename(&tmp_path, &path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let c = AppConfig::default();
        assert_eq!(c.model, "deepseek-chat");
        assert_eq!(c.hotkey, hotkey::default_hotkey());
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

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_legacy_default_hotkey_is_migrated_on_load() {
        let legacy_json = r#"{
            "api_key": "",
            "model": "deepseek-chat",
            "source_lang": "auto",
            "target_lang": "Chinese",
            "hotkey": "CmdOrCtrl+T"
        }"#;
        let config: AppConfig = serde_json::from_str(legacy_json).expect("should parse");
        assert_eq!(config.hotkey, hotkey::default_hotkey());
    }

    #[test]
    fn full_config_round_trips() {
        let original = AppConfig {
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
    fn system_storage_save_omits_plaintext_api_key() {
        let config = AppConfig {
            api_key: "sk-test".to_string(),
            api_key_storage: ApiKeyStorage::System,
            ..AppConfig::default()
        };

        let json = serde_json::to_string(&config).expect("config should serialize for frontend");
        assert!(json.contains("\"api_key\""));

        #[derive(Serialize)]
        struct Persisted<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            api_key: Option<&'a str>,
            api_key_storage: ApiKeyStorage,
        }

        let persisted = Persisted {
            api_key: if matches!(
                config.api_key_storage,
                ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext
            ) {
                Some(config.api_key.as_str())
            } else {
                None
            },
            api_key_storage: config.api_key_storage.clone(),
        };
        let persisted_json =
            serde_json::to_string(&persisted).expect("persisted config serializes");
        assert!(!persisted_json.contains("sk-test"));
    }

    #[test]
    fn plaintext_fallback_save_keeps_api_key() {
        let config = AppConfig {
            api_key: "sk-test".to_string(),
            api_key_storage: ApiKeyStorage::PlaintextFallback,
            ..AppConfig::default()
        };

        #[derive(Serialize)]
        struct Persisted<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            api_key: Option<&'a str>,
            api_key_storage: ApiKeyStorage,
        }

        let persisted = Persisted {
            api_key: if matches!(
                config.api_key_storage,
                ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext
            ) {
                Some(config.api_key.as_str())
            } else {
                None
            },
            api_key_storage: config.api_key_storage.clone(),
        };
        let persisted_json =
            serde_json::to_string(&persisted).expect("persisted config serializes");
        assert!(persisted_json.contains("sk-test"));
        assert!(persisted_json.contains("plaintext_fallback"));
    }
}
