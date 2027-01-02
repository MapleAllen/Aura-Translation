use crate::config::{read_json, write_json};
use crate::config::{ApiKeyStorage, AppConfig, Provider};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_PROFILE_ID: &str = "default";
pub(crate) const FILE: &str = "profiles.json";
const DEFAULT_PROFILE_NAME: &str = "Default";

pub(crate) fn deserialize_profile_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    if id.trim().is_empty() || id.contains('\0') {
        return Err(serde::de::Error::custom("无效的翻译方案标识"));
    }
    Ok(id)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationProfile {
    #[serde(default)]
    pub recipe: crate::desktop::Recipe,
    #[serde(deserialize_with = "deserialize_profile_id")]
    pub id: String,
    pub name: String,
    pub api_key: String,
    pub api_key_storage: ApiKeyStorage,
    pub model: String,
    pub source_lang: String,
    pub target_lang: String,
    pub provider: Provider,
    pub api_base_url: String,
    pub available_models: Vec<String>,
}

impl TranslationProfile {
    pub fn from_config(id: impl Into<String>, name: impl Into<String>, config: &AppConfig) -> Self {
        let api_key = if matches!(
            config.api_key_storage,
            ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext
        ) {
            config.api_key.clone()
        } else {
            String::new()
        };

        Self {
            recipe: config.recipe.clone(),
            id: id.into(),
            name: name.into(),
            api_key,
            api_key_storage: config.api_key_storage.clone(),
            model: config.model.clone(),
            source_lang: config.source_lang.clone(),
            target_lang: config.target_lang.clone(),
            provider: config.provider.clone(),
            api_base_url: config
                .provider
                .canonical_base_url(&config.api_base_url)
                .to_string(),
            available_models: config.available_models.clone(),
        }
    }

    pub fn apply_to_config(&self, config: &mut AppConfig) {
        config.recipe = self.recipe.clone();
        config.api_key = self.api_key.clone();
        config.api_key_storage = self.api_key_storage.clone();
        config.model = self.model.clone();
        config.source_lang = self.source_lang.clone();
        config.target_lang = self.target_lang.clone();
        config.provider = self.provider.clone();
        config.api_base_url = self
            .provider
            .canonical_base_url(&self.api_base_url)
            .to_string();
        config.available_models = self.available_models.clone();
        config.active_profile_id = self.id.clone();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationProfilesStore {
    pub active_profile_id: String,
    #[serde(deserialize_with = "unique_profiles")]
    pub profiles: Vec<TranslationProfile>,
}

fn unique_profiles<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<TranslationProfile>, D::Error> {
    let profiles = Vec::<TranslationProfile>::deserialize(deserializer)?;
    // Generated IDs are ASCII. A case-only alias must never share a Windows
    // credential target with another profile or be deleted along with it.
    let mut ids = std::collections::HashSet::with_capacity(profiles.len());
    if profiles.iter().any(|p| !ids.insert(p.id.to_lowercase())) {
        return Err(serde::de::Error::custom("翻译方案标识重复"));
    }
    Ok(profiles)
}

impl Default for TranslationProfilesStore {
    fn default() -> Self {
        Self {
            active_profile_id: DEFAULT_PROFILE_ID.to_string(),
            profiles: Vec::new(),
        }
    }
}

impl TranslationProfilesStore {
    pub fn load_with_issues() -> (Self, Vec<String>) {
        Self::load_from_path(&profiles_path())
    }

    fn load_from_path(path: &Path) -> (Self, Vec<String>) {
        match read_json::<Self>(path) {
            Ok(Some(mut store)) => {
                for profile in &mut store.profiles {
                    profile.api_base_url = profile
                        .provider
                        .canonical_base_url(&profile.api_base_url)
                        .into();
                    if profile.api_key_storage == ApiKeyStorage::System {
                        profile.api_key.clear();
                    }
                }
                (store, vec![])
            }
            Ok(None) => (Self::default(), vec![]),
            Err(error) => (Self::default(), vec![error]),
        }
    }

    pub fn snapshot(&self) -> Self {
        self.clone()
    }

    pub fn for_editor(mut self) -> Self {
        for profile in &mut self.profiles {
            profile.api_key.clear();
        }
        self
    }

    pub fn find(&self, profile_id: &str) -> Option<TranslationProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .cloned()
    }

    pub(crate) fn seeded(config: &AppConfig) -> Self {
        let profile = TranslationProfile::from_config(
            config.active_profile_id.clone(),
            DEFAULT_PROFILE_NAME,
            config,
        );
        Self {
            active_profile_id: profile.id.clone(),
            profiles: vec![profile],
        }
    }

    pub fn ensure_seeded_from_config(&mut self, config: &mut AppConfig) -> Result<(), String> {
        if self.profiles.is_empty() {
            let seeded = Self::seeded(config);
            seeded.save()?;
            *self = seeded;
            return Ok(());
        }

        if !self
            .profiles
            .iter()
            .any(|profile| profile.id == self.active_profile_id)
        {
            self.active_profile_id = self
                .profiles
                .first()
                .map(|profile| profile.id.clone())
                .unwrap_or_else(|| DEFAULT_PROFILE_ID.to_string());
        }

        if let Some(profile) = self
            .profiles
            .iter()
            .find(|profile| profile.id == self.active_profile_id)
            .cloned()
        {
            profile.apply_to_config(config);
        }

        Ok(())
    }

    pub fn sync_active_profile_from_config(&mut self, config: &AppConfig) -> Result<(), String> {
        let active_id = config.active_profile_id.clone();
        if let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == active_id)
        {
            *profile = TranslationProfile::from_config(&active_id, &profile.name, config);
        } else {
            self.profiles.push(TranslationProfile::from_config(
                &active_id,
                DEFAULT_PROFILE_NAME,
                config,
            ));
        }
        self.active_profile_id = active_id;
        self.save()
    }

    /// Stage a new active profile for the configuration commit.
    pub fn create_and_activate(
        &mut self,
        name: &str,
        draft: &AppConfig,
        config: &mut AppConfig,
    ) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("Profile names cannot be empty.".to_string());
        }
        crate::desktop::validate_profile_languages(draft)?;
        let profile_id = next_profile_id();
        let profile = TranslationProfile::from_config(&profile_id, name, draft);
        profile.apply_to_config(config);
        // The staged profile omits system credentials. Persist the draft key for its new ID.
        config.api_key.clone_from(&draft.api_key);
        self.active_profile_id = profile_id;
        self.profiles.insert(0, profile);
        Ok(())
    }

    pub fn rename(&mut self, profile_id: &str, name: &str) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("Profile names cannot be empty.".to_string());
        }
        let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == profile_id)
        else {
            return Err(format!("Profile '{}' was not found.", profile_id));
        };
        profile.name = name.to_string();
        self.save()
    }

    /// Stage a deletion and update the candidate config if its active profile was removed.
    pub fn delete(&mut self, profile_id: &str, config: &mut AppConfig) -> Result<(), String> {
        if self.profiles.len() <= 1 {
            return Err("Aura must keep at least one translation profile.".to_string());
        }

        if !self.profiles.iter().any(|profile| profile.id == profile_id) {
            return Err("未找到翻译方案".into());
        }
        if config
            .desktop
            .rules
            .values()
            .any(|rule| rule.profile == profile_id)
        {
            return Err("请先更换应用绑定的翻译方案".into());
        }
        self.profiles.retain(|profile| profile.id != profile_id);
        if self.active_profile_id == profile_id {
            let next_profile =
                self.profiles.first().cloned().ok_or_else(|| {
                    "Aura must keep at least one translation profile.".to_string()
                })?;
            self.active_profile_id = next_profile.id.clone();
            next_profile.apply_to_config(config);
        }

        Ok(())
    }
}

pub(crate) fn profiles_path() -> PathBuf {
    crate::config::settings_dir().join(FILE)
}

pub fn next_profile_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!("profile-{}-{}", timestamp, sequence)
}

impl TranslationProfilesStore {
    /// Replace the reviewed service of one existing, inactive profile. Never
    /// stage the active credential or write config.json (including setup and
    /// global proxy settings). Roll the selected key back if publication fails.
    #[cfg(feature = "standalone")]
    pub fn persist_inactive_service(
        &mut self,
        old: &AppConfig,
        draft: &mut AppConfig,
        expected: crate::scope::SettingsVersion,
    ) -> Result<Option<&'static str>, String> {
        use crate::{config::write_json_checked, secrets};
        const CHANGED: &str = "记录或配置已变更，请取消后重试。";
        let id = &old.active_profile_id;
        if crate::scope::host_managed()
            || id == &self.active_profile_id
            || id != &draft.active_profile_id
            || old.desktop != draft.desktop
            || !expected.initialized()
            || !expected.current()
        {
            return Err(CHANGED.into());
        }
        let index = self
            .profiles
            .iter()
            .position(|p| &p.id == id)
            .ok_or(CHANGED)?;
        let name = &self.profiles[index].name;
        if self.profiles[index] != TranslationProfile::from_config(id, name, old) {
            return Err(CHANGED.into());
        }
        let mut next = self.snapshot();
        let changes = secrets::PendingKeys::stage(draft, Some(old), std::iter::empty())?;
        next.profiles[index] = TranslationProfile::from_config(id, name, draft);
        let saved = write_json_checked(&profiles_path(), &next, || {
            // Recheck after each Windows sharing delay. Do not recreate a
            // missing store or overwrite an edit with the same byte length.
            let (current, issues) = Self::load_with_issues();
            if !issues.is_empty() || current != *self || !expected.current() {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            Ok(())
        });
        if let Err(error) = saved {
            changes.rollback(true)?;
            return Err(error);
        }
        *self = next;
        secrets::remove_replaced_system_key(draft, old);
        Ok(changes.commit())
    }

    fn save(&self) -> Result<(), String> {
        self.save_to_path(&profiles_path())
    }

    fn save_to_path(&self, path: &Path) -> Result<(), String> {
        read_json::<Self>(path)?;
        write_json(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> AppConfig {
        AppConfig::default()
    }

    #[test]
    fn seeds_default_profile_from_config() {
        let mut store = TranslationProfilesStore::default();
        let mut config = config();

        store
            .ensure_seeded_from_config(&mut config)
            .expect("seed should succeed");

        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.profiles[0].name, "Default");
        assert_eq!(store.active_profile_id, config.active_profile_id);
    }

    #[test]
    fn language_pair_conflict_cannot_create_a_profile() {
        let mut store = TranslationProfilesStore::default();
        let mut active = config();
        let mut draft = active.clone();
        draft.source_lang.clone_from(&draft.target_lang);
        let result = store.create_and_activate("Conflict", &draft, &mut active);
        assert!(result.is_err(), "invalid profile was accepted: {result:?}");
        assert!(store.profiles.is_empty());
        assert_eq!(active, config());
    }

    #[test]
    fn creates_and_activates_profile_fields_without_changing_global_settings() {
        let mut store = TranslationProfilesStore::default();
        let mut active = config();
        store.ensure_seeded_from_config(&mut active).unwrap();

        let committed = active.clone();
        let mut draft = committed.clone();
        draft.target_lang = "Japanese".to_owned();
        draft.model = "example-model".to_owned();
        draft.api_key = "synthetic-profile-key".to_owned();
        draft.desktop.local_only = true;
        draft.desktop.history = "none".into();
        draft.desktop.default_on = false;
        draft.desktop.paused_until = 9999999999;
        draft.desktop.selection = "instant".into();
        draft.recipe.prompt = "test".into();
        draft.hotkey = "CmdOrCtrl+Y".to_owned();
        draft.aura_mode_enabled = !committed.aura_mode_enabled;
        draft.aura_guard_enabled = !committed.aura_guard_enabled;
        draft.window_pinned = !committed.window_pinned;
        draft.notifications_enabled = !committed.notifications_enabled;
        store
            .create_and_activate("Japanese", &draft, &mut active)
            .expect("create should succeed");

        assert_eq!(store.profiles.len(), 2);
        assert_eq!(store.active_profile_id, active.active_profile_id);
        assert_eq!(store.profiles[0].name, "Japanese");
        assert_eq!(store.profiles[0].target_lang, draft.target_lang);
        assert_eq!(store.profiles[0].model, draft.model);
        assert_eq!(active.api_key, draft.api_key);
        assert!(store.profiles[0].api_key.is_empty());
        assert_eq!(active.desktop, committed.desktop);
        assert_eq!(active.recipe, draft.recipe);
        assert_eq!(active.hotkey, committed.hotkey);
        assert_eq!(active.aura_mode_enabled, committed.aura_mode_enabled);
        assert_eq!(active.aura_guard_enabled, committed.aura_guard_enabled);
        assert_eq!(active.window_pinned, committed.window_pinned);
        assert_eq!(
            active.notifications_enabled,
            committed.notifications_enabled
        );
        assert_eq!(store.profiles[1].target_lang, committed.target_lang);
    }

    #[test]
    fn restored_and_app_bound_profiles_cannot_change_trigger_permissions() {
        let dir = crate::config::TestDirectory::new();
        let path = dir.0.join("profiles.json");
        let mut active = config();
        active.desktop.selection = "instant".into();
        active.desktop.mode = "normal".into();
        active.desktop.rules.insert(
            "reader".into(),
            crate::desktop::Rule {
                enabled: Some(true),
                trigger: "icon".into(),
                profile: DEFAULT_PROFILE_ID.into(),
                ..Default::default()
            },
        );
        let mut store = TranslationProfilesStore::default();
        store.ensure_seeded_from_config(&mut active).unwrap();
        let mut draft = config();
        draft.aura_mode_enabled = true;
        draft.model = "second-model".into();
        store
            .create_and_activate("Second", &draft, &mut active)
            .unwrap();
        store.save_to_path(&path).unwrap();

        let (mut restored, issues) = TranslationProfilesStore::load_from_path(&path);
        assert!(issues.is_empty());
        let preferences = active.desktop.clone();
        for copy in [false, true] {
            active.aura_mode_enabled = copy;
            restored.ensure_seeded_from_config(&mut active).unwrap();
            assert_eq!(active.model, "second-model");
            assert_eq!(active.desktop, preferences);
            assert_eq!(active.clipboard_monitor_enabled(), copy);
            let bound = restored
                .find(&active.desktop.rules["reader"].profile)
                .unwrap();
            bound.apply_to_config(&mut active);
            assert_eq!(active.active_profile_id, DEFAULT_PROFILE_ID);
            assert_eq!(active.desktop.trigger("reader"), "icon");
            assert_eq!(active.desktop.trigger("other"), "instant");
            assert_eq!(active.desktop, preferences);
            assert_eq!(active.clipboard_monitor_enabled(), copy);
            assert!(active.hotkey.is_empty());
        }
    }

    #[test]
    fn legacy_profiles_activate_with_a_canonical_base_url() {
        let mut config = config();
        let mut profile = TranslationProfile::from_config("old", "Saved Ollama", &config);
        profile.provider = Provider::Ollama;
        profile.api_base_url = "http://localhost:11434/".into();
        let persisted = serde_json::to_value(&profile).unwrap();

        let mut store = TranslationProfilesStore {
            active_profile_id: profile.id.clone(),
            profiles: vec![serde_json::from_value(persisted).unwrap()],
        };
        store.ensure_seeded_from_config(&mut config).unwrap();
        assert_eq!(config.api_base_url, "http://localhost:11434/v1");

        store.profiles[0].api_base_url = "http://localhost:11434/proxy/v2".into();
        store.ensure_seeded_from_config(&mut config).unwrap();
        assert_eq!(config.api_base_url, "http://localhost:11434/proxy/v2");
    }

    #[test]
    fn deleting_active_profile_falls_back_to_remaining_profile() {
        let mut store = TranslationProfilesStore::default();
        let mut config = config();
        store.ensure_seeded_from_config(&mut config).unwrap();

        let mut draft = config.clone();
        draft.target_lang = "Japanese".to_string();
        store
            .create_and_activate("Japanese", &draft, &mut config)
            .unwrap();
        let active_profile_id = store.active_profile_id.clone();

        store
            .delete(&active_profile_id, &mut config)
            .expect("delete should succeed");

        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.active_profile_id, DEFAULT_PROFILE_ID);
        assert_eq!(config.target_lang, "Chinese");
    }

    #[test]
    fn bound_profiles_keep_their_identity_and_cannot_be_silently_removed() {
        let mut store = TranslationProfilesStore::default();
        let mut config = config();
        store.ensure_seeded_from_config(&mut config).unwrap();
        config.desktop.rules.insert(
            "editor".into(),
            crate::desktop::Rule {
                enabled: Some(false),
                profile: DEFAULT_PROFILE_ID.into(),
                ..Default::default()
            },
        );
        let prefs = config.desktop.clone();
        store.rename(DEFAULT_PROFILE_ID, "Renamed").unwrap();
        store
            .create_and_activate("Second", &config.clone(), &mut config)
            .unwrap();
        let before = store.clone();
        assert!(store.delete(DEFAULT_PROFILE_ID, &mut config).is_err());
        assert_eq!(store, before);
        store
            .find(DEFAULT_PROFILE_ID)
            .unwrap()
            .apply_to_config(&mut config);
        assert_eq!(config.desktop, prefs);
        assert_eq!(config.active_profile_id, DEFAULT_PROFILE_ID);
    }

    #[test]
    fn profile_file_round_trips_recipe_and_protects_corrupt_input() {
        let dir = crate::config::TestDirectory::new();
        let path = dir.0.join("profiles.json");
        let mut store = TranslationProfilesStore::default();
        let mut c = config();
        c.api_key = "synthetic-key".into();
        c.recipe.prompt = "test prompt".into();
        c.recipe.second = "English".into();
        store.ensure_seeded_from_config(&mut c).unwrap();
        store.save_to_path(&path).unwrap();
        let (restored, issues) = TranslationProfilesStore::load_from_path(&path);
        assert!(issues.is_empty());
        assert_eq!(restored, store);
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("synthetic-key"));
        std::fs::write(&path, "{").unwrap();
        assert!(!TranslationProfilesStore::load_from_path(&path).1.is_empty());
        assert!(store.save_to_path(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }
}
