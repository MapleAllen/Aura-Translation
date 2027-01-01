//! Shared Aura business services. No UI toolkit types cross this boundary.
#[cfg(all(feature = "standalone", feature = "dsh"))]
compile_error!("Host transport and standalone credentials are mutually exclusive");
mod runtime;
pub mod scope;
pub use runtime::Runtime;
#[cfg(feature = "standalone")]
pub enum ConnectionResult {
    Models(Vec<String>),
    Sample(String),
}
pub use scope::RuntimeScope;
pub mod aura_guard;
#[cfg(any(feature = "legacy", feature = "standalone"))]
pub mod autostart;
pub mod config;
pub mod desktop;
pub mod diagnostics;
pub mod editor;
#[cfg(all(windows, feature = "test-support"))]
pub mod fixture;
pub mod history;
#[cfg(feature = "dsh")]
pub mod host;
pub mod hotkey;
pub mod i18n;
pub mod interaction;
#[cfg(feature = "standalone")]
mod mcp;
#[cfg(all(windows, feature = "standalone"))]
mod mcp_job;
pub mod network;
pub mod profiles;
pub mod readiness;
pub mod recovery;
pub mod request;
pub mod secrets;
pub mod selection;
#[cfg(test)]
mod settings_commit_tests;
pub mod translate;
#[cfg(all(windows, feature = "native-updates"))]
pub mod updates;
#[cfg(windows)]
pub mod windows_events;
use config::{AppConfig, Provider};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};
pub type ConfigState = Arc<RwLock<AppConfig>>;
pub type ProfilesState = Arc<RwLock<profiles::TranslationProfilesStore>>;
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayDestination {
    pub active_profile_id: String,
    pub provider: Provider,
    pub api_base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdio_binding: Option<String>,
}

impl ReplayDestination {
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            active_profile_id: config.active_profile_id.clone(),
            provider: config.provider.clone(),
            api_base_url: config.api_base_url.clone(),
            model: config.model.clone(),
            stdio_binding: history::stdio_binding(config),
        }
    }
    pub fn check(&self, config: &AppConfig) -> Result<(), String> {
        if self.active_profile_id != config.active_profile_id
            || self.provider != config.provider
            || self.api_base_url != config.api_base_url
            || self.model != config.model
            || self.stdio_binding != history::stdio_binding(config)
        {
            return Err("重译目的地已更改，请重新确认".into());
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct StartupLoadIssues {
    pub config: Vec<String>,
    pub profiles: Vec<String>,
    pub history: Vec<String>,
}
pub fn apply_history_profile(
    request_config: &mut AppConfig,
    entry: &history::TranslationHistoryEntry,
    profiles: &profiles::TranslationProfilesStore,
) -> Result<(), String> {
    resolve_history_profile(request_config, entry, profiles)?;
    secrets::hydrate_api_key(request_config)
}

/// Resolve and verify the recorded route before looking up any credential.
/// Loopback trials never enter the credential store.
pub fn resolve_history_profile(
    request_config: &mut AppConfig,
    entry: &history::TranslationHistoryEntry,
    profiles: &profiles::TranslationProfilesStore,
) -> Result<(), String> {
    let endpoint = entry.replay_endpoint();
    desktop::validate(&request_config.desktop, &entry.provider, endpoint)?;
    let profile_id = entry
        .profile_id
        .as_deref()
        .unwrap_or(profiles::DEFAULT_PROFILE_ID);
    let profile = profiles
        .find(profile_id)
        .filter(|p| {
            p.provider == entry.provider
                && p.provider.canonical_base_url(&p.api_base_url) == endpoint
                && (entry.provider != Provider::Mcp || p.model == entry.model)
        })
        .ok_or("原方案已改变，请改用当前方案重译")?;
    profile.apply_to_config(request_config);
    history::verify_stdio_binding(request_config, entry.stdio_binding.as_deref())?;
    request_config.source_lang.clone_from(&entry.source_lang);
    request_config.target_lang.clone_from(&entry.target_lang);
    request_config.model.clone_from(&entry.model);
    Ok(())
}
pub fn persist_profile_config(
    state: &ConfigState,
    profiles_state: &ProfilesState,
    old_config: Option<&AppConfig>,
    config: &mut AppConfig,
    revision: &mut u64,
    next_profiles: Option<profiles::TranslationProfilesStore>,
) -> Result<Option<&'static str>, String> {
    commit_profile(
        state,
        profiles_state,
        old_config,
        config,
        revision,
        next_profiles,
        false,
    )
}

/// Complete setup in the same write as the reviewed service. Ordinary profile
/// changes must never grant consent or overwrite a newer setup flag.
#[cfg(feature = "standalone")]
pub fn persist_service(
    state: &ConfigState,
    profiles: &ProfilesState,
    old: &AppConfig,
    config: &mut AppConfig,
    revision: &mut u64,
) -> Result<Option<&'static str>, String> {
    let ready = readiness::is_translation_ready(config);
    commit_profile(state, profiles, Some(old), config, revision, None, ready)
}

fn commit_profile(
    state: &ConfigState,
    profiles_state: &ProfilesState,
    old_config: Option<&AppConfig>,
    config: &mut AppConfig,
    revision: &mut u64,
    next_profiles: Option<profiles::TranslationProfilesStore>,
    complete_setup: bool,
) -> Result<Option<&'static str>, String> {
    let mut current = state.write().unwrap();
    let mut profiles = profiles_state.write().unwrap();
    preserve_runtime_config_fields(config, &current);
    config.setup_completed |= complete_setup;
    let removed = if let Some(next) = &next_profiles {
        let remaining: std::collections::HashSet<_> =
            next.profiles.iter().map(|p| p.id.as_str()).collect();
        profiles
            .profiles
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| *id != config.active_profile_id && !remaining.contains(id))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let changes = secrets::PendingKeys::stage(config, old_config, removed.into_iter())?;
    let mut next_profiles = next_profiles.unwrap_or_else(|| profiles.snapshot());
    if let Err(error) = config.save() {
        changes.rollback(true)?;
        return Err(error);
    }
    if let Err(error) = next_profiles.sync_active_profile_from_config(config) {
        let restored = current.save();
        changes.rollback(restored.is_ok())?;
        if let Err(restore_error) = restored {
            return Err(format!(
                "{error} Unable to restore the previous configuration: {restore_error}"
            ));
        }
        return Err(error);
    }
    *profiles = next_profiles;
    *current = config.clone();
    *revision += 1;
    if let Some(old) = old_config {
        secrets::remove_replaced_system_key(config, old);
    }
    Ok(changes.commit())
}

pub fn preserve_runtime_config_fields(config: &mut AppConfig, current: &AppConfig) {
    config.setup_completed = current.setup_completed;
    config.settings_window_placement = current.settings_window_placement.clone();
    config.pinned_translation_placement = current.pinned_translation_placement.clone();
}

pub fn persist_global_config_change(
    state: &ConfigState,
    revision: &mut u64,
    apply: impl FnOnce(&mut AppConfig),
) -> Result<AppConfig, String> {
    let mut current = state.write().unwrap();
    let mut next = current.clone();
    apply(&mut next);
    next.save()?;
    *current = next.clone();
    *revision += 1;
    Ok(next)
}

/// Whether the settings/onboarding window should open on launch.
///
/// Keyed on the explicit `setup_completed` flag rather than window placement. Placement was only
/// ever a proxy for "has this person been here before", and it could both re-open Setup for
/// configured users and skip it for users who closed the window before configuring anything.
pub fn should_show_settings_on_startup(config: &AppConfig) -> bool {
    !config.setup_completed || secrets::credential_warning(config).is_some()
}
pub fn prepare_profile_activation(
    profile: &profiles::TranslationProfile,
    config: &mut AppConfig,
) -> Result<(), String> {
    let already_active = config.active_profile_id == profile.id;
    profile.apply_to_config(config);
    desktop::validate(&config.desktop, &config.provider, &config.api_base_url)?;
    if let Some(warning) = secrets::credential_warning(config) {
        config.api_key.clear();
        if already_active {
            return Err(warning.into());
        }
        return Ok(());
    }
    secrets::hydrate_api_key(config)
}
