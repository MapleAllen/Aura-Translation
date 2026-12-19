use super::{config, persist_profile_config, profiles::TranslationProfilesStore, secrets};
use super::{AppConfig, ConfigState, ProfilesState, Provider};
use std::cell::Cell;
use std::path::Path;

thread_local! {
    static FAIL_REPLACE: Cell<Option<&'static str>> = const { Cell::new(None) };
    static FAIL_RESTORE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn fail_next_replace(file: &'static str) {
    FAIL_REPLACE.set(Some(file));
}

pub(super) fn before_replace(path: &Path) -> std::io::Result<()> {
    if FAIL_REPLACE.get().is_some_and(|name| path.ends_with(name)) {
        FAIL_REPLACE.set(None);
        secrets::FAIL_KEY_WRITE.set(FAIL_RESTORE.replace(false));
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

const A: &str = "http://127.0.0.1:8111/v1";
const B: &str = "http://127.0.0.1:8222/v1";
const FIRST: &str = "synthetic-first";
const SECOND: &str = "synthetic-second";

#[derive(Default)]
struct Settings {
    state: ConfigState,
    profiles: ProfilesState,
    revision: u64,
}

impl Settings {
    fn save(&mut self, address: &str, key: &str) -> Result<(), String> {
        self.save_with_storage(address, key, config::ApiKeyStorage::System)
    }

    fn save_with_storage(
        &mut self,
        address: &str,
        key: &str,
        storage: config::ApiKeyStorage,
    ) -> Result<(), String> {
        let old = self.state.read().unwrap().clone();
        let mut draft = AppConfig {
            provider: Provider::Compatible,
            api_base_url: address.into(),
            api_key: key.into(),
            api_key_storage: storage,
            model: "demo".into(),
            ..old.clone()
        };
        persist_profile_config(
            &self.state,
            &self.profiles,
            Some(&old),
            &mut draft,
            &mut self.revision,
            None,
        )
        .map(|warning| assert!(warning.is_none()))
    }
}

fn restart(address: &str, key: &str) {
    let (mut config, issues) = AppConfig::load_with_issues();
    assert!(issues.is_empty());
    assert_eq!(config.api_base_url, address);
    let (mut profiles, issues) = TranslationProfilesStore::load_with_issues();
    assert!(issues.is_empty());
    assert_eq!(profiles.active_profile_id, config.active_profile_id);
    assert_eq!(profiles.profiles.len(), 1);
    profiles.ensure_seeded_from_config(&mut config).unwrap();
    assert_eq!(config.api_base_url, address);
    secrets::hydrate_api_key(&mut config).unwrap();
    assert!(config.api_key == key, "restarted with the wrong credential");
    for name in ["config.json", "profiles.json"] {
        let data = std::fs::read_to_string(config::settings_dir().join(name)).unwrap();
        assert!(!data.contains(FIRST) && !data.contains(SECOND));
    }
}

fn failed_save(file: &'static str, key: &str) {
    let mut settings = Settings::default();
    settings.save(A, FIRST).unwrap();
    restart(A, FIRST);
    FAIL_REPLACE.set(Some(file));
    let error = settings.save(B, key).unwrap_err();
    assert!(error.contains(file));
    assert!(!error.contains(FIRST) && !error.contains(SECOND));
    assert_eq!(settings.revision, 1);
    assert_eq!(settings.state.read().unwrap().api_base_url, A);
    assert_eq!(
        settings.profiles.read().unwrap().profiles[0].api_base_url,
        A
    );
    restart(A, FIRST);
    settings.save(B, SECOND).unwrap();
    restart(B, SECOND);
}

#[test]
fn config_failure_keeps_previous_credential() {
    failed_save("config.json", SECOND);
}

#[test]
fn profile_failure_keeps_previous_credential() {
    failed_save("profiles.json", SECOND);
}

#[test]
fn failed_clear_keeps_previous_credential() {
    failed_save("profiles.json", "");
}

impl Settings {
    fn with_two_profiles() -> (Self, String) {
        let mut settings = Self::default();
        settings.save(A, FIRST).unwrap();
        let old = settings.state.read().unwrap().clone();
        let mut next = old.clone();
        let mut profiles = settings.profiles.read().unwrap().snapshot();
        let draft = AppConfig {
            api_base_url: B.into(),
            api_key: SECOND.into(),
            ..old.clone()
        };
        profiles
            .create_and_activate("second", &draft, &mut next)
            .unwrap();
        persist_profile_config(
            &settings.state,
            &settings.profiles,
            Some(&old),
            &mut next,
            &mut settings.revision,
            Some(profiles),
        )
        .unwrap();
        (settings, next.active_profile_id)
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let old = self.state.read().unwrap().clone();
        let mut next = old.clone();
        let mut profiles = self.profiles.read().unwrap().snapshot();
        profiles.delete(id, &mut next)?;
        secrets::hydrate_api_key(&mut next)?;
        persist_profile_config(
            &self.state,
            &self.profiles,
            Some(&old),
            &mut next,
            &mut self.revision,
            Some(profiles),
        )
        .map(|warning| assert!(warning.is_none()))
    }
}

fn compatible_key(id: &str) -> String {
    secrets::load_provider_api_key(&Provider::Compatible, Some(id)).unwrap()
}

#[test]
fn deleting_an_inactive_profile_forgets_its_credentials_only() {
    let (mut settings, id) = Settings::with_two_profiles();
    assert_eq!(compatible_key("default"), FIRST);
    settings.delete("default").unwrap();
    assert!(compatible_key("default").is_empty());
    assert_eq!(compatible_key(&id), SECOND);
    restart(B, SECOND);
}

#[test]
fn deleting_an_active_profile_rolls_back_all_provider_keys_until_both_files_commit() {
    let (mut settings, id) = Settings::with_two_profiles();
    let current = settings.state.read().unwrap().clone();
    let mut previous_provider = AppConfig {
        active_profile_id: id.clone(),
        api_key: "synthetic-older-provider".into(),
        ..Default::default()
    };
    assert!(secrets::stage_api_key(&mut previous_provider, &current)
        .unwrap()
        .unwrap()
        .commit()
        .is_none());
    let previous = || secrets::load_provider_api_key(&Provider::DeepSeek, Some(&id)).unwrap();
    // The earlier provider has already been staged when deletion of the
    // current provider fails. Both must still be available after rollback.
    secrets::FAIL_KEY_DELETE.set(Some(Provider::Compatible.profile_secret_account_name(&id)));
    assert!(settings.delete(&id).is_err());
    assert_eq!(previous(), previous_provider.api_key);
    assert_eq!(compatible_key(&id), SECOND);
    assert_eq!(settings.revision, 2);
    for filename in ["config.json", "profiles.json"] {
        FAIL_REPLACE.set(Some(filename));
        assert!(settings.delete(&id).is_err());
        assert_eq!(previous(), previous_provider.api_key);
        assert_eq!(compatible_key(&id), SECOND);
        assert_eq!(settings.revision, 2);
        assert_eq!(settings.state.read().unwrap().active_profile_id, id);
    }
    settings.delete(&id).unwrap();
    assert!(previous().is_empty());
    assert!(compatible_key(&id).is_empty());
    restart(A, FIRST);
}

#[test]
fn failed_first_save_removes_uncommitted_credential() {
    let mut settings = Settings::default();
    settings.save(A, "").unwrap();
    FAIL_REPLACE.set(Some("config.json"));
    assert!(settings.save(B, SECOND).is_err());
    restart(A, "");
}

#[test]
fn rejected_credential_change_keeps_files_and_key_readable() {
    let mut settings = Settings::default();
    settings.save(A, FIRST).unwrap();
    secrets::FAIL_KEY_WRITE.set(true);
    assert!(settings.save(B, SECOND).is_err());
    restart(A, FIRST);
}

#[test]
fn failed_rollback_blocks_reads_until_a_successful_retry() {
    let mut settings = Settings::default();
    settings.save(A, FIRST).unwrap();
    FAIL_REPLACE.set(Some("profiles.json"));
    FAIL_RESTORE.set(true);
    let error = settings.save(B, SECOND).unwrap_err();
    assert!(error.starts_with("系统凭据库") && error.contains("重新填写"));
    assert!(!error.contains(FIRST) && !error.contains(SECOND));
    assert_eq!(settings.revision, 1);
    let (mut config, issues) = AppConfig::load_with_issues();
    assert!(issues.is_empty());
    assert_eq!(config.api_base_url, A);
    assert!(secrets::hydrate_api_key(&mut config).is_err());
    assert!(config.api_key.is_empty());
    let read = || secrets::load_provider_api_key(&config.provider, Some(&config.active_profile_id));
    assert!(read().is_err());
    FAIL_REPLACE.set(Some("config.json"));
    assert!(settings.save(B, SECOND).is_err());
    assert!(read().is_err());
    settings.save(B, SECOND).unwrap();
    restart(B, SECOND);
}

#[test]
fn interrupted_save_keeps_the_recovery_notice_until_resaved() {
    let mut settings = Settings::default();
    settings.state.write().unwrap().setup_completed = true;
    settings.save(A, FIRST).unwrap();
    let old = settings.state.read().unwrap().clone();
    let mut draft = AppConfig {
        api_base_url: B.into(),
        api_key: SECOND.into(),
        ..old.clone()
    };
    let pending = secrets::stage_api_key(&mut draft, &old).unwrap().unwrap();
    draft.save().unwrap();
    drop(pending);

    let (mut config, issues) = AppConfig::load_with_issues();
    assert!(issues.is_empty());
    let (mut profiles, issues) = TranslationProfilesStore::load_with_issues();
    assert!(issues.is_empty());
    profiles.ensure_seeded_from_config(&mut config).unwrap();
    assert_eq!(config.api_base_url, A);
    let error = secrets::hydrate_api_key(&mut config).unwrap_err();
    assert!(config.api_key.is_empty());
    assert!(config.setup_completed);
    assert!(super::should_show_settings_on_startup(&config));
    assert!(!super::readiness::is_translation_ready(&config));
    assert_eq!(secrets::credential_warning(&config), Some(error.as_str()));

    let mut reopened = Settings::default();
    *reopened.state.write().unwrap() = config;
    *reopened.profiles.write().unwrap() = profiles;
    reopened.save(A, FIRST).unwrap();
    let saved = reopened.state.read().unwrap();
    assert!(secrets::credential_warning(&saved).is_none());
    assert!(!super::should_show_settings_on_startup(&saved));
    restart(A, FIRST);
}

#[test]
fn interrupted_profile_can_be_reopened_for_repair_without_loading_the_key() {
    let mut settings = Settings::default();
    settings.save(A, FIRST).unwrap();
    let mut draft = settings.state.read().unwrap().clone();
    let profile = settings.profiles.read().unwrap().find("default").unwrap();
    let other = AppConfig {
        active_profile_id: "other".into(),
        ..Default::default()
    };
    draft.api_key = SECOND.into();
    drop(secrets::stage_api_key(&mut draft, &other).unwrap().unwrap());
    *settings.state.write().unwrap() = other.clone();
    let mut reopened = other.clone();
    super::prepare_profile_activation(&profile, &mut reopened)
        .expect("the blocked profile must still be editable");
    assert!(reopened.api_key.is_empty());
    persist_profile_config(
        &settings.state,
        &settings.profiles,
        Some(&other),
        &mut reopened,
        &mut settings.revision,
        None,
    )
    .unwrap();
    assert!(secrets::hydrate_api_key(&mut reopened).is_err());
    assert!(super::prepare_profile_activation(&profile, &mut reopened).is_err());
    assert!(!super::readiness::is_translation_ready(&reopened));
    assert!(super::desktop::validate_service(&reopened).is_err());
    settings.save(A, FIRST).unwrap();
    assert!(super::readiness::is_translation_ready(
        &settings.state.read().unwrap()
    ));
    restart(A, FIRST);
}

#[test]
fn failed_storage_switch_keeps_the_previously_selected_source() {
    use config::ApiKeyStorage::PlaintextFallback;
    let mut settings = Settings::default();
    settings.save(A, FIRST).unwrap();
    FAIL_REPLACE.set(Some("profiles.json"));
    assert!(settings
        .save_with_storage(B, SECOND, PlaintextFallback)
        .is_err());
    restart(A, FIRST);

    settings
        .save_with_storage(B, SECOND, PlaintextFallback)
        .unwrap();
    let system_key =
        || secrets::load_provider_api_key(&Provider::Compatible, Some("default")).unwrap();
    assert!(system_key().is_empty());
    FAIL_REPLACE.set(Some("profiles.json"));
    assert!(settings.save(A, FIRST).is_err());
    let (mut config, issues) = AppConfig::load_with_issues();
    assert!(issues.is_empty());
    let (mut profiles, issues) = TranslationProfilesStore::load_with_issues();
    assert!(issues.is_empty());
    profiles.ensure_seeded_from_config(&mut config).unwrap();
    secrets::hydrate_api_key(&mut config).unwrap();
    assert_eq!(config.api_key_storage, PlaintextFallback);
    assert_eq!(config.api_base_url, B);
    assert!(config.api_key == SECOND);
    assert!(system_key().is_empty());
    settings.save(A, FIRST).unwrap();
    restart(A, FIRST);
}
