use crate::config::{ApiKeyStorage, AppConfig, Provider};
use std::path::PathBuf;
use std::sync::Mutex;

pub fn system_storage_supported() -> bool {
    cfg!(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux"
    ))
}

#[derive(Clone, serde::Serialize)]
pub struct EditorConfig {
    #[serde(flatten)]
    pub config: AppConfig,
    credential_ref: String,
}

impl From<AppConfig> for EditorConfig {
    fn from(mut config: AppConfig) -> Self {
        let credential_ref = credential_ref(&config);
        config.api_key.clear();
        Self {
            credential_ref,
            config,
        }
    }
}

/// The editor can detect a stale credential without ever receiving its value.
/// The reference is local to this process, profile, provider and endpoint.
pub fn credential_ref(config: &AppConfig) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use hmac::{Hmac, Mac};
    static SECRET: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    if !config.provider.supports_key() || config.api_key.trim().is_empty() {
        return String::new();
    }
    let key = SECRET.get_or_init(|| {
        let mut key = [0; 32];
        getrandom::fill(&mut key).expect("OS randomness unavailable");
        key
    });
    let mut tag = Hmac::<sha2::Sha256>::new_from_slice(key).expect("fixed-size HMAC key");
    for value in [
        config.active_profile_id.as_str(),
        config.provider.as_str(),
        config.provider.canonical_base_url(&config.api_base_url),
        config.api_key.trim(),
    ] {
        tag.update(&(value.len() as u64).to_le_bytes());
        tag.update(value.as_bytes());
    }
    URL_SAFE_NO_PAD.encode(tag.finalize().into_bytes())
}

// Only the original default profile may use a pre-profile cloud credential.
fn legacy_account(config: &AppConfig) -> bool {
    crate::scope::allow_legacy_keys()
        && config.active_profile_id == crate::profiles::DEFAULT_PROFILE_ID
        && config.provider.requires_api_key()
        && config.provider.canonical_base_url(&config.api_base_url)
            == config.provider.default_base_url()
}

pub fn hydrate_api_key(config: &mut AppConfig) -> Result<(), String> {
    if !config.provider.supports_key() {
        config.api_key.clear();
        return Ok(());
    }

    match config.api_key_storage {
        ApiKeyStorage::System => {
            config.api_key.clear();
            let account = config
                .provider
                .profile_secret_account_name(&config.active_profile_id);
            config.api_key = match committed_key(&account)? {
                Some(key) => key.trim().to_owned(),
                None if legacy_account(config) => load_profile_api_key(&config.provider, None)?,
                None => String::new(),
            };
        }
        ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext => {}
    }

    Ok(())
}

pub fn migrate_legacy_plaintext_key(config: &mut AppConfig) -> Result<bool, String> {
    if config.api_key_storage != ApiKeyStorage::LegacyPlaintext {
        return Ok(false);
    }

    if !config.provider.supports_key() || config.api_key.trim().is_empty() {
        config.api_key_storage = ApiKeyStorage::System;
        config.api_key.clear();
        return Ok(true);
    }

    if !system_storage_supported() {
        return Err(
            "当前构建不支持系统凭据存储。如需继续使用该服务商，请将 API Key 存储切换为明文配置备用。".to_string(),
        );
    }

    save_system_api_key(
        &config
            .provider
            .profile_secret_account_name(&config.active_profile_id),
        config.api_key.trim(),
    )?;
    config.api_key_storage = ApiKeyStorage::System;
    Ok(true)
}

pub fn check_destination(config: &AppConfig, saved: &AppConfig) -> Result<(), String> {
    let endpoint_changed = config.provider != saved.provider
        || config.provider.canonical_base_url(&config.api_base_url)
            != saved.provider.canonical_base_url(&saved.api_base_url);
    let stdio = config.provider == Provider::Mcp && config.api_base_url.starts_with("stdio:");
    let changed = endpoint_changed
        || (stdio
            && (config.recipe.args != saved.recipe.args
                || config.recipe.env_name != saved.recipe.env_name));
    if stdio {
        let confirmed = match &config.recipe.stdio_approval {
            Some(approval) => approval.matches(config),
            None => !changed && saved.recipe.stdio_approval.is_none(),
        };
        if config.recipe.approved != config.api_base_url || !confirmed {
            return Err("请重新确认 MCP 启动参数和凭据来源".into());
        }
        if !endpoint_changed
            && config.active_profile_id == saved.active_profile_id
            && !config.recipe.env_name.is_empty()
            && config.recipe.env_name == saved.recipe.env_name
        {
            return Ok(());
        }
    }
    if changed && !config.api_key.trim().is_empty() && config.api_key.trim() == saved.api_key.trim()
    {
        return Err("服务已更改，请重新配置对应的凭据".into());
    }
    Ok(())
}

const BLOCKED: &str = "系统凭据库与配置未能同步，已暂停读取该凭据。请在翻译服务中重新填写并保存。";
static KEY_ACCESS: Mutex<()> = Mutex::new(());

fn pending_path(account: &str) -> PathBuf {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    crate::config::settings_dir().join(format!("{}.pending", URL_SAFE_NO_PAD.encode(account)))
}

pub fn credential_warning(config: &AppConfig) -> Option<&'static str> {
    credential_pending(config)
        .unwrap_or(true)
        .then_some(BLOCKED)
}

/// Only a known interrupted transaction can be repaired by resubmitting the
/// credential. An inaccessible marker is an error, not permission to replace.
pub fn credential_pending(config: &AppConfig) -> Result<bool, &'static str> {
    if !config.provider.supports_key() || config.api_key_storage != ApiKeyStorage::System {
        return Ok(false);
    }
    let account = config
        .provider
        .profile_secret_account_name(&config.active_profile_id);
    pending(&account)
}

fn pending(account: &str) -> Result<bool, &'static str> {
    let marker = pending_path(account);
    crate::scope::check(&marker).map_err(|_| BLOCKED)?;
    marker.try_exists().map_err(|_| BLOCKED)
}

fn committed_key(account: &str) -> Result<Option<String>, String> {
    let _access = KEY_ACCESS.lock().unwrap();
    if pending(account)? {
        return Err(BLOCKED.into());
    }
    load_system_api_key(account)
}

fn replace_key(account: &str, key: Option<&str>) -> Result<(), String> {
    match key {
        Some(key) => save_system_api_key(account, key),
        None => delete_system_api_key(account),
    }
}

#[must_use]
pub struct PendingKey {
    account: String,
    previous: Option<String>,
    marker: PathBuf,
    was_blocked: bool,
}

impl PendingKey {
    fn stage(account: String, next: Option<&str>) -> Result<Option<Self>, String> {
        let _access = KEY_ACCESS.lock().unwrap();
        let previous = load_system_api_key(&account)?;
        let marker = pending_path(&account);
        crate::scope::check(&marker)?;
        let was_blocked = marker.try_exists().map_err(|_| BLOCKED)?;
        if previous.as_deref() == next && !was_blocked {
            return Ok(None);
        }
        // An empty marker survives a failed rollback or a process exit. The old key stays in memory.
        if !was_blocked {
            std::fs::File::create_new(&marker)
                .map_err(|_| "系统凭据库未更改，请检查配置目录的写入权限。")?;
        }
        let change = Self {
            account,
            previous,
            marker,
            was_blocked,
        };
        if let Err(error) = replace_key(&change.account, next) {
            if load_system_api_key(&change.account).map_err(|_| BLOCKED)? != change.previous {
                change.rollback(true)?;
            } else {
                change.unblock_after_rollback()?;
            }
            return Err(error);
        }
        Ok(Some(change))
    }

    fn unblock_after_rollback(self) -> Result<(), String> {
        if self.was_blocked {
            return Err(BLOCKED.into());
        }
        std::fs::remove_file(self.marker).map_err(|_| BLOCKED.into())
    }

    pub(super) fn rollback(self, config_restored: bool) -> Result<(), String> {
        replace_key(&self.account, self.previous.as_deref()).map_err(|_| BLOCKED)?;
        if !config_restored {
            return Err(BLOCKED.into());
        }
        self.unblock_after_rollback()
    }

    pub fn commit(self) -> Option<&'static str> {
        std::fs::remove_file(self.marker).err().map(|_| BLOCKED)
    }
}

#[must_use]
#[derive(Default)]
pub(super) struct PendingKeys(Vec<PendingKey>);

impl PendingKeys {
    pub(super) fn stage<'a>(
        config: &mut AppConfig,
        old: Option<&AppConfig>,
        removed: impl Iterator<Item = &'a str>,
    ) -> Result<Self, String> {
        let mut changes = Self::default();
        #[cfg(feature = "dsh")]
        if crate::scope::host_managed() {
            // A companion never owns credentials from the standalone installation,
            // including accounts belonging to a deleted profile with the same id.
            crate::host::validate(config)?;
            crate::desktop::validate_terms(&config.recipe)?;
            return Ok(changes);
        }
        let Some(old) = old else { return Ok(changes) };
        changes.0.extend(stage_api_key(config, old)?);
        // A profile can have old keys from previously selected providers.
        // Only its namespaced accounts belong to this transaction.
        for id in removed {
            for provider in [
                Provider::DeepSeek,
                Provider::OpenRouter,
                Provider::Compatible,
                Provider::Mcp,
            ] {
                match PendingKey::stage(provider.profile_secret_account_name(id), None) {
                    Ok(change) => changes.0.extend(change),
                    Err(error) => {
                        changes.rollback(true)?;
                        return Err(error);
                    }
                }
            }
        }
        Ok(changes)
    }

    pub(super) fn rollback(self, restored: bool) -> Result<(), String> {
        let mut result = Ok(());
        for change in self.0.into_iter().rev() {
            // Always attempt every account, even if one rollback has failed.
            result = result.and(change.rollback(restored));
        }
        result
    }

    pub fn commit(self) -> Option<&'static str> {
        let mut warning = None;
        for change in self.0 {
            warning = warning.or(change.commit());
        }
        warning
    }
}

pub fn stage_api_key(
    config: &mut AppConfig,
    old_config: &AppConfig,
) -> Result<Option<PendingKey>, String> {
    if config.recipe.terms != old_config.recipe.terms {
        crate::desktop::validate_terms(&config.recipe)?;
    }
    if config.model != old_config.model
        || config.provider != old_config.provider
        || config.api_base_url != old_config.api_base_url
    {
        crate::desktop::validate_model(&config.desktop, &config.model)?;
    }
    if !config.provider.supports_key() {
        config.api_key.clear();
        return Ok(None);
    }
    // Unrelated writes (including deleting another profile) must not change
    // an existing legacy key or turn it into an explicit plaintext fallback.
    // A storage-only migration may also preserve a disabled stdio route; it
    // cannot change its destination, approval, arguments or credential source.
    let same_legacy = old_config.api_key_storage == ApiKeyStorage::LegacyPlaintext
        && config
            == &AppConfig {
                api_key_storage: config.api_key_storage.clone(),
                ..old_config.clone()
            };
    if same_legacy && config.api_key_storage == ApiKeyStorage::LegacyPlaintext {
        return Ok(None);
    }
    // A pending stdio account can be repaired while execution is disabled.
    // Preserve the saved binding verbatim, including an absent or stale
    // approval. Dispatch still verifies the actual credential source.
    let repair_stdio_key = config.provider == Provider::Mcp
        && config.api_base_url.starts_with("stdio:")
        && credential_pending(old_config)?
        && config
            == &AppConfig {
                api_key: config.api_key.clone(),
                ..old_config.clone()
            };
    if config.active_profile_id == old_config.active_profile_id
        && !(same_legacy && config.api_key_storage == ApiKeyStorage::System)
        && !repair_stdio_key
    {
        check_destination(config, old_config)?;
    }
    config.api_key = config.api_key.trim().to_string();

    match config.api_key_storage {
        ApiKeyStorage::System => {
            if !system_storage_supported() {
                return Err(
                    "当前构建不支持系统凭据存储。如需在此平台继续使用 API Key，请切换为明文配置备用。".to_string(),
                );
            }

            let account = config
                .provider
                .profile_secret_account_name(&config.active_profile_id);
            let next = if config.api_key.is_empty() {
                if old_config.active_profile_id != config.active_profile_id && pending(&account)? {
                    return Ok(None);
                }
                // Linux can have no Secret Service at all. An unrelated settings save with no
                // key in this provider/profile needs no keyring operation.
                if cfg!(target_os = "linux")
                    && !pending(&account)?
                    && (old_config.api_key.is_empty()
                        || old_config.provider != config.provider
                        || old_config.active_profile_id != config.active_profile_id)
                {
                    return Ok(None);
                }
                if legacy_account(config)
                    && load_system_api_key(config.provider.secret_account_name())?.is_some()
                {
                    // A cleared profile must not revive the legacy key on restart.
                    // Blank is not a valid key and keeps the original account intact.
                    Some(" ")
                } else {
                    None
                }
            } else {
                Some(config.api_key.as_str())
            };
            PendingKey::stage(account, next)
        }
        ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext => {
            config.api_key_storage = ApiKeyStorage::PlaintextFallback;
            Ok(None)
        }
    }
}

pub fn remove_replaced_system_key(config: &AppConfig, old_config: &AppConfig) {
    if config.provider.supports_key()
        && config.api_key_storage == ApiKeyStorage::PlaintextFallback
        && old_config.api_key_storage == ApiKeyStorage::System
        && old_config.provider == config.provider
        && old_config.active_profile_id == config.active_profile_id
    {
        let _ = delete_system_api_key(
            &config
                .provider
                .profile_secret_account_name(&config.active_profile_id),
        );
    }
}

#[cfg(test)]
pub fn load_provider_api_key(
    provider: &Provider,
    profile_id: Option<&str>,
) -> Result<String, String> {
    if !provider.supports_key() {
        return Ok(String::new());
    }

    load_profile_api_key(provider, profile_id)
}

fn load_profile_api_key(provider: &Provider, profile_id: Option<&str>) -> Result<String, String> {
    if let Some(profile_id) = profile_id {
        let account_name = provider.profile_secret_account_name(profile_id);
        return Ok(committed_key(&account_name)?
            .unwrap_or_default()
            .trim()
            .to_owned());
    }

    Ok(load_system_api_key(provider.secret_account_name())?.unwrap_or_default())
}

#[cfg(all(
    all(feature = "standalone", not(any(test, feature = "test-support"))),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn storage_error(action: &str, _err: keyring::Error) -> String {
    use crate::diagnostics::{record, Code};
    record(match action {
        "打开" => Code::CredentialOpen,
        "读取" => Code::CredentialRead,
        "写入" => Code::CredentialWrite,
        "移除" => Code::CredentialDelete,
        _ => Code::CredentialCommit,
    });
    if cfg!(target_os = "linux") {
        format!("系统凭据库{action}失败。请检查或解锁 Secret Service，或在翻译服务中选择「明文配置备用」。")
    } else {
        format!("系统凭据库{action}失败。")
    }
}

#[cfg(all(
    all(feature = "standalone", not(any(test, feature = "test-support"))),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn load_system_api_key(account_name: &str) -> Result<Option<String>, String> {
    use keyring::{Entry, Error};

    let (service, account) = crate::scope::context().scope.credential(account_name)?;
    let entry = Entry::new(service, &account).map_err(|err| storage_error("打开", err))?;

    match entry.get_password() {
        Ok(api_key) => Ok(Some(api_key)),
        Err(Error::NoEntry) => Ok(None),
        Err(err) => Err(storage_error("读取", err)),
    }
}

#[cfg(all(
    any(test, feature = "test-support", not(feature = "standalone")),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn load_system_api_key(account_name: &str) -> Result<Option<String>, String> {
    #[cfg(any(test, feature = "test-support"))]
    return Ok(crate::scope::context()
        .fixture
        .keys
        .lock()
        .unwrap()
        .get(account_name)
        .cloned());
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let _ = account_name;
        Err("Credentials unavailable".into())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn load_system_api_key(_account_name: &str) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(all(
    all(feature = "standalone", not(any(test, feature = "test-support"))),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn save_system_api_key(account_name: &str, api_key: &str) -> Result<(), String> {
    use keyring::Entry;

    let (service, account) = crate::scope::context().scope.credential(account_name)?;
    let entry = Entry::new(service, &account).map_err(|err| storage_error("打开", err))?;
    entry
        .set_password(api_key)
        .map_err(|err| storage_error("写入", err))
}

#[cfg(all(
    any(test, feature = "test-support", not(feature = "standalone")),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn save_system_api_key(account_name: &str, api_key: &str) -> Result<(), String> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let ctx = crate::scope::context();
        if std::mem::take(&mut ctx.fixture.faults.lock().unwrap().write) {
            return Err("系统凭据库写入失败。".into());
        }
        ctx.fixture
            .keys
            .lock()
            .unwrap()
            .insert(account_name.into(), api_key.into());
        Ok(())
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let _ = (account_name, api_key);
        Err("Credentials unavailable".into())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn save_system_api_key(_account_name: &str, _api_key: &str) -> Result<(), String> {
    Err("当前构建不支持系统凭据存储。".to_string())
}

#[cfg(all(
    all(feature = "standalone", not(any(test, feature = "test-support"))),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn delete_system_api_key(account_name: &str) -> Result<(), String> {
    use keyring::{Entry, Error};

    let (service, account) = crate::scope::context().scope.credential(account_name)?;
    let entry = Entry::new(service, &account).map_err(|err| storage_error("打开", err))?;

    match entry.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(err) => Err(storage_error("移除", err)),
    }
}

#[cfg(all(
    any(test, feature = "test-support", not(feature = "standalone")),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
fn delete_system_api_key(account_name: &str) -> Result<(), String> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let ctx = crate::scope::context();
        let mut f = ctx.fixture.faults.lock().unwrap();
        if f.delete.as_deref() == Some(account_name) {
            f.delete = None;
            return Err("Simulated credential delete failure".into());
        }
        ctx.fixture.keys.lock().unwrap().remove(account_name);
        Ok(())
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let _ = account_name;
        Err("Credentials unavailable".into())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn delete_system_api_key(_account_name: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Provider;

    #[test]
    fn editor_config_only_exposes_a_process_local_reference_that_expires_on_change() {
        let mut saved = AppConfig {
            api_key: "synthetic-secret".into(),
            ..Default::default()
        };
        let view = EditorConfig::from(saved.clone());
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("synthetic-secret"));
        assert!(view.config.api_key.is_empty());
        assert!(!view.credential_ref.is_empty());
        assert_eq!(
            view.credential_ref,
            EditorConfig::from(saved.clone()).credential_ref
        );
        saved.active_profile_id = "other".into();
        assert_ne!(
            view.credential_ref,
            EditorConfig::from(saved.clone()).credential_ref
        );
        saved.active_profile_id = "default".into();
        saved.api_key = "changed".into();
        assert_ne!(
            view.credential_ref,
            EditorConfig::from(saved.clone()).credential_ref
        );
        saved.api_key.clear();
        assert!(EditorConfig::from(saved).credential_ref.is_empty());
    }

    fn persist_api_key(config: &mut AppConfig, old: &AppConfig) -> Result<(), String> {
        if let Some(change) = stage_api_key(config, old)? {
            assert!(change.commit().is_none());
        }
        Ok(())
    }

    fn secure_config() -> AppConfig {
        AppConfig {
            api_key: "sk-test".into(),
            ..Default::default()
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn persists_system_api_keys_outside_config() {
        let old_config = AppConfig::default();
        let mut config = secure_config();
        persist_api_key(&mut config, &old_config).expect("system store should accept the password");

        let loaded = load_provider_api_key(&Provider::DeepSeek, Some("default"))
            .expect("secret should load");
        assert_eq!(loaded, "sk-test");
        assert_eq!(history_replay_key(&config, None), loaded);
        assert_eq!(config.api_key_storage, ApiKeyStorage::System);
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn migrates_legacy_plaintext_key_once() {
        let mut config = secure_config();
        config.api_key_storage = ApiKeyStorage::LegacyPlaintext;

        assert!(migrate_legacy_plaintext_key(&mut config).expect("migration should succeed"));
        assert_eq!(config.api_key_storage, ApiKeyStorage::System);
        assert_eq!(
            load_provider_api_key(&Provider::DeepSeek, Some("default"))
                .expect("secret should load"),
            "sk-test"
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn named_profiles_never_fall_back_to_legacy_provider_entry() {
        save_system_api_key(Provider::DeepSeek.secret_account_name(), "sk-legacy").unwrap();

        assert_eq!(
            load_provider_api_key(&Provider::DeepSeek, Some("focus-jp")).unwrap(),
            ""
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn profiles_for_the_same_provider_keep_independent_keys() {
        let old_config = AppConfig::default();
        let mut first = secure_config();
        first.active_profile_id = "first".to_string();
        persist_api_key(&mut first, &old_config).unwrap();

        let mut second = secure_config();
        second.active_profile_id = "second".to_string();
        second.api_key = "sk-second".to_string();
        persist_api_key(&mut second, &first).unwrap();

        assert_eq!(
            load_provider_api_key(&Provider::DeepSeek, Some("first")).unwrap(),
            "sk-test"
        );
        assert_eq!(
            load_provider_api_key(&Provider::DeepSeek, Some("second")).unwrap(),
            "sk-second"
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn clearing_default_key_does_not_revive_legacy_credential() {
        let mut c = AppConfig {
            provider: Provider::OpenRouter,
            api_base_url: Provider::OpenRouter.default_base_url().into(),
            ..Default::default()
        };
        save_system_api_key(c.provider.secret_account_name(), "legacy-synthetic").unwrap();
        hydrate_api_key(&mut c).unwrap();
        assert_eq!(c.api_key, "legacy-synthetic");
        assert_eq!(history_replay_key(&c, Some("default")), c.api_key);
        let mut other = c.clone();
        other.api_base_url = "https://other.invalid".into();
        assert!(history_replay_key(&other, None).is_empty());
        other = c.clone();
        other.active_profile_id = "named".into();
        assert!(history_replay_key(&other, Some("named")).is_empty());
        let old = c.clone();
        c.api_key.clear();
        persist_api_key(&mut c, &old).unwrap();
        hydrate_api_key(&mut c).unwrap();
        assert!(c.api_key.is_empty());
        assert!(history_replay_key(&c, None).is_empty());
        assert!(
            load_provider_api_key(&c.provider, Some(&c.active_profile_id))
                .unwrap()
                .is_empty()
        );

        let old = c.clone();
        c.api_key = "synthetic-new".into();
        let change = stage_api_key(&mut c, &old).unwrap().unwrap();
        change.rollback(true).unwrap();
        hydrate_api_key(&mut c).unwrap();
        assert!(c.api_key.is_empty());
    }

    #[test]
    fn interrupted_default_save_blocks_legacy_fallback_until_rollback() {
        let mut config = AppConfig::default();
        save_system_api_key(config.provider.secret_account_name(), "synthetic-legacy").unwrap();
        hydrate_api_key(&mut config).unwrap();
        let old = config.clone();
        config.api_key = "synthetic-replacement".into();
        let pending = stage_api_key(&mut config, &old).unwrap().unwrap();
        assert!(hydrate_api_key(&mut config).is_err());
        assert!(config.api_key.is_empty());
        pending.rollback(true).unwrap();
        hydrate_api_key(&mut config).unwrap();
        assert!(config.api_key == "synthetic-legacy");
        assert!(load_provider_api_key(&config.provider, Some("default"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn pending_stdio_repair_cannot_change_the_command_or_grant_approval() {
        let old = AppConfig {
            provider: Provider::Mcp,
            api_base_url: "stdio:fixture".into(),
            ..Default::default()
        };
        let mut draft = old.clone();
        draft.api_key = "replacement".into();
        assert!(stage_api_key(&mut draft, &old).is_err());

        let account = old
            .provider
            .profile_secret_account_name(&old.active_profile_id);
        drop(
            PendingKey::stage(account, Some("interrupted"))
                .unwrap()
                .unwrap(),
        );
        let mut changed = draft.clone();
        changed.recipe.args.push("--other".into());
        assert!(stage_api_key(&mut changed, &old).is_err());
        let mut moved = draft.clone();
        moved.api_base_url = "stdio:other".into();
        assert!(stage_api_key(&mut moved, &old).is_err());
        assert!(credential_pending(&old).unwrap());
        persist_api_key(&mut draft, &old).unwrap();
        assert!(!credential_pending(&old).unwrap());
        assert_eq!(draft.recipe, old.recipe);
        assert!(crate::desktop::validate_service(&draft).is_err());
    }

    #[test]
    fn rollback_restores_the_target_account_even_when_switching_providers() {
        let mut target = secure_config();
        let old = AppConfig {
            provider: Provider::Compatible,
            api_key: "synthetic-other".into(),
            ..Default::default()
        };
        persist_api_key(&mut target, &old).unwrap();
        target.api_key = "synthetic-replacement".into();
        let change = stage_api_key(&mut target, &old).unwrap().unwrap();
        change.rollback(true).unwrap();
        hydrate_api_key(&mut target).unwrap();
        assert!(target.api_key == secure_config().api_key);
    }

    fn history_replay_key(config: &AppConfig, profile_id: Option<&str>) -> String {
        use crate::profiles::{TranslationProfile, TranslationProfilesStore};
        let entry = serde_json::from_value(serde_json::json!({
            "id": "migration", "profile_id": profile_id, "provider": config.provider,
            "api_base_url": config.api_base_url, "model": config.model,
            "source_text": "sample", "translated_text": "示例",
            "source_lang": "English", "target_lang": "Chinese",
            "created_at_ms": 1, "status": "success"
        }))
        .unwrap();
        let profiles = TranslationProfilesStore {
            profiles: vec![TranslationProfile::from_config(
                &config.active_profile_id,
                "fixture",
                config,
            )],
            ..Default::default()
        };
        let mut replay = AppConfig::default();
        crate::apply_history_profile(&mut replay, &entry, &profiles).unwrap();
        replay.api_key
    }

    #[test]
    fn changed_stdio_arguments_reject_stale_approval_even_without_an_inline_key() {
        let mut saved = secure_config();
        saved.provider = Provider::Mcp;
        saved.api_base_url = "stdio:node".into();
        saved.recipe.approved = saved.api_base_url.clone();
        saved.recipe.env_name = "AURA_TEST_TOKEN".into();
        saved.recipe.args = vec!["--old".into()];
        let mut draft = saved.clone();
        draft.recipe.args = vec!["--new".into()];
        assert!(check_destination(&draft, &saved).is_err());
        draft.api_key.clear();
        assert!(check_destination(&draft, &saved).is_err());
        draft.api_key = "different".into();
        assert!(check_destination(&draft, &saved).is_err());
    }

    #[test]
    fn changed_destinations_cannot_reuse_keys() {
        let old = secure_config();
        let mut new = old.clone();
        new.api_base_url = "https://other.invalid".into();
        assert!(check_destination(&new, &old).is_err());
        new.api_key.clear();
        assert!(check_destination(&new, &old).is_ok());
    }

    #[test]
    fn clears_auth_free_provider_keys() {
        let old_config = AppConfig::default();
        let mut config = AppConfig {
            provider: Provider::Ollama,
            api_key: "sk-should-be-cleared".into(),
            ..Default::default()
        };

        persist_api_key(&mut config, &old_config).expect("ollama should not need a secret");
        assert!(config.api_key.is_empty());
    }

    #[cfg(feature = "standalone")]
    #[tokio::test]
    async fn reapproved_stdio_arguments_allow_manual_key_entry_for_discovery_and_save() {
        let dir = crate::config::TestDirectory::new();
        let starts = dir.0.join("starts");
        let script = dir.0.join("tool.cjs");
        std::fs::write(
            &script,
            r#"
require('node:fs').appendFileSync(process.argv[3],'1');
if(process.env.AURA_TEST_TOKEN!=='sk-test'||process.argv[2]!=='new')process.exit(2);
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
  const {method,id,params}=JSON.parse(line);
  if(method==='notifications/initialized')return;
  const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}}}:
    {tools:[{name:'translate',inputSchema:{type:'object',properties:{text:{type:'string'}}}}]};
  console.log(JSON.stringify({jsonrpc:'2.0',id,result}));
});
"#,
        )
        .unwrap();
        let mut saved = secure_config();
        saved.provider = Provider::Mcp;
        saved.active_profile_id = "stdio-test".into();
        saved.api_base_url = "stdio:node".into();
        saved.recipe.approved = saved.api_base_url.clone();
        saved.recipe.env_name = "AURA_TEST_TOKEN".into();
        saved.recipe.args = vec![
            script.to_str().unwrap().into(),
            "old".into(),
            starts.to_str().unwrap().into(),
        ];
        let mut wire = serde_json::to_value(&saved).unwrap();
        wire["recipe"]["args"][1] = "new".into();
        let pending = serde_json::from_value(wire.clone()).unwrap();
        assert!(crate::desktop::discover(pending, &saved).await.is_err());
        assert!(!starts.exists());
        wire["recipe"]["stdio_approval"] = serde_json::json!({
            "command":"stdio:node", "args":[script,"new",starts],
            "env_name":"AURA_TEST_TOKEN", "use_api_key":true
        });
        let mut draft: AppConfig = serde_json::from_value(wire.clone()).unwrap();
        let tools = crate::desktop::discover(draft.clone(), &saved)
            .await
            .unwrap();
        assert_eq!(tools, ["translate"]);
        draft.model.clone_from(&tools[0]);
        persist_api_key(&mut draft, &saved).unwrap();
        let profile =
            crate::profiles::TranslationProfile::from_config("stdio-test", "test", &draft);
        let path = dir.0.join("profile.json");
        crate::config::write_json(&path, &profile).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("sk-test"));
        let restored = crate::config::read_json::<crate::profiles::TranslationProfile>(&path)
            .unwrap()
            .unwrap();
        restored.apply_to_config(&mut draft);
        assert!(draft.api_key.is_empty());
        assert!(crate::desktop::validate_service(&draft).is_err());
        hydrate_api_key(&mut draft).unwrap();
        assert_eq!(draft.api_key, saved.api_key);
        crate::desktop::validate_service(&draft).unwrap();
        assert!(check_destination(&draft, &draft).is_ok());

        for (field, name) in [("command", "stdio:other"), ("env_name", "OTHER_TOKEN")] {
            let mut changed = wire.clone();
            changed["recipe"]["stdio_approval"][field] = name.into();
            if field == "command" {
                changed["api_base_url"] = name.into();
                changed["recipe"]["approved"] = name.into();
            } else {
                changed["recipe"]["env_name"] = name.into();
            }
            assert!(check_destination(&serde_json::from_value(changed).unwrap(), &saved).is_err());
        }
        draft.recipe.args.push("unconfirmed".into());
        assert!(check_destination(&draft, &saved).is_err());
        assert!(crate::desktop::validate_service(&draft).is_err());
        assert!(crate::desktop::discover(draft, &saved).await.is_err());
        assert_eq!(std::fs::read_to_string(starts).unwrap(), "1");
    }
}
