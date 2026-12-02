mod aura_guard;
mod capabilities;
mod clipboard_monitor;
mod config;
mod guest_endpoint;
mod guest_trial;
mod history;
mod hotkey;
pub mod interaction;
#[cfg(target_os = "linux")]
mod linux_desktop;
mod profiles;
mod readiness;
mod secrets;
mod translate;

use capabilities::get_system_capabilities;

use config::{ApiKeyStorage, AppConfig, Provider, WindowPlacement};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tauri::{
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, State,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::Mutex;
use translate::CancellationRegistry;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_notification::NotificationExt;

const TRANSLATION_WINDOW_LABEL: &str = "translation";
const SETTINGS_WINDOW_LABEL: &str = "settings";
const TRAY_ID: &str = "main";
const TRAY_OPEN_TRANSLATION_ID: &str = "open-translation";
const TRAY_AURA_MODE_ID: &str = "aura-mode-toggle";
const DEFAULT_TRANSLATION_WIDTH: f64 = 392.0;
const DEFAULT_TRANSLATION_HEIGHT: f64 = 188.0;
const GUEST_TRIAL_WIDTH: f64 = 464.0;
const GUEST_TRIAL_HEIGHT: f64 = 420.0;
#[cfg(target_os = "linux")]
const TRANSLATION_EDITOR_HEIGHT: f64 = 380.0;
const DEFAULT_SETTINGS_WIDTH: f64 = 480.0;
const DEFAULT_SETTINGS_HEIGHT: f64 = 680.0;
const SETTINGS_EDGE_MARGIN: f64 = 18.0;
const TRANSLATION_EDGE_MARGIN: f64 = 14.0;
const TRANSLATION_CURSOR_GAP: f64 = 18.0;
const MAX_SUPPRESSED_CLIPBOARD_TEXTS: usize = 4;

pub type ConfigState = Arc<RwLock<AppConfig>>;
type HistoryState = Arc<Mutex<history::TranslationHistoryStore>>;
type ProfilesState = Arc<RwLock<profiles::TranslationProfilesStore>>;
type ReadinessState = Arc<RwLock<ReadinessProbeCache>>;
type UiReadyState = Arc<RwLock<HashSet<String>>>;
type RuntimeState = Arc<Mutex<AppRuntimeState>>;

const READINESS_PROBE_CACHE_TTL: Duration = Duration::from_secs(30);

fn log_clipboard_action(message: impl AsRef<str>) {
    eprintln!("[aura][clipboard] {}", message.as_ref());
}

/// Whether opt-in timing traces are enabled.
///
/// The proposal's latency and cold-start thresholds ("warm recall p95", "cold start under 2s")
/// describe moments inside the process that external tooling cannot observe. These traces make
/// them measurable without adding any cost or output to a normal run.
fn trace_enabled() -> bool {
    matches!(
        std::env::var("AURA_TRACE").ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

fn trace_ui_event(app: &AppHandle, event: &str) {
    if !trace_enabled() {
        return;
    }

    let elapsed = app
        .try_state::<ProcessStart>()
        .map(|start| start.0.elapsed().as_millis())
        .unwrap_or(0);

    eprintln!(
        "[aura][trace] {{\"event\":\"{}\",\"t_ms\":{}}}",
        event, elapsed
    );
}

/// Wall-clock origin for `trace_ui_event`, captured before the Tauri builder runs.
struct ProcessStart(Instant);

#[derive(Default)]
struct TranslationWindowGeneration(AtomicU32);

#[derive(Default)]
struct AppRuntimeState {
    clipboard: ClipboardWatcherState,
    translation: TranslationRuntimeState,
}

/// Reserves a request identity before its window is prepared or its event is emitted.
///
/// The match check and the reservation happen under one lock. Two concurrent hotkey presses used
/// to read "no match" in the same instant and both dispatch, issuing two paid requests for one
/// press. With the reservation, the second caller sees the first caller's pending identity and
/// treats the press as a collapse instead.
pub async fn reserve_request_identity(
    app: &AppHandle,
    identity: interaction::RequestIdentity,
) -> Result<interaction::ReservationOutcome, String> {
    let runtime = app
        .try_state::<RuntimeState>()
        .ok_or_else(|| "runtime state is unavailable".to_string())?
        .inner()
        .clone();

    let mut state = runtime.lock().await;
    Ok(state.translation.reserve(identity))
}

/// Releases a reservation whose request was never handed to the translator.
///
/// `trigger_translation` can fail after reserving — an unavailable window or a frontend handshake
/// timeout. Without this release, the next hotkey press would treat a request that never reached
/// the provider as an existing result and collapse instead of translating.
pub async fn clear_pending_request_identity(app: &AppHandle, identity: &interaction::RequestIdentity) {
    let Some(runtime) = app.try_state::<RuntimeState>() else {
        return;
    };
    let runtime = runtime.inner().clone();

    let mut state = runtime.lock().await;
    if state.translation.pending_request_identity.as_ref() == Some(identity) {
        state.translation.pending_request_identity = None;
    }
}

/// Records the identity of the request that is actually being dispatched.
///
/// Called from `translate_text`, the one boundary every request passes through: the hotkey, the
/// clipboard monitor, an in-window draft re-translation, and a history replay. Reserving here
/// rather than at the hotkey or monitor entry means the stored identity always describes a request
/// that was really sent.
pub async fn record_request_identity(
    app: &AppHandle,
    identity: interaction::RequestIdentity,
) -> Result<(), String> {
    let runtime = app
        .try_state::<RuntimeState>()
        .ok_or_else(|| "runtime state is unavailable".to_string())?
        .inner()
        .clone();

    let mut state = runtime.lock().await;
    // Only the reservation this call owns is released. Clearing the slot unconditionally let a
    // request whose identity did not match delete a *different* request's reservation, after
    // which that other request could be dispatched a second time.
    if interaction::owns_reservation(state.translation.pending_request_identity.as_ref(), &identity) {
        state.translation.pending_request_identity = None;
    }
    state.translation.last_request_identity = Some(identity);
    Ok(())
}

/// Releases a reservation whose request the frontend decided not to dispatch.
///
/// A successful `emit` only proves the event was handed to the webview. The frontend can still
/// abandon the request before calling `translate_text` — it reloads its configuration first and
/// returns early if that fails. Without an explicit release the reservation would outlive the
/// request it was guarding, and the next press for that text would collapse instead of translating.
#[tauri::command]
async fn release_request_reservation(app: AppHandle, text: String) -> Result<(), String> {
    let runtime = app
        .try_state::<RuntimeState>()
        .ok_or_else(|| "runtime state is unavailable".to_string())?
        .inner()
        .clone();

    let mut state = runtime.lock().await;
    if interaction::reservation_matches_text(state.translation.pending_request_identity.as_ref(), &text) {
        state.translation.pending_request_identity = None;
    }
    Ok(())
}

#[derive(Default)]
struct ClipboardWatcherState {
    last_sequence: Option<u32>,
    last_dispatched_text: Option<String>,
    suppressed_texts: Vec<String>,
}

#[derive(Default)]
struct TranslationRuntimeState {
    last_anchor: Option<CursorAnchor>,
    /// Identity of the last request that really reached the translator. Reuse is only allowed on a
    /// full match, so a language, provider, model, base URL, or profile change always issues a
    /// fresh request.
    last_request_identity: Option<interaction::RequestIdentity>,
    /// Identity reserved for a dispatch that is still being prepared. Keeping it separate from
    /// `last_request_identity` means a dispatch that never reaches the translator is not mistaken
    /// for an existing result.
    pending_request_identity: Option<interaction::RequestIdentity>,
}

impl TranslationRuntimeState {
    fn reserve(&mut self, identity: interaction::RequestIdentity) -> interaction::ReservationOutcome {
        let outcome = interaction::reserve_identity(
            self.pending_request_identity.as_ref(),
            self.last_request_identity.as_ref(),
            &identity,
        );
        if outcome == interaction::ReservationOutcome::Reserved {
            self.pending_request_identity = Some(identity);
        }
        outcome
    }

    fn discard_displayed_request(&mut self) {
        self.last_request_identity = None;
    }
}

#[derive(Clone, Copy)]
struct CursorAnchor {
    x: f64,
    y: f64,
}

#[derive(Clone, Serialize)]
struct ProviderDefaults {
    base_url: String,
    models: Vec<String>,
}

#[derive(Clone, Serialize)]
struct DaemonErrorPayload {
    code: String,
    message: String,
    recoverable: bool,
}

#[derive(Clone, Serialize)]
struct HistoryReplayPayload {
    text: String,
    config: AppConfig,
}

#[derive(Clone, Serialize)]
struct AuraGuardBlockedPayload {
    reason: String,
}

#[derive(Default)]
struct ReadinessProbeCache {
    fingerprint: Option<String>,
    checked_at: Option<Instant>,
    result: Option<readiness::ProviderProbeResult>,
}

struct StartupLoadIssues {
    config: Vec<String>,
    profiles: Vec<String>,
    history: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WindowPlacementKind {
    Settings,
    PinnedTranslation,
}

struct LogicalWorkArea {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[tauri::command]
fn get_config(state: State<'_, ConfigState>) -> AppConfig {
    state.read().unwrap().clone()
}

#[tauri::command]
fn get_provider_defaults(provider: Provider) -> ProviderDefaults {
    ProviderDefaults {
        base_url: provider.default_base_url().to_string(),
        models: provider.default_models(),
    }
}



#[tauri::command]
fn load_provider_api_key(provider: Provider, profile_id: Option<String>) -> Result<String, String> {
    secrets::load_provider_api_key(&provider, profile_id.as_deref())
}

#[tauri::command]
fn get_translation_profiles(state: State<'_, ProfilesState>) -> profiles::TranslationProfilesStore {
    state.read().unwrap().snapshot()
}

#[tauri::command]
fn create_translation_profile(
    app: AppHandle,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mut config: AppConfig,
    name: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    let old_config = config_state.read().unwrap().clone();
    profiles_state
        .write()
        .unwrap()
        .create_and_activate(name.trim(), &mut config)?;
    persist_config_and_sync(
        &app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut config,
    )?;
    sync_tray_menu(&app)?;
    Ok(profiles_state.read().unwrap().snapshot())
}

#[tauri::command]
fn rename_translation_profile(
    app: AppHandle,
    profiles_state: State<'_, ProfilesState>,
    profile_id: String,
    name: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    profiles_state
        .write()
        .unwrap()
        .rename(&profile_id, name.trim())?;
    sync_tray_menu(&app)?;
    Ok(profiles_state.read().unwrap().snapshot())
}

#[tauri::command]
fn activate_translation_profile(
    app: AppHandle,
    profiles_state: State<'_, ProfilesState>,
    profile_id: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    activate_profile_by_id(&app, &profile_id)?;
    Ok(profiles_state.read().unwrap().snapshot())
}

#[tauri::command]
fn delete_translation_profile(
    app: AppHandle,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    profile_id: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    let old_config = config_state.read().unwrap().clone();
    let mut next_config = old_config.clone();
    profiles_state
        .write()
        .unwrap()
        .delete(&profile_id, &mut next_config)?;
    secrets::hydrate_api_key(&mut next_config)?;
    persist_config_and_sync(
        &app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut next_config,
    )?;
    sync_tray_menu(&app)?;
    Ok(profiles_state.read().unwrap().snapshot())
}

#[tauri::command]
async fn get_translation_history(
    state: State<'_, HistoryState>,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let entries = history_state.lock().await.list();
    Ok(entries)
}

#[tauri::command]
async fn delete_translation_history_entry(
    state: State<'_, HistoryState>,
    entry_id: String,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let entries = history_state.lock().await.delete(&entry_id)?;
    Ok(entries)
}

#[tauri::command]
async fn clear_translation_history(
    state: State<'_, HistoryState>,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let entries = history_state.lock().await.clear()?;
    Ok(entries)
}

#[tauri::command]
async fn replay_translation_history_entry(
    app: AppHandle,
    state: State<'_, HistoryState>,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    entry_id: String,
    retry_with_original: bool,
) -> Result<(), String> {
    let history_state = state.inner().clone();
    let entry = history_state
        .lock()
        .await
        .find(&entry_id)
        .ok_or_else(|| format!("History entry '{}' was not found.", entry_id))?;
    if !retry_with_original {
        let identity = {
            let config = config_state.read().unwrap().clone();
            interaction::RequestIdentity::from_config(&entry.source_text, &config)
        };
        match reserve_request_identity(&app, identity.clone()).await {
            Ok(interaction::ReservationOutcome::Reserved) => {
                trigger_translation(app, entry.source_text, identity).await;
            }
            Ok(interaction::ReservationOutcome::AlreadyInFlight) => {
                // The same request is already on its way; surfacing the existing window is what
                // the user means by pressing replay twice.
                show_existing_translation_window(app).await;
            }
            Err(err) => {
                emit_daemon_error(&app, "request-reservation-failed", err, true);
            }
        }
        return Ok(());
    }

    let replay_api_key =
        resolve_history_replay_api_key(&entry, &profiles_state.read().unwrap())?;
    let mut request_config = config_state.read().unwrap().clone();
    request_config.provider = entry.provider.clone();
    request_config.model = entry.model;
    request_config.source_lang = entry.source_lang;
    request_config.target_lang = entry.target_lang;
    request_config.api_base_url = if entry.api_base_url.trim().is_empty() {
        entry.provider.default_base_url().to_string()
    } else {
        entry.api_base_url
    };
    request_config.api_key = replay_api_key;
    if let Some(profile_id) = entry.profile_id {
        request_config.active_profile_id = profile_id;
    }

    trigger_translation_with_override(
        app,
        HistoryReplayPayload {
            text: entry.source_text,
            config: request_config,
        },
    )
    .await;
    Ok(())
}

fn resolve_history_replay_api_key(
    entry: &history::TranslationHistoryEntry,
    profiles: &profiles::TranslationProfilesStore,
) -> Result<String, String> {
    if !entry.provider.requires_api_key() {
        return Ok(String::new());
    }

    if let Some(profile) = entry
        .profile_id
        .as_deref()
        .and_then(|profile_id| profiles.find(profile_id))
        .filter(|profile| profile.provider == entry.provider)
    {
        match profile.api_key_storage {
            ApiKeyStorage::PlaintextFallback | ApiKeyStorage::LegacyPlaintext => {
                return Ok(profile.api_key);
            }
            ApiKeyStorage::System => {}
        }
    }

    secrets::load_provider_api_key(&entry.provider, entry.profile_id.as_deref())
}

#[tauri::command]
fn get_runtime_status(state: State<'_, ConfigState>) -> readiness::RuntimeStatus {
    readiness::build_runtime_status(&state.read().unwrap())
}

#[tauri::command]
async fn probe_provider(
    client: State<'_, reqwest::Client>,
    readiness_state: State<'_, ReadinessState>,
    mut config: AppConfig,
) -> Result<readiness::ProviderProbeResult, String> {
    let client = client.inner().clone();
    if config.api_key.trim().is_empty() {
        secrets::hydrate_api_key(&mut config)?;
    }
    let fingerprint = readiness_probe_fingerprint(&config);

    if let Some(cached) = get_cached_probe_result(readiness_state.inner(), &fingerprint) {
        return Ok(cached);
    }

    let result = readiness::probe_provider(&client, &config).await;
    store_probe_result(readiness_state.inner(), fingerprint, result.clone());
    Ok(result)
}

#[tauri::command]
fn mark_ui_ready(app: AppHandle, window: WebviewWindow, state: State<'_, UiReadyState>) {
    let label = window.label().to_string();
    trace_ui_event(&app, &format!("ui-ready:{}", label));
    state.write().unwrap().insert(label);
}

#[tauri::command]
async fn copy_result_to_clipboard(
    app: AppHandle,
    runtime: State<'_, RuntimeState>,
    text: String,
) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return linux_desktop::copy_from_focused_window(&app, text).await;
    }

    let char_count = text.chars().count();
    log_clipboard_action(format!("copy requested chars={char_count}"));

    // Keep the copy and suppression update together so the monitor cannot dispatch between them.
    let mut state = runtime.lock().await;
    app.clipboard().write_text(text.as_str()).map_err(|e| {
        log_clipboard_action(format!("copy failed chars={char_count} error={e}"));
        format!("无法写入剪贴板文本：{}", e)
    })?;

    queue_suppressed_clipboard_text(&mut state.clipboard, text);
    log_clipboard_action(format!("copy completed chars={char_count}"));

    Ok(())
}

#[tauri::command]
fn save_window_placement(
    window: WebviewWindow,
    state: State<'_, ConfigState>,
    kind: WindowPlacementKind,
    mut placement: WindowPlacement,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return Ok(());
    }
    placement.monitor = window
        .current_monitor()
        .map_err(|e| format!("Failed to inspect current monitor: {}", e))?
        .and_then(|monitor| monitor.name().cloned());

    let mut next = state.read().unwrap().clone();
    match kind {
        WindowPlacementKind::Settings => next.settings_window_placement = Some(placement),
        WindowPlacementKind::PinnedTranslation => {
            next.pinned_translation_placement = Some(placement)
        }
    }
    next.save()?;
    *state.write().unwrap() = next;
    Ok(())
}

/// Records that first-run onboarding finished.
///
/// Onboarding is only allowed to conclude after a successful trial translation, so this is a
/// separate explicit step rather than a side effect of saving settings. Saving an unrelated
/// setting must never mark setup as done.
#[tauri::command]
fn complete_setup(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
) -> Result<(), String> {
    let old_config = state.read().unwrap().clone();
    if old_config.setup_completed {
        return Ok(());
    }

    let mut next_config = old_config.clone();
    next_config.setup_completed = true;
    persist_config_and_sync(&app, &state, &profiles_state, &old_config, &mut next_config)?;
    sync_tray_menu(&app)
}

#[tauri::command]
async fn realign_translation_window(
    app: AppHandle,
    state: State<'_, ConfigState>,
    runtime: State<'_, RuntimeState>,
) -> Result<(), String> {
    let Some(window) = app.get_webview_window(TRANSLATION_WINDOW_LABEL) else {
        return Ok(());
    };

    let config = state.read().unwrap().clone();
    if config.window_pinned {
        return Ok(());
    }

    position_translation_near_anchor(&window, runtime.inner(), &config).await
}

#[tauri::command]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn save_config(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    config: AppConfig,
) -> Result<(), String> {
    let old_config = state.read().unwrap().clone();
    let old_hotkey = old_config.hotkey.clone();
    let mut next_config = config;

    if !capabilities::native_shortcuts_supported() {
        next_config.hotkey.clone_from(&old_hotkey);
    }
    if old_hotkey == next_config.hotkey {
        persist_config_and_sync(&app, &state, &profiles_state, &old_config, &mut next_config)?;
        sync_tray_menu(&app)?;
        return Ok(());
    }

    let new_shortcut = match hotkey::parse_hotkey(&next_config.hotkey) {
        Ok(shortcut) => shortcut,
        Err(parse_err) => {
            emit_hotkey_conflict(&app, &next_config.hotkey, parse_err.clone());
            return Err(format!("Hotkey save rejected: {}", parse_err));
        }
    };

    if let Err(e) = app.global_shortcut().unregister_all() {
        emit_daemon_error(
            &app,
            "hotkey-unregister-failed",
            format!(
                "Failed to unregister the previous hotkey before saving '{}': {}",
                next_config.hotkey, e
            ),
            true,
        );
        return Err(format!("Failed to prepare hotkey update: {}", e));
    }

    if let Err(e) = app.global_shortcut().register(new_shortcut) {
        emit_hotkey_conflict(&app, &next_config.hotkey, e.to_string());
        restore_previous_hotkey(&app, &old_hotkey);
        return Err(format!("Hotkey save rejected: {}", e));
    }

    if let Err(e) =
        persist_config_and_sync(&app, &state, &profiles_state, &old_config, &mut next_config)
    {
        emit_daemon_error(
            &app,
            "config-or-secret-save-failed",
            format!(
                "Failed to persist config or API key state after registering hotkey '{}': {}",
                next_config.hotkey, e
            ),
            false,
        );

        if let Err(unregister_err) = app.global_shortcut().unregister_all() {
            emit_daemon_error(
                &app,
                "hotkey-unregister-after-save-failure",
                format!(
                    "Failed to unregister the new hotkey '{}' after a config save failure: {}",
                    next_config.hotkey, unregister_err
                ),
                false,
            );
        }

        restore_previous_hotkey(&app, &old_hotkey);
        return Err(format!("Failed to save config: {}", e));
    }

    sync_tray_menu(&app)?;
    emit_hotkey_registered(&app, &next_config.hotkey);
    Ok(())
}

#[tauri::command]
#[cfg(any(target_os = "android", target_os = "ios"))]
fn save_config(_app: AppHandle, config: AppConfig) -> Result<(), String> {
    config.save()
}

fn persist_config_and_sync(
    app: &AppHandle,
    state: &State<'_, ConfigState>,
    profiles_state: &State<'_, ProfilesState>,
    old_config: &AppConfig,
    config: &mut AppConfig,
) -> Result<(), String> {
    if !capabilities::automatic_clipboard_supported() {
        config.aura_mode_enabled = false;
    }
    secrets::persist_api_key(config, old_config)?;
    config.save()?;
    profiles_state
        .write()
        .unwrap()
        .sync_active_profile_from_config(config)?;
    secrets::remove_replaced_system_key(config, old_config);
    *state.write().unwrap() = config.clone();
    invalidate_readiness_probe_cache(app.state::<ReadinessState>().inner());
    sync_existing_windows(app, config);
    sync_tray_runtime_status(app, config)?;
    emit_config_updated(app, config);
    // Wake the clipboard monitor so a paused/resumed automatic mode takes effect immediately
    // instead of waiting for the next poll period.
    app.state::<Arc<tokio::sync::Notify>>().notify_waiters();
    Ok(())
}

fn current_config(app: &AppHandle) -> AppConfig {
    app.state::<ConfigState>().read().unwrap().clone()
}

fn initialize_profiles_and_secrets(app: &AppHandle) -> Result<(), String> {
    let config_state = app.state::<ConfigState>();
    let profiles_state = app.state::<ProfilesState>();
    let mut config = config_state.read().unwrap().clone();

    profiles_state
        .write()
        .unwrap()
        .ensure_seeded_from_config(&mut config)?;

    let credential_result =
        secrets::migrate_legacy_plaintext_key(&mut config).and_then(|migrated| {
            secrets::hydrate_api_key(&mut config)?;
            Ok(migrated)
        });
    *config_state.write().unwrap() = config.clone();
    let migrated = credential_result?;
    profiles_state
        .write()
        .unwrap()
        .sync_active_profile_from_config(&config)?;

    if migrated {
        config.save()?;
    }

    if migrated {
        emit_config_updated(app, &config);
    }

    Ok(())
}

fn emit_config_updated(app: &AppHandle, config: &AppConfig) {
    let _ = app.emit("config-updated", config.clone());
}

fn emit_startup_load_issues(app: &AppHandle, issues: &StartupLoadIssues) {
    for message in &issues.config {
        emit_daemon_error(app, "config-load-failed", message.clone(), true);
        notify_shell_background(
            app,
            "Aura 配置提醒",
            message.clone(),
            &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
        );
    }

    for message in &issues.profiles {
        emit_daemon_error(app, "profiles-load-failed", message.clone(), true);
        notify_shell_background(
            app,
            "Aura 配置提醒",
            message.clone(),
            &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
        );
    }

    for message in &issues.history {
        emit_daemon_error(app, "history-load-failed", message.clone(), true);
        notify_shell_background(
            app,
            "Aura 配置提醒",
            message.clone(),
            &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
        );
    }
}

fn emit_daemon_error(
    app: &AppHandle,
    code: impl Into<String>,
    message: impl Into<String>,
    recoverable: bool,
) {
    let _ = app.emit(
        "daemon-error",
        DaemonErrorPayload {
            code: code.into(),
            message: message.into(),
            recoverable,
        },
    );
}

fn emit_aura_guard_blocked(app: &AppHandle, reason: impl Into<String>) {
    let reason = reason.into();
    let _ = app.emit(
        "aura-guard-blocked",
        AuraGuardBlockedPayload {
            reason: reason.clone(),
        },
    );

    notify_shell_background(
        app,
        "Sensitive clipboard skipped",
        reason,
        &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
    );
}

fn emit_hotkey_conflict(app: &AppHandle, hotkey: &str, error: impl Into<String>) {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW_LABEL) {
        let _ = window.emit(
            "hotkey-conflict",
            serde_json::json!({
                "hotkey": hotkey,
                "error": error.into()
            }),
        );
    }
}

fn emit_hotkey_registered(app: &AppHandle, hotkey: &str) {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW_LABEL) {
        let _ = window.emit("hotkey-registered", hotkey);
    }
}

fn queue_suppressed_clipboard_text(state: &mut ClipboardWatcherState, text: impl Into<String>) {
    let text = text.into().trim().to_string();
    if text.is_empty() || state.suppressed_texts.iter().any(|entry| entry == &text) {
        return;
    }

    state.suppressed_texts.push(text);
    if state.suppressed_texts.len() > MAX_SUPPRESSED_CLIPBOARD_TEXTS {
        let overflow = state.suppressed_texts.len() - MAX_SUPPRESSED_CLIPBOARD_TEXTS;
        state.suppressed_texts.drain(0..overflow);
    }
}

fn consume_suppressed_clipboard_text(state: &mut ClipboardWatcherState, text: &str) -> bool {
    if let Some(index) = state.suppressed_texts.iter().position(|entry| entry == text) {
        state.suppressed_texts.remove(index);
        true
    } else {
        false
    }
}


fn is_window_visible(app: &AppHandle, label: &str) -> bool {
    app.get_webview_window(label)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn notify_shell_background(
    app: &AppHandle,
    title: &str,
    body: impl Into<String>,
    window_labels: &[&str],
) {
    if window_labels
        .iter()
        .any(|label| is_window_visible(app, label))
    {
        return;
    }

    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body.into())
        .show();
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn notify_shell_background(
    _app: &AppHandle,
    _title: &str,
    _body: impl Into<String>,
    _window_labels: &[&str],
) {
}

fn readiness_probe_fingerprint(config: &AppConfig) -> String {
    format!(
        "{:?}\n{}\n{}\n{}",
        config.provider,
        config.api_base_url.trim(),
        config.model.trim(),
        config.api_key.trim()
    )
}

fn get_cached_probe_result(
    state: &ReadinessState,
    fingerprint: &str,
) -> Option<readiness::ProviderProbeResult> {
    let cache = state.read().unwrap();
    if cache.fingerprint.as_deref() != Some(fingerprint) {
        return None;
    }

    let checked_at = cache.checked_at?;
    if checked_at.elapsed() > READINESS_PROBE_CACHE_TTL {
        return None;
    }

    cache.result.clone()
}

fn store_probe_result(
    state: &ReadinessState,
    fingerprint: String,
    result: readiness::ProviderProbeResult,
) {
    let mut cache = state.write().unwrap();
    cache.fingerprint = Some(fingerprint);
    cache.checked_at = Some(Instant::now());
    cache.result = Some(result);
}

fn invalidate_readiness_probe_cache(state: &ReadinessState) {
    *state.write().unwrap() = ReadinessProbeCache::default();
}

fn sync_tray_runtime_status(app: &AppHandle, config: &AppConfig) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return Ok(());
    };

    let summary = readiness::build_runtime_status(config).summary;
    tray.set_tooltip(Some(summary))
        .map_err(|e| format!("Failed to refresh the tray tooltip: {}", e))
}

fn sync_existing_windows(app: &AppHandle, config: &AppConfig) {
    if let Some(window) = app.get_webview_window(TRANSLATION_WINDOW_LABEL) {
        if let Err(err) = apply_translation_window_preferences(&window, config) {
            emit_daemon_error(app, "translation-window-sync-failed", err, true);
        }
    }
}

fn apply_translation_window_preferences(
    window: &WebviewWindow,
    config: &AppConfig,
) -> Result<(), String> {
    window
        .set_always_on_top(config.window_pinned)
        .map_err(|e| format!("Failed to apply translation pin state: {}", e))
}

fn ensure_window(app: &AppHandle, label: &str) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(label) {
        return Ok(window);
    }

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == label)
        .ok_or_else(|| format!("Window config is missing for '{}'.", label))?;

    app.state::<UiReadyState>().write().unwrap().remove(label);

    let builder = WebviewWindowBuilder::from_config(app, config)
        .map_err(|e| format!("Failed to prepare '{}' from config: {}", label, e))?;
    #[cfg(target_os = "linux")]
    let builder = if label == SETTINGS_WINDOW_LABEL && !linux_desktop::tray_available(app) {
        builder.skip_taskbar(false)
    } else {
        builder
    };
    let window = builder
        .build()
        .map_err(|e| format!("Failed to build '{}': {}", label, e))?;

    attach_window_event_forwarders(app, &window);
    Ok(window)
}

fn attach_window_event_forwarders(app: &AppHandle, window: &WebviewWindow) {
    let label = window.label().to_string();
    let forwarded = window.clone();
    let app_handle = app.clone();

    window.on_window_event(move |event| match event {
        #[cfg(target_os = "linux")]
        WindowEvent::CloseRequested { .. }
            if label == SETTINGS_WINDOW_LABEL
                && !linux_desktop::tray_available(&app_handle)
                && !is_window_visible(&app_handle, TRANSLATION_WINDOW_LABEL) =>
        {
            app_handle.exit(0);
        }
        WindowEvent::Focused(false) if label == TRANSLATION_WINDOW_LABEL => {
            let generation = app_handle
                .state::<TranslationWindowGeneration>()
                .0
                .load(Ordering::SeqCst);
            if matches!(forwarded.is_visible(), Ok(true)) {
                let _ = forwarded.emit("window-blur", generation);
            }
        }
        WindowEvent::Destroyed => {
            app_handle
                .state::<UiReadyState>()
                .write()
                .unwrap()
                .remove(&label);
        }
        _ => {}
    });
}

fn invalidate_translation_blur(window: &WebviewWindow) {
    window
        .app_handle()
        .state::<TranslationWindowGeneration>()
        .0
        .fetch_add(1, Ordering::SeqCst);
}

fn show_and_focus_translation_window(window: &WebviewWindow) -> tauri::Result<()> {
    invalidate_translation_blur(window);
    window.show()?;
    let _ = window.set_focus();
    Ok(())
}

#[tauri::command]
async fn hide_translation_on_blur(window: WebviewWindow, generation: u32) -> Result<bool, String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Ok(false);
    }

    // An older WebView event must not hide a popup recalled in the meantime. Check and hide on
    // the native event loop so a show cannot be processed between reading focus and hiding.
    let app = window.app_handle().clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let app = window.app_handle();
        let current = app
            .state::<TranslationWindowGeneration>()
            .0
            .load(Ordering::SeqCst);
        let result = if generation == current
            && !current_config(app).window_pinned
            && matches!(window.is_visible(), Ok(true))
            && matches!(window.is_focused(), Ok(false))
        {
            window.hide().map(|()| true).map_err(|err| err.to_string())
        } else {
            Ok(false)
        };
        let _ = sender.send(result);
    })
    .map_err(|err| err.to_string())?;
    receiver
        .await
        .map_err(|_| "Failed to check translation window focus.".to_string())?
}

async fn wait_for_ui_ready(app: &AppHandle, label: &str, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if app.state::<UiReadyState>().read().unwrap().contains(label) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    Err(format!(
        "Timed out waiting for '{}' to finish initializing.",
        label
    ))
}

fn logical_work_area(monitor: &tauri::Monitor) -> LogicalWorkArea {
    let scale = monitor.scale_factor();
    let work_area = monitor.work_area();
    LogicalWorkArea {
        x: work_area.position.x as f64 / scale,
        y: work_area.position.y as f64 / scale,
        width: work_area.size.width as f64 / scale,
        height: work_area.size.height as f64 / scale,
    }
}

fn clamp_logical_origin(
    work_area: &LogicalWorkArea,
    width: f64,
    height: f64,
    x: f64,
    y: f64,
    margin: f64,
) -> (f64, f64) {
    let min_x = work_area.x + margin;
    let min_y = work_area.y + margin;
    let max_x = (work_area.x + work_area.width - width - margin).max(min_x);
    let max_y = (work_area.y + work_area.height - height - margin).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

fn set_window_logical_bounds(
    window: &WebviewWindow,
    width: Option<f64>,
    height: Option<f64>,
    x: f64,
    y: f64,
) {
    if let (Some(width), Some(height)) = (width, height) {
        let _ = window.set_size(LogicalSize::new(width, height));
    }
    let _ = window.set_position(LogicalPosition::new(x, y));
}

fn default_bottom_right_position(
    window: &WebviewWindow,
    width: f64,
    height: f64,
) -> Option<(f64, f64)> {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())?;

    let work_area = logical_work_area(&monitor);
    Some(clamp_logical_origin(
        &work_area,
        width,
        height,
        work_area.x + work_area.width - width - SETTINGS_EDGE_MARGIN,
        work_area.y + work_area.height - height - SETTINGS_EDGE_MARGIN,
        SETTINGS_EDGE_MARGIN,
    ))
}

fn restore_window_from_saved_placement(
    window: &WebviewWindow,
    placement: &WindowPlacement,
    fallback_width: f64,
    fallback_height: f64,
    margin: f64,
) {
    let target_monitor = window
        .available_monitors()
        .ok()
        .and_then(|monitors| {
            placement.monitor.as_ref().and_then(|name| {
                monitors
                    .into_iter()
                    .find(|monitor| monitor.name() == Some(name))
            })
        })
        .or_else(|| {
            window
                .monitor_from_point(placement.x, placement.y)
                .ok()
                .flatten()
        })
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());

    let Some(monitor) = target_monitor else {
        set_window_logical_bounds(
            window,
            Some(placement.width.unwrap_or(fallback_width)),
            Some(placement.height.unwrap_or(fallback_height)),
            placement.x,
            placement.y,
        );
        return;
    };

    let work_area = logical_work_area(&monitor);
    let width = placement.width.unwrap_or(fallback_width);
    let height = placement.height.unwrap_or(fallback_height);
    let (x, y) = clamp_logical_origin(&work_area, width, height, placement.x, placement.y, margin);
    set_window_logical_bounds(window, Some(width), Some(height), x, y);
}

fn restore_settings_window(window: &WebviewWindow, config: &AppConfig) {
    if let Some(placement) = &config.settings_window_placement {
        restore_window_from_saved_placement(
            window,
            placement,
            DEFAULT_SETTINGS_WIDTH,
            DEFAULT_SETTINGS_HEIGHT,
            SETTINGS_EDGE_MARGIN,
        );
        return;
    }

    if let Some((x, y)) =
        default_bottom_right_position(window, DEFAULT_SETTINGS_WIDTH, DEFAULT_SETTINGS_HEIGHT)
    {
        set_window_logical_bounds(
            window,
            Some(DEFAULT_SETTINGS_WIDTH),
            Some(DEFAULT_SETTINGS_HEIGHT),
            x,
            y,
        );
    }
}

/// Whether the settings/onboarding window should open on launch.
///
/// Keyed on the explicit `setup_completed` flag rather than window placement. Placement was only
/// ever a proxy for "has this person been here before", and it could both re-open Setup for
/// configured users and skip it for users who closed the window before configuring anything.
fn should_show_settings_on_startup(config: &AppConfig) -> bool {
    cfg!(any(target_os = "macos", target_os = "linux")) && !config.setup_completed
}

fn should_show_guest_trial(app: &AppHandle, config: &AppConfig) -> bool {
    readiness::should_prompt_for_setup(config)
        && app.state::<guest_trial::GuestTrial>().status().available
}

async fn capture_cursor_anchor(
    window: &WebviewWindow,
    runtime: &RuntimeState,
) -> Result<(), String> {
    // Wayland compositors control window placement and do not expose global pointer positions.
    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return Ok(());
    }
    let position = window
        .cursor_position()
        .map_err(|e| format!("Failed to read cursor position: {}", e))?;

    let mut state = runtime.lock().await;
    state.translation.last_anchor = Some(CursorAnchor {
        x: position.x,
        y: position.y,
    });

    Ok(())
}

async fn position_translation_near_anchor(
    window: &WebviewWindow,
    runtime: &RuntimeState,
    config: &AppConfig,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return Ok(());
    }
    if config.window_pinned {
        if let Some(placement) = &config.pinned_translation_placement {
            restore_window_from_saved_placement(
                window,
                placement,
                DEFAULT_TRANSLATION_WIDTH,
                DEFAULT_TRANSLATION_HEIGHT,
                SETTINGS_EDGE_MARGIN,
            );
        }
        return Ok(());
    }

    let anchor = {
        let runtime = runtime.lock().await;
        runtime.translation.last_anchor
    }
    .ok_or_else(|| "Missing translation anchor point.".to_string())?;

    let monitor = window
        .monitor_from_point(anchor.x, anchor.y)
        .map_err(|e| format!("Failed to locate monitor for cursor anchor: {}", e))?
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
        .ok_or_else(|| "Unable to locate a monitor for the translation window.".to_string())?;

    let outer_size = window
        .outer_size()
        .map_err(|e| format!("Failed to read translation window size: {}", e))?;
    let work_area = monitor.work_area();

    let width = outer_size.width as f64;
    let height = outer_size.height as f64;
    let min_x = work_area.position.x as f64 + TRANSLATION_EDGE_MARGIN;
    let max_x = (work_area.position.x + work_area.size.width as i32) as f64
        - width
        - TRANSLATION_EDGE_MARGIN;
    let min_y = work_area.position.y as f64 + TRANSLATION_EDGE_MARGIN;
    let max_y = (work_area.position.y + work_area.size.height as i32) as f64
        - height
        - TRANSLATION_EDGE_MARGIN;
    let desired_x = anchor.x - (width / 2.0);
    let desired_y = anchor.y - height - TRANSLATION_CURSOR_GAP;

    let x = desired_x.clamp(min_x, max_x.max(min_x));
    let y = desired_y.clamp(min_y, max_y.max(min_y));

    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| format!("Failed to position translation window: {}", e))
}

async fn prepare_translation_window_for_new_request(
    window: &WebviewWindow,
    config: &AppConfig,
    runtime: &RuntimeState,
) -> Result<(), String> {
    apply_translation_window_preferences(window, config)?;

    if config.window_pinned {
        if let Some(placement) = &config.pinned_translation_placement {
            restore_window_from_saved_placement(
                window,
                placement,
                DEFAULT_TRANSLATION_WIDTH,
                DEFAULT_TRANSLATION_HEIGHT,
                SETTINGS_EDGE_MARGIN,
            );
        }
        return Ok(());
    }

    let _ = window.set_size(LogicalSize::new(
        DEFAULT_TRANSLATION_WIDTH,
        DEFAULT_TRANSLATION_HEIGHT,
    ));
    capture_cursor_anchor(window, runtime).await?;
    position_translation_near_anchor(window, runtime, config).await
}

async fn prepare_translation_window_for_recall(
    window: &WebviewWindow,
    config: &AppConfig,
    runtime: &RuntimeState,
) -> Result<(), String> {
    apply_translation_window_preferences(window, config)?;

    if config.window_pinned {
        if let Some(placement) = &config.pinned_translation_placement {
            restore_window_from_saved_placement(
                window,
                placement,
                DEFAULT_TRANSLATION_WIDTH,
                DEFAULT_TRANSLATION_HEIGHT,
                SETTINGS_EDGE_MARGIN,
            );
        }
        return Ok(());
    }

    capture_cursor_anchor(window, runtime).await?;
    position_translation_near_anchor(window, runtime, config).await
}

/// Prepares the window and hands a translation request to the frontend.
///
/// The caller has already reserved `identity` through [`reserve_request_identity`]. This function
/// owns releasing that reservation whenever the request never reaches the frontend, so a failed
/// dispatch cannot masquerade as an existing result. The reservation is deliberately *not* turned
/// into `last_request_identity` here: that happens in `translate_text`, once the frontend really
/// dispatches.
async fn trigger_translation(
    app: AppHandle,
    clipboard_text: String,
    identity: interaction::RequestIdentity,
) {
    let release = |app: &AppHandle| {
        let app = app.clone();
        let identity = identity.clone();
        async move {
            clear_pending_request_identity(&app, &identity).await;
        }
    };

    let window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            release(&app).await;
            return;
        }
    };

    let config = current_config(&app);
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_new_request(&window, &config, &runtime).await {
        emit_daemon_error(&app, "translation-window-prepare-failed", err, true);
    }

    // Marked for clipboard de-duplication only. The request identity is recorded by
    // `translate_text` so it always describes a request that was really sent.
    {
        let mut state = runtime.lock().await;
        state.clipboard.last_dispatched_text = Some(clipboard_text.clone());
    }

    trace_ui_event(&app, "window-show:translation");
    let _ = show_and_focus_translation_window(&window);

    if let Err(err) =
        wait_for_ui_ready(&app, TRANSLATION_WINDOW_LABEL, Duration::from_secs(5)).await
    {
        emit_daemon_error(&app, "translation-window-ui-timeout", err, true);
        release(&app).await;
        return;
    }

    if let Err(err) = window.emit("trigger-translate", clipboard_text) {
        emit_daemon_error(
            &app,
            "translation-window-emit-failed",
            format!("Failed to hand the request to the translation window: {err}"),
            true,
        );
        release(&app).await;
    }
}

async fn trigger_translation_with_override(app: AppHandle, payload: HistoryReplayPayload) {
    let window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };

    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) =
        prepare_translation_window_for_new_request(&window, &current_config(&app), &runtime).await
    {
        emit_daemon_error(&app, "translation-window-prepare-failed", err, true);
    }

    trace_ui_event(&app, "window-show:translation");
    let _ = show_and_focus_translation_window(&window);

    if let Err(err) =
        wait_for_ui_ready(&app, TRANSLATION_WINDOW_LABEL, Duration::from_secs(5)).await
    {
        emit_daemon_error(&app, "translation-window-ui-timeout", err, true);
        return;
    }

    let _ = window.emit("trigger-translate-with-override", payload);
}

async fn show_existing_translation_window(app: AppHandle) {
    // Start of a recall, whether it came from the hotkey or the menu bar. Paired with
    // `window-shown:translation-recall` this yields the local recall latency; the absolute
    // timestamp alone is just process uptime and would grow the longer the user waits to press.
    trace_ui_event(&app, "recall-requested");

    let window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };

    let config = current_config(&app);
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_recall(&window, &config, &runtime).await {
        emit_daemon_error(&app, "translation-window-recall-failed", err, true);
    }

    // Only a successful show produces a completion marker. Recording one regardless meant a
    // window that never appeared still contributed a fast, passing sample.
    match show_and_focus_translation_window(&window) {
        Ok(()) => {
            trace_ui_event(&app, "window-shown:translation-recall");
        }
        Err(err) => {
            emit_daemon_error(
                &app,
                "translation-window-show-failed",
                format!("Failed to show the translation window: {err}"),
                true,
            );
            return;
        }
    }

    if let Err(err) =
        wait_for_ui_ready(&app, TRANSLATION_WINDOW_LABEL, Duration::from_secs(5)).await
    {
        emit_daemon_error(&app, "translation-window-ui-timeout", err, true);
        return;
    }

    let _ = window.emit("show-existing-translation", ());
}

/// Opens the translation window in an empty, directly editable state.
///
/// This replaces the previous split behaviour where automatic mode recalled a stale window and
/// manual mode emitted a `hotkey-empty-clipboard` error. Both modes now land on one editable
/// empty state, matching the documented contract.
async fn show_empty_translation_window(app: AppHandle) {
    let window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };

    let config = current_config(&app);
    #[cfg(target_os = "linux")]
    if config.pinned_translation_placement.is_none() || !config.window_pinned {
        let _ = window.set_size(LogicalSize::new(
            DEFAULT_TRANSLATION_WIDTH,
            TRANSLATION_EDITOR_HEIGHT,
        ));
    }
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_recall(&window, &config, &runtime).await {
        emit_daemon_error(&app, "translation-window-recall-failed", err, true);
    }

    if let Err(err) = show_and_focus_translation_window(&window) {
        emit_daemon_error(
            &app,
            "translation-window-show-failed",
            err.to_string(),
            true,
        );
        return;
    }
    trace_ui_event(&app, "window-show:translation-empty");

    if let Err(err) =
        wait_for_ui_ready(&app, TRANSLATION_WINDOW_LABEL, Duration::from_secs(5)).await
    {
        emit_daemon_error(&app, "translation-window-ui-timeout", err, true);
        return;
    }

    if let Err(err) = handoff_empty_translation(&window, &runtime, false).await {
        emit_daemon_error(&app, "translation-window-emit-failed", err.to_string(), true);
    }
}

#[derive(Clone, Serialize)]
struct EmptyTranslationPayload {
    preserve_position: bool,
}

async fn handoff_empty_translation(
    window: &WebviewWindow,
    runtime: &RuntimeState,
    preserve_position: bool,
) -> tauri::Result<()> {
    // The UI clears the current result on this event. Retire its identity under the reservation
    // lock after the handoff succeeds, so a later hotkey can translate the source again.
    // A pending translation keeps its reservation until its own dispatch or abandonment.
    let mut state = runtime.lock().await;
    window.emit(
        "show-empty-translation",
        EmptyTranslationPayload { preserve_position },
    )?;
    state.translation.discard_displayed_request();
    Ok(())
}

async fn show_guest_trial_window(app: AppHandle) {
    let first_open = app.get_webview_window(TRANSLATION_WINDOW_LABEL).is_none();
    let window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };
    if first_open {
        let _ = window.set_size(LogicalSize::new(GUEST_TRIAL_WIDTH, GUEST_TRIAL_HEIGHT));
        let _ = window.center();
    }
    #[cfg(target_os = "linux")]
    if !linux_desktop::tray_available(&app) {
        let _ = window.set_skip_taskbar(false);
    }

    if let Err(err) = show_and_focus_translation_window(&window) {
        emit_daemon_error(
            &app,
            "translation-window-show-failed",
            err.to_string(),
            true,
        );
        return;
    }
    trace_ui_event(&app, "window-show:guest-trial");

    if let Err(err) =
        wait_for_ui_ready(&app, TRANSLATION_WINDOW_LABEL, Duration::from_secs(5)).await
    {
        emit_daemon_error(&app, "translation-window-ui-timeout", err, true);
        return;
    }
    let _ = window.emit(
        "show-guest-trial",
        app.state::<guest_trial::GuestTrial>().status(),
    );
}

async fn show_settings_window(app: AppHandle) {
    let window = match ensure_window(&app, SETTINGS_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "settings-window-create-failed", err, false);
            return;
        }
    };

    let config = current_config(&app);
    restore_settings_window(&window, &config);
    if let Err(err) = window.show() {
        emit_daemon_error(&app, "settings-window-show-failed", err.to_string(), true);
        return;
    }
    trace_ui_event(&app, "window-show:settings");
    let _ = window.set_focus();

    if let Err(err) = wait_for_ui_ready(&app, SETTINGS_WINDOW_LABEL, Duration::from_secs(5)).await {
        emit_daemon_error(&app, "settings-window-ui-timeout", err, true);
    }
}

/// Quick recall from a right click on the tray icon, kept for parity with the old behaviour.
/// Left click now opens the action menu, so this preserves the one-click recall path.
async fn handle_tray_primary_action(app: AppHandle) {
    let config = current_config(&app);
    if readiness::should_prompt_for_setup(&config) {
        if should_show_guest_trial(&app, &config) {
            show_guest_trial_window(app).await;
        } else {
            show_settings_window(app).await;
        }
        return;
    }

    if app.get_webview_window(TRANSLATION_WINDOW_LABEL).is_none() {
        show_empty_translation_window(app).await;
    } else {
        show_existing_translation_window(app).await;
    }
}

#[tauri::command]
async fn open_translation_editor(app: AppHandle) {
    handle_tray_primary_action(app).await;
}

#[tauri::command]
async fn start_new_translation(
    window: WebviewWindow,
    runtime: State<'_, RuntimeState>,
) -> Result<(), String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Err("请在翻译浮窗内新建翻译。".to_string());
    }
    if !readiness::is_translation_ready(&current_config(window.app_handle())) {
        return Err("请先配置自己的翻译服务。".to_string());
    }

    invalidate_translation_blur(&window);
    handoff_empty_translation(&window, runtime.inner(), true)
        .await
        .map_err(|err| format!("无法打开空白翻译编辑器：{err}"))
}

#[tauri::command]
async fn open_translation_settings(app: AppHandle) {
    show_settings_window(app).await;
}

#[tauri::command]
async fn dismiss_translation_window(window: WebviewWindow) -> Result<(), String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Ok(());
    }
    invalidate_translation_blur(&window);
    #[cfg(target_os = "linux")]
    {
        let app = window.app_handle();
        if !linux_desktop::tray_available(app) && !is_window_visible(app, SETTINGS_WINDOW_LABEL) {
            let config = current_config(app);
            let can_recall_by_shortcut = capabilities::native_shortcuts_supported()
                && readiness::is_translation_ready(&config)
                && [config.hotkey.as_str(), hotkey::default_hotkey()]
                    .into_iter()
                    .filter_map(|key| hotkey::parse_hotkey(key).ok())
                    .any(|shortcut| app.global_shortcut().is_registered(shortcut));
            if !can_recall_by_shortcut {
                app.exit(0);
                return Ok(());
            }
        }
    }
    window.hide().map_err(|err| err.to_string())
}

#[tauri::command]
async fn read_translation_clipboard(window: WebviewWindow) -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    if window.label() == TRANSLATION_WINDOW_LABEL && !linux_desktop::is_x11_session() {
        return linux_desktop::read_editor_clipboard(&window).await;
    }
    let _ = window;
    Err("当前窗口无法通过此操作读取剪贴板。".to_string())
}

fn activate_profile_by_id(app: &AppHandle, profile_id: &str) -> Result<(), String> {
    let config_state = app.state::<ConfigState>();
    let profiles_state = app.state::<ProfilesState>();
    let old_config = config_state.read().unwrap().clone();
    let mut next_config = old_config.clone();
    let profile = profiles_state
        .read()
        .unwrap()
        .find(profile_id)
        .ok_or_else(|| format!("Profile '{profile_id}' was not found."))?;
    profile.apply_to_config(&mut next_config);
    secrets::hydrate_api_key(&mut next_config)?;
    persist_config_and_sync(
        app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut next_config,
    )?;
    sync_tray_menu(app)?;
    Ok(())
}

fn build_tray_menu(app: &AppHandle) -> Result<Menu<tauri::Wry>, String> {
    let profiles_snapshot = app.state::<ProfilesState>().read().unwrap().snapshot();
    let mut profile_items = Vec::new();
    for profile in &profiles_snapshot.profiles {
        profile_items.push(
            CheckMenuItem::with_id(
                app,
                format!("profile:{}", profile.id),
                &profile.name,
                true,
                profile.id == profiles_snapshot.active_profile_id,
                None::<&str>,
            )
            .map_err(|e| {
                format!(
                    "Failed to build tray Profile item '{}': {}",
                    profile.name, e
                )
            })?,
        );
    }

    let profile_refs: Vec<&dyn IsMenuItem<_>> = profile_items
        .iter()
        .map(|item| item as &dyn IsMenuItem<_>)
        .collect();
    let profiles_submenu = Submenu::with_items(app, "配置方案", true, &profile_refs)
        .map_err(|e| format!("Failed to build tray Profiles submenu: {}", e))?;

    // Direct actions first: the menu bar is the always-available control surface, so opening the
    // translator and pausing automatic translation must not require a trip through Settings.
    let open_item = MenuItem::with_id(app, TRAY_OPEN_TRANSLATION_ID, "打开翻译", true, None::<&str>)
        .map_err(|e| format!("Failed to build tray Open item: {}", e))?;
    let config = current_config(app);
    let aura_mode_supported = capabilities::automatic_clipboard_supported();
    let aura_mode_item = CheckMenuItem::with_id(
        app,
        TRAY_AURA_MODE_ID,
        "自动翻译",
        aura_mode_supported,
        config.aura_mode_enabled,
        None::<&str>,
    )
    .map_err(|e| format!("Failed to build tray Aura mode item: {}", e))?;
    let actions_separator = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("Failed to build tray separator: {}", e))?;

    let settings_item = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)
        .map_err(|e| format!("Failed to build tray Settings item: {}", e))?;
    let separator = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("Failed to build tray separator: {}", e))?;
    let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)
        .map_err(|e| format!("Failed to build tray Quit item: {}", e))?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &aura_mode_item,
            &actions_separator,
            &profiles_submenu,
            &settings_item,
            &separator,
            &quit_item,
        ],
    )
    .map_err(|e| format!("Failed to build tray menu: {}", e))
}

/// Applies the tray automatic-translation toggle through the same persistence path as
/// `save_config`, so the menu, the settings window, and the clipboard monitor cannot drift apart.
fn toggle_aura_mode_from_tray(app: &AppHandle) -> Result<(), String> {
    if !capabilities::automatic_clipboard_supported() {
        return Err("当前桌面会话不支持自动剪贴板翻译。".to_string());
    }
    let config_state = app.state::<ConfigState>();
    let profiles_state = app.state::<ProfilesState>();
    let old_config = config_state.read().unwrap().clone();
    let mut next_config = old_config.clone();
    next_config.aura_mode_enabled = !old_config.aura_mode_enabled;

    persist_config_and_sync(
        app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut next_config,
    )?;
    sync_tray_menu(app)
}

fn sync_tray_menu(app: &AppHandle) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return Ok(());
    };

    tray.set_menu(Some(build_tray_menu(app)?))
        .map_err(|e| format!("Failed to refresh the tray menu: {}", e))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn restore_previous_hotkey(app: &AppHandle, hotkey: &str) {
    match hotkey::parse_hotkey(hotkey) {
        Ok(shortcut) => {
            if let Err(e) = app.global_shortcut().register(shortcut) {
                emit_daemon_error(
                    app,
                    "hotkey-restore-failed",
                    format!(
                        "Failed to restore the previous hotkey '{}' after a rejected save: {}",
                        hotkey, e
                    ),
                    false,
                );
                register_fallback_hotkey(app);
            }
        }
        Err(e) => {
            emit_daemon_error(
                app,
                "hotkey-restore-parse-failed",
                format!(
                    "Failed to parse the previous hotkey '{}' after a rejected save: {}",
                    hotkey, e
                ),
                false,
            );
            register_fallback_hotkey(app);
        }
    }
}

fn build_tray(app: &AppHandle) -> Result<(), String> {
    let menu = build_tray_menu(app)?;

    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| "Default window icon is missing.".to_string())?;
    let tooltip = readiness::build_runtime_status(&current_config(app)).summary;

    let _tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .menu(&menu)
        .tooltip(tooltip)
        // The menu bar is the discoverable control surface: a left click opens the action menu
        // instead of silently recalling the last translation.
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            TRAY_OPEN_TRANSLATION_ID => {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    handle_tray_primary_action(app_handle).await;
                });
            }
            TRAY_AURA_MODE_ID => {
                if let Err(err) = toggle_aura_mode_from_tray(app) {
                    emit_daemon_error(app, "aura-mode-toggle-failed", err, true);
                }
            }
            "settings" => {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    show_settings_window(app_handle).await;
                });
            }
            "quit" => {
                app.exit(0);
            }
            id if id.starts_with("profile:") => {
                let app_handle = app.clone();
                let profile_id = id.trim_start_matches("profile:").to_string();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = activate_profile_by_id(&app_handle, &profile_id) {
                        emit_daemon_error(&app_handle, "profile-activate-failed", err, true);
                    }
                });
            }
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Up,
                ..
            } => {
                // Right click keeps the quick recall shortcut that left click used to provide.
                let app_handle = tray.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    handle_tray_primary_action(app_handle).await;
                });
            }
            _ => {}
        })
        .build(app)
        .map_err(|e| format!("Failed to build tray icon: {}", e))?;

    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn register_startup_hotkey(app: &AppHandle) {
    let state = app.state::<ConfigState>();
    let config = state.read().unwrap();

    match hotkey::parse_hotkey(&config.hotkey) {
        Ok(shortcut) => {
            if let Err(e) = app.global_shortcut().register(shortcut) {
                emit_daemon_error(
                    app,
                    "hotkey-register-failed",
                    format!(
                        "Failed to register startup hotkey '{}': {}. Falling back to {}.",
                        config.hotkey,
                        e,
                        hotkey::default_hotkey()
                    ),
                    true,
                );
                register_fallback_hotkey(app);
            }
        }
        Err(e) => {
            emit_daemon_error(
                app,
                "hotkey-parse-failed",
                format!(
                    "Failed to parse startup hotkey '{}': {}. Falling back to {}.",
                    config.hotkey,
                    e,
                    hotkey::default_hotkey()
                ),
                true,
            );
            register_fallback_hotkey(app);
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn register_fallback_hotkey(app: &AppHandle) {
    let fallback_hotkey = hotkey::default_hotkey();
    match hotkey::parse_hotkey(fallback_hotkey) {
        Ok(fallback) => {
            if let Err(e) = app.global_shortcut().register(fallback) {
                emit_daemon_error(
                    app,
                    "hotkey-fallback-register-failed",
                    format!(
                        "Failed to register {} fallback hotkey: {}",
                        fallback_hotkey, e
                    ),
                    false,
                );
            }
        }
        Err(e) => {
            emit_daemon_error(
                app,
                "hotkey-fallback-parse-failed",
                format!(
                    "Failed to parse {} fallback hotkey: {}",
                    fallback_hotkey, e
                ),
                false,
            );
        }
    }
}

/// Single hotkey entry point for both automatic and manual modes.
///
/// The decision itself lives in `interaction::decide_hotkey` so it stays portable and testable.
/// `Collapse` and `Recall` deliberately never reach `trigger_translation`, which is what makes
/// "press again to recall or hide" hold without re-issuing a paid request.
async fn handle_hotkey_pressed(app: AppHandle) {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    let config = current_config(&app);
    if should_show_guest_trial(&app, &config) {
        show_guest_trial_window(app).await;
        return;
    }
    let existing_window = match ensure_window(&app, TRANSLATION_WINDOW_LABEL) {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };

    let clipboard_text = app.clipboard().read_text().unwrap_or_default();
    let trimmed = clipboard_text.trim().to_string();
    let ready = interaction::is_ready(&config);
    let candidate_identity = interaction::RequestIdentity::from_config(&trimmed, &config);

    // A blank clipboard opens the editor without reserving a request or replacing any pending
    // translation. Non-empty input keeps its reservation between decision and dispatch.
    let matches_last_request = if ready && !trimmed.is_empty() {
        match reserve_request_identity(&app, candidate_identity.clone()).await {
            Ok(outcome) => outcome == interaction::ReservationOutcome::AlreadyInFlight,
            Err(err) => {
                emit_daemon_error(&app, "request-reservation-failed", err, true);
                return;
            }
        }
    } else {
        false
    };

    let outcome = interaction::decide_hotkey(interaction::HotkeyContext {
        window_visible: matches!(existing_window.is_visible(), Ok(true)),
        clipboard_empty: trimmed.is_empty(),
        ready,
        matches_last_request,
    });

    match outcome {
        interaction::HotkeyOutcome::Unavailable => {
            show_settings_window(app).await;
        }
        interaction::HotkeyOutcome::ShowEmptyState => {
            show_empty_translation_window(app).await;
        }
        interaction::HotkeyOutcome::Collapse => {
            // Collapsing must not cancel in-flight work: the request finishes quietly.
            invalidate_translation_blur(&existing_window);
            let _ = existing_window.hide();
        }
        interaction::HotkeyOutcome::Recall => {
            show_existing_translation_window(app).await;
        }
        interaction::HotkeyOutcome::TranslateNew => {
            // `trigger_translation` releases the reservation itself if the request never reaches
            // the frontend.
            trigger_translation(app, trimmed, candidate_identity).await;
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Captured first so cold-start traces measure from process entry, not from builder setup.
    let process_start = ProcessStart(Instant::now());
    let http_client = translate::build_http_client();
    let cancel_registry: CancellationRegistry = Arc::new(Mutex::new(HashMap::new()));
    let (mut config, config_load_issues) = AppConfig::load_with_issues();
    if !capabilities::automatic_clipboard_supported() {
        config.aura_mode_enabled = false;
    }
    let (history, history_load_issues) = history::TranslationHistoryStore::load_with_issues();
    let (profiles, profiles_load_issues) = profiles::TranslationProfilesStore::load_with_issues();
    let startup_load_issues = StartupLoadIssues {
        config: config_load_issues,
        profiles: profiles_load_issues,
        history: history_load_issues,
    };
    let config_state: ConfigState = Arc::new(RwLock::new(config));
    let history_state: HistoryState = Arc::new(Mutex::new(history));
    let profiles_state: ProfilesState = Arc::new(RwLock::new(profiles));
    let readiness_state: ReadinessState = Arc::new(RwLock::new(ReadinessProbeCache::default()));
    let ui_ready_state: UiReadyState = Arc::new(RwLock::new(HashSet::new()));
    let runtime_state: RuntimeState = Arc::new(Mutex::new(AppRuntimeState::default()));

    let mut builder = tauri::Builder::default()
        .manage(http_client)
        .manage(guest_trial::GuestTrial::from_environment())
        .manage(cancel_registry)
        .manage(config_state.clone())
        .manage(history_state)
        .manage(profiles_state)
        .manage(readiness_state)
        .manage(ui_ready_state)
        .manage(TranslationWindowGeneration::default())
        .manage(runtime_state)
        .manage(Arc::new(tokio::sync::Notify::new()))
        .manage(ProcessStart(process_start.0))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if capabilities::native_shortcuts_supported() {
        builder = builder.plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let app_handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            handle_hotkey_pressed(app_handle).await;
                        });
                    }
                })
                .build(),
        );
    }

    builder
        .invoke_handler(tauri::generate_handler![
            get_config,
            get_provider_defaults,
            get_system_capabilities,
            load_provider_api_key,
            get_translation_profiles,
            create_translation_profile,
            rename_translation_profile,
            activate_translation_profile,
            delete_translation_profile,
            get_translation_history,
            delete_translation_history_entry,
            clear_translation_history,
            replay_translation_history_entry,
            get_runtime_status,
            probe_provider,
            mark_ui_ready,
            save_config,
            complete_setup,
            release_request_reservation,
            save_window_placement,
            realign_translation_window,
            open_translation_editor,
            start_new_translation,
            open_translation_settings,
            dismiss_translation_window,
            hide_translation_on_blur,
            read_translation_clipboard,
            copy_result_to_clipboard,
            guest_trial::get_guest_trial_status,
            guest_trial::guest_trial_translate,
            translate::translate_text,
            translate::trial_translate,
            translate::cancel_translate
        ])
        .setup(move |app| {
            trace_ui_event(app.app_handle(), "setup-start");

            if let Err(err) = initialize_profiles_and_secrets(app.app_handle()) {
                #[cfg(target_os = "linux")]
                {
                    eprintln!("[aura][secrets] {err}");
                    notify_shell_background(
                        app.app_handle(),
                        "Aura 系统凭据",
                        err.clone(),
                        &[SETTINGS_WINDOW_LABEL, TRANSLATION_WINDOW_LABEL],
                    );
                }
                emit_daemon_error(app.app_handle(), "secret-storage-init-failed", err, true);
            }

            let startup_config = current_config(app.app_handle());
            emit_startup_load_issues(app.app_handle(), &startup_load_issues);

            #[cfg(target_os = "linux")]
            let tray_host = linux_desktop::has_tray_host();
            #[cfg(not(target_os = "linux"))]
            let tray_host = true;
            let tray_ready = tray_host
                && match build_tray(app.app_handle()) {
                    Ok(()) => true,
                    Err(err) => {
                        emit_daemon_error(app.app_handle(), "tray-build-failed", err, false);
                        false
                    }
                };
            #[cfg(target_os = "linux")]
            app.manage(linux_desktop::TrayAvailable(tray_ready));
            if tray_ready {
                trace_ui_event(app.app_handle(), "tray-ready");
            }

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if capabilities::native_shortcuts_supported() {
                register_startup_hotkey(app.app_handle());
            }

            if capabilities::automatic_clipboard_supported() {
                clipboard_monitor::spawn(app.app_handle());
            }

            if should_show_guest_trial(app.app_handle(), &startup_config) {
                let app_handle = app.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    show_guest_trial_window(app_handle).await;
                });
            } else if should_show_settings_on_startup(&startup_config)
                || (cfg!(target_os = "linux") && !tray_ready)
            {
                let app_handle = app.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    show_settings_window(app_handle).await;
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, _event| {
            #[cfg(target_os = "linux")]
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = _event
            {
                if linux_desktop::tray_available(_app) {
                    api.prevent_exit();
                }
            }
        });
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod startup_tests {
    use super::should_show_settings_on_startup;
    use crate::config::AppConfig;

    #[test]
    fn shows_settings_on_first_launch() {
        let config = AppConfig::default();
        assert!(!config.setup_completed);
        assert!(should_show_settings_on_startup(&config));
    }

    #[test]
    fn hides_startup_settings_after_setup_completes() {
        let mut config = AppConfig::default();
        config.api_key = "sk-test".to_string();
        config.settings_window_placement = Some(crate::config::WindowPlacement {
            x: 120.0,
            y: 160.0,
            width: Some(480.0),
            height: Some(680.0),
            monitor: Some("Built-in".to_string()),
        });
        config.setup_completed = true;

        assert!(!should_show_settings_on_startup(&config));
    }

    #[test]
    fn reopens_setup_when_a_configured_user_never_finished_onboarding() {
        // Window placement is not evidence of a finished setup: someone can move the window and
        // still quit before entering a credential.
        let mut config = AppConfig::default();
        config.settings_window_placement = Some(crate::config::WindowPlacement {
            x: 120.0,
            y: 160.0,
            width: Some(480.0),
            height: Some(680.0),
            monitor: Some("Built-in".to_string()),
        });

        assert!(should_show_settings_on_startup(&config));
    }
}

#[cfg(test)]
mod translation_runtime_tests {
    use super::{AppConfig, TranslationRuntimeState};
    use crate::interaction::{RequestIdentity, ReservationOutcome};

    #[test]
    fn replacing_the_result_with_an_empty_editor_keeps_pending_work_reserved() {
        let config = AppConfig::default();
        let displayed = RequestIdentity::from_config("Finished translation", &config);
        let pending = RequestIdentity::from_config("Preparing translation", &config);
        let mut state = TranslationRuntimeState {
            last_request_identity: Some(displayed.clone()),
            ..Default::default()
        };

        assert_eq!(state.reserve(displayed.clone()), ReservationOutcome::AlreadyInFlight);
        assert_eq!(state.reserve(pending.clone()), ReservationOutcome::Reserved);

        state.discard_displayed_request();

        assert_eq!(state.reserve(pending), ReservationOutcome::AlreadyInFlight);
        assert_eq!(state.reserve(displayed), ReservationOutcome::Reserved);
    }
}

#[cfg(test)]
mod p2_tests {
    use super::resolve_history_replay_api_key;
    use crate::config::{ApiKeyStorage, AppConfig, Provider};
    use crate::history::{TranslationHistoryEntry, TranslationHistoryStatus};
    use crate::profiles::{TranslationProfile, TranslationProfilesStore};

    #[test]
    fn history_replay_uses_original_plaintext_profile_key_without_activation() {
        let active_config = AppConfig::default();
        let entry = TranslationHistoryEntry {
            id: "history-1".to_string(),
            source_text: "hello".to_string(),
            translated_text: "你好".to_string(),
            error_message: None,
            source_lang: "English".to_string(),
            target_lang: "Chinese".to_string(),
            provider: Provider::OpenRouter,
            model: "mistral".to_string(),
            api_base_url: "https://openrouter.ai/api".to_string(),
            profile_id: Some("archived-openrouter".to_string()),
            usage: None,
            status: TranslationHistoryStatus::Success,
            created_at_ms: 1,
        };
        let profiles = TranslationProfilesStore {
            active_profile_id: active_config.active_profile_id.clone(),
            profiles: vec![TranslationProfile {
                id: "archived-openrouter".to_string(),
                name: "Archived OpenRouter".to_string(),
                api_key: "sk-original".to_string(),
                api_key_storage: ApiKeyStorage::PlaintextFallback,
                model: "mistral".to_string(),
                source_lang: "English".to_string(),
                target_lang: "Chinese".to_string(),
                provider: Provider::OpenRouter,
                api_base_url: "https://openrouter.ai/api".to_string(),
                available_models: vec!["mistral".to_string()],
            }],
        };

        assert_eq!(
            resolve_history_replay_api_key(&entry, &profiles).unwrap(),
            "sk-original"
        );
        assert_eq!(profiles.active_profile_id, active_config.active_profile_id);
    }
}
