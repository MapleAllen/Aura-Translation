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
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tauri::{
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, State,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::{oneshot, watch, Mutex};
use translate::{CancellationRegistry, RegisteredTranslation};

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
type RuntimeState = Arc<Mutex<AppRuntimeState>>;

#[derive(Default)]
struct SettingsMutationState(Mutex<u64>);

#[derive(Serialize)]
struct SettingsSnapshot {
    config: AppConfig,
    revision: u64,
    profiles: profiles::TranslationProfilesStore,
    runtime_status: readiness::RuntimeStatus,
}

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
struct UiReadyState {
    creation: Mutex<()>,
    windows: RwLock<HashMap<String, Arc<WindowState>>>,
    automatic_clipboard_resume: AtomicU64,
}

#[derive(Clone, Copy, Default)]
struct WindowReadiness {
    ready: bool,
    destroyed: bool,
    dismissals: u64,
    automatic_clipboard_blocked: bool,
    automatic_clipboard_revision: u64,
    automatic_clipboard_blocked_at: u64,
}

impl WindowReadiness {
    fn set_automatic_clipboard_blocked(&mut self, blocked: bool, revision: u64) -> Option<bool> {
        if revision <= self.automatic_clipboard_revision {
            return None;
        }

        // The frontend publishes transitions only. A gap can include a whole protected
        // interval, even if its latest native state is still unblocked.
        let missed_transition = revision - self.automatic_clipboard_revision > 1;
        let changed = self.automatic_clipboard_blocked != blocked;
        self.automatic_clipboard_blocked = blocked;
        self.automatic_clipboard_revision = revision;
        if blocked || missed_transition {
            self.automatic_clipboard_blocked_at = revision;
        }
        (changed || missed_transition).then_some(blocked)
    }
}

struct WindowState {
    readiness: watch::Sender<WindowReadiness>,
    requests: CancellationRegistry,
}

impl Default for WindowState {
    fn default() -> Self {
        let (readiness, _) = watch::channel(WindowReadiness::default());
        Self {
            readiness,
            requests: CancellationRegistry::default(),
        }
    }
}

impl WindowState {
    fn close(&self) {
        self.readiness.send_modify(|state| state.destroyed = true);
        self.requests.close();
    }
}

#[derive(Clone)]
struct WindowLifetime {
    window: Arc<WindowState>,
    dismissals: u64,
}

impl WindowLifetime {
    fn new(window: Arc<WindowState>) -> Self {
        let dismissals = window.readiness.borrow().dismissals;
        Self { window, dismissals }
    }

    fn accepts_handoff(&self) -> bool {
        let state = self.window.readiness.borrow();
        !state.destroyed && state.dismissals == self.dismissals
    }

    fn same_window(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.window, &other.window)
    }

    async fn wait_until_ready(&self) -> bool {
        let mut readiness = self.window.readiness.subscribe();
        loop {
            let state = *readiness.borrow_and_update();
            if state.destroyed || state.dismissals != self.dismissals {
                return false;
            }
            if state.ready {
                return true;
            }
            if readiness.changed().await.is_err() {
                return false;
            }
        }
    }
}

fn current_window_lifetime(window: &WebviewWindow) -> Option<WindowLifetime> {
    let state = window
        .app_handle()
        .state::<UiReadyState>()
        .windows
        .read()
        .unwrap()
        .get(window.label())
        .cloned()?;
    // Looking up by label only could return a replacement's state for an old IPC sender.
    // Query the sender's actual native dispatcher after taking the snapshot.
    window.is_visible().ok()?;
    Some(WindowLifetime::new(state))
}

fn translation_window_lifetime(window: &WebviewWindow) -> Option<WindowLifetime> {
    if window.label() == TRANSLATION_WINDOW_LABEL {
        current_window_lifetime(window)
    } else {
        None
    }
}

struct WindowHandoff {
    window: WebviewWindow,
    lifetime: WindowLifetime,
}

#[derive(Clone)]
struct DispatchTicket {
    id: u32,
    active: Arc<AtomicBool>,
    automatic_clipboard_revision: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DispatchOrigin {
    Explicit,
    Automatic(u64),
}

impl DispatchTicket {
    fn is_automatic(&self) -> bool {
        self.automatic_clipboard_revision.is_some()
    }

    fn can_dispatch(&self, lifetime: &WindowLifetime) -> bool {
        self.active.load(Ordering::SeqCst)
            && lifetime.accepts_handoff()
            && self.automatic_clipboard_revision.is_none_or(|revision| {
                let state = lifetime.window.readiness.borrow();
                !state.automatic_clipboard_blocked
                    && state.automatic_clipboard_blocked_at == revision
            })
    }
}

struct PendingDispatch {
    identity: interaction::RequestIdentity,
    lifetime: WindowLifetime,
    ticket: DispatchTicket,
}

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
async fn reserve_request_identity(
    app: &AppHandle,
    identity: interaction::RequestIdentity,
    lifetime: &WindowLifetime,
    origin: DispatchOrigin,
) -> Result<Option<DispatchTicket>, String> {
    let runtime = app
        .try_state::<RuntimeState>()
        .ok_or_else(|| "runtime state is unavailable".to_string())?
        .inner()
        .clone();

    let mut state = runtime.lock().await;
    if let DispatchOrigin::Automatic(observed_resume) = origin {
        if app
            .state::<UiReadyState>()
            .automatic_clipboard_resume
            .load(Ordering::SeqCst)
            != observed_resume
        {
            return Ok(None);
        }
    }
    let text = identity.text.clone();
    let ticket = state.translation.reserve(identity, lifetime, origin);
    if let (DispatchOrigin::Automatic(observed_resume), Some(ticket)) = (origin, ticket.as_ref()) {
        // A full block-and-resume can land while reserve takes the per-window revision.
        if app
            .state::<UiReadyState>()
            .automatic_clipboard_resume
            .load(Ordering::SeqCst)
            != observed_resume
        {
            state.translation.release(ticket.id);
            return Ok(None);
        }
    }
    if ticket.is_some() && origin == DispatchOrigin::Explicit {
        state.clipboard.last_dispatched_text = Some(text);
    }
    Ok(ticket)
}

/// Releases a reservation whose request was never handed to the translator.
///
/// `trigger_translation` can fail after reserving — an unavailable window or a frontend handshake
/// timeout. Without this release, the next hotkey press would treat a request that never reached
/// the provider as an existing result and collapse instead of translating.
async fn clear_pending_dispatch(app: &AppHandle, dispatch_id: u32) {
    let Some(runtime) = app.try_state::<RuntimeState>() else {
        return;
    };
    let runtime = runtime.inner().clone();

    let mut state = runtime.lock().await;
    state.translation.release(dispatch_id);
}

/// Records the identity of the request that is actually being dispatched.
///
/// Called from `translate_text`, the one boundary every request passes through: the hotkey, the
/// clipboard monitor, an in-window draft re-translation, and a history replay. Reserving here
/// rather than at the hotkey or monitor entry means the stored identity always describes a request
/// that was really sent.
async fn record_request_identity(
    app: &AppHandle,
    lifetime: WindowLifetime,
    registration: &RegisteredTranslation<'_>,
    identity: interaction::RequestIdentity,
    dispatch_id: Option<u32>,
) -> Result<bool, String> {
    let runtime = app
        .try_state::<RuntimeState>()
        .ok_or_else(|| "runtime state is unavailable".to_string())?
        .inner()
        .clone();

    let mut state = runtime.lock().await;
    Ok(registration
        .while_active(|| {
            let text = identity.text.clone();
            match state.translation.record(identity, dispatch_id, lifetime) {
                Some(true) => {
                    state.clipboard.last_dispatched_text = Some(text);
                    true
                }
                Some(false) => true,
                None => false,
            }
        })
        .unwrap_or(false))
}

/// Releases a reservation whose request the frontend decided not to dispatch.
///
/// A successful `emit` only proves the event was handed to the webview. The frontend can still
/// abandon the request before calling `translate_text` — it reloads its configuration first and
/// returns early if that fails. Without an explicit release the reservation would outlive the
/// request it was guarding, and the next press for that text would collapse instead of translating.
#[tauri::command]
async fn release_request_reservation(app: AppHandle, dispatch_id: u32) {
    clear_pending_dispatch(&app, dispatch_id).await;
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
    last_request_identity: Option<(interaction::RequestIdentity, WindowLifetime)>,
    /// Identity reserved for a dispatch that is still being prepared. Keeping it separate from
    /// `last_request_identity` means a dispatch that never reaches the translator is not mistaken
    /// for an existing result.
    pending: Option<PendingDispatch>,
    next_dispatch_id: u32,
}

impl TranslationRuntimeState {
    fn reserve(
        &mut self,
        identity: interaction::RequestIdentity,
        lifetime: &WindowLifetime,
        origin: DispatchOrigin,
    ) -> Option<DispatchTicket> {
        let automatic_clipboard_revision = match origin {
            DispatchOrigin::Explicit => None,
            DispatchOrigin::Automatic(_) => {
                let readiness = lifetime.window.readiness.borrow();
                if readiness.automatic_clipboard_blocked {
                    return None;
                }
                Some(readiness.automatic_clipboard_blocked_at)
            }
        };
        let pending = self.pending.as_ref().filter(|pending| {
            pending.lifetime.same_window(lifetime) && pending.ticket.can_dispatch(&pending.lifetime)
        });
        let pending_automatic_id = pending
            .filter(|pending| pending.ticket.is_automatic())
            .map(|pending| pending.ticket.id);
        if automatic_clipboard_revision.is_some()
            && pending.is_some()
            && pending_automatic_id.is_none()
        {
            return None;
        }

        if interaction::reserve_identity(
            pending
                .filter(|pending| {
                    automatic_clipboard_revision.is_some() || !pending.ticket.is_automatic()
                })
                .map(|pending| &pending.identity),
            self.last_request_identity
                .as_ref()
                .filter(|(_, previous)| {
                    previous.same_window(lifetime) && !previous.window.readiness.borrow().destroyed
                })
                .map(|(identity, _)| identity),
            &identity,
        ) == interaction::ReservationOutcome::AlreadyInFlight
        {
            if origin == DispatchOrigin::Explicit {
                if let Some(dispatch_id) = pending_automatic_id {
                    self.release(dispatch_id);
                }
            }
            return None;
        }
        if let Some(pending) = self.pending.take() {
            pending.ticket.active.store(false, Ordering::SeqCst);
        }
        self.next_dispatch_id += 1;
        let ticket = DispatchTicket {
            id: self.next_dispatch_id,
            active: Arc::new(AtomicBool::new(true)),
            automatic_clipboard_revision,
        };
        self.pending = Some(PendingDispatch {
            identity,
            lifetime: lifetime.clone(),
            ticket: ticket.clone(),
        });
        Some(ticket)
    }

    fn release(&mut self, dispatch_id: u32) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.ticket.id == dispatch_id)
        {
            if let Some(pending) = self.pending.take() {
                pending.ticket.active.store(false, Ordering::SeqCst);
            }
        }
    }

    fn record(
        &mut self,
        identity: interaction::RequestIdentity,
        dispatch_id: Option<u32>,
        lifetime: WindowLifetime,
    ) -> Option<bool> {
        if !lifetime.accepts_handoff() {
            return None;
        }
        let mut automatic = false;
        if let Some(pending) = self
            .pending
            .as_ref()
            .filter(|pending| pending.lifetime.same_window(&lifetime))
        {
            if let Some(dispatch_id) = dispatch_id {
                if pending.ticket.id != dispatch_id
                    || !pending.ticket.can_dispatch(&pending.lifetime)
                {
                    return None;
                }
                automatic = pending.ticket.is_automatic();
                self.release(dispatch_id);
            } else if pending.ticket.is_automatic() {
                self.release(pending.ticket.id);
            }
        } else if dispatch_id.is_some() {
            return None;
        }
        self.last_request_identity = Some((identity, lifetime));
        Some(automatic)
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
async fn get_settings_snapshot(
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
) -> Result<SettingsSnapshot, String> {
    let revision = mutations.0.lock().await;
    Ok(settings_snapshot(&state, &profiles_state, *revision))
}

fn settings_snapshot(
    state: &ConfigState,
    profiles_state: &ProfilesState,
    revision: u64,
) -> SettingsSnapshot {
    let config = state.read().unwrap().clone();
    let runtime_status = readiness::build_runtime_status(&config);
    SettingsSnapshot {
        config,
        revision,
        profiles: profiles_state.read().unwrap().snapshot(),
        runtime_status,
    }
}

fn require_current_settings(
    current: &AppConfig,
    proposed: &AppConfig,
    revision: u64,
    expected_revision: u64,
) -> Result<(), String> {
    if revision != expected_revision || current.active_profile_id != proposed.active_profile_id {
        return Err("settings_conflict".to_string());
    }
    Ok(())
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
async fn create_translation_profile(
    app: AppHandle,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    config: AppConfig,
    name: String,
    expected_revision: u64,
) -> Result<SettingsSnapshot, String> {
    let mut revision = mutations.0.lock().await;
    let old_config = config_state.read().unwrap().clone();
    require_current_settings(&old_config, &config, *revision, expected_revision)?;
    let mut next_profiles = profiles_state.read().unwrap().snapshot();
    let mut next_config = old_config.clone();
    next_profiles.create_and_activate(name.trim(), &config, &mut next_config)?;
    persist_config_and_sync(
        &app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut next_config,
        &mut revision,
        Some(next_profiles),
    )?;
    Ok(settings_snapshot(&config_state, &profiles_state, *revision))
}

#[tauri::command]
async fn rename_translation_profile(
    app: AppHandle,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    profile_id: String,
    name: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    let mut revision = mutations.0.lock().await;
    let renamed = {
        let mut profiles = profiles_state.write().unwrap();
        let mut renamed = profiles.snapshot();
        renamed.rename(&profile_id, name.trim())?;
        *profiles = renamed.snapshot();
        renamed
    };
    *revision += 1;
    let config = config_state.read().unwrap().clone();
    emit_config_updated(&app, &config);
    refresh_tray_menu(&app);
    Ok(renamed)
}

#[tauri::command]
async fn activate_translation_profile(
    app: AppHandle,
    profile_id: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    activate_profile_by_id(&app, &profile_id).await
}

#[tauri::command]
async fn delete_translation_profile(
    app: AppHandle,
    config_state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    profile_id: String,
) -> Result<profiles::TranslationProfilesStore, String> {
    let mut revision = mutations.0.lock().await;
    let old_config = config_state.read().unwrap().clone();
    let mut next_config = old_config.clone();
    let mut next_profiles = profiles_state.read().unwrap().snapshot();
    next_profiles.delete(&profile_id, &mut next_config)?;
    secrets::hydrate_api_key(&mut next_config)?;
    persist_config_and_sync(
        &app,
        &config_state,
        &profiles_state,
        &old_config,
        &mut next_config,
        &mut revision,
        Some(next_profiles),
    )?;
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
        match prepare_reserved_translation(&app, identity, DispatchOrigin::Explicit).await {
            Ok(Some((window, ticket))) => {
                trigger_translation(app, window, entry.source_text, ticket).await;
            }
            Ok(None) => {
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
    let api_base_url = if entry.api_base_url.trim().is_empty() {
        entry.provider.default_base_url()
    } else {
        entry.provider.canonical_base_url(&entry.api_base_url)
    };
    request_config.api_base_url = api_base_url.to_string();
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
fn mark_ui_ready(window: WebviewWindow) {
    let actual = window.clone();
    let _ = window.run_on_main_thread(move || {
        if update_live_window(&actual, |state| state.ready = true) {
            trace_ui_event(actual.app_handle(), &format!("ui-ready:{}", actual.label()));
        }
    });
}

/// The active WebView owns editor protection, including edits kept in a hidden window.
#[tauri::command]
async fn set_automatic_clipboard_blocked(
    window: WebviewWindow,
    blocked: bool,
    revision: u64,
) -> Result<(), String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Ok(());
    }
    let actual = window.clone();
    let (sender, receiver) = oneshot::channel();
    window
        .run_on_main_thread(move || {
            let app = actual.app_handle();
            let mut transition = None;
            update_live_window(&actual, |readiness| {
                transition = readiness.set_automatic_clipboard_blocked(blocked, revision);
                if transition == Some(false) {
                    mark_automatic_clipboard_resumed(app);
                }
            });
            if transition.is_some() {
                app.state::<Arc<tokio::sync::Notify>>().notify_one();
            }
            let _ = sender.send(());
        })
        .map_err(|error| error.to_string())?;
    receiver
        .await
        .map_err(|_| "Failed to update the automatic clipboard guard.".to_owned())
}

fn mark_automatic_clipboard_resumed(app: &AppHandle) {
    app.state::<UiReadyState>()
        .automatic_clipboard_resume
        .fetch_add(1, Ordering::SeqCst);
}

fn automatic_clipboard_guard(app: &AppHandle) -> (bool, u64) {
    let state = app.state::<UiReadyState>();
    let windows = state.windows.read().unwrap();
    let readiness = windows
        .get(TRANSLATION_WINDOW_LABEL)
        .map(|window| window.readiness.borrow());
    (
        readiness
            .as_ref()
            .is_some_and(|state| state.automatic_clipboard_blocked),
        state.automatic_clipboard_resume.load(Ordering::SeqCst),
    )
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

    let mut current = state.write().unwrap();
    let mut next = current.clone();
    match kind {
        WindowPlacementKind::Settings => next.settings_window_placement = Some(placement),
        WindowPlacementKind::PinnedTranslation => {
            next.pinned_translation_placement = Some(placement)
        }
    }
    next.save()?;
    *current = next;
    Ok(())
}

/// Run the sample against the saved profile and only finish setup while it still matches.
#[tauri::command]
async fn trial_translate(
    state: State<'_, ConfigState>,
    client: State<'_, reqwest::Client>,
    config: AppConfig,
) -> Result<translate::TrialTranslationResult, String> {
    let saved = state.read().unwrap().clone();
    if !same_trial_config(&saved, &config) {
        return Ok(translate::TrialTranslationResult::config_changed());
    }

    let result = translate::translate_setup_sample(&client, &saved).await;

    let mut current = state.write().unwrap();
    if !same_trial_config(&current, &saved) {
        return Ok(translate::TrialTranslationResult::config_changed());
    }
    if result.ok && !current.setup_completed {
        let mut completed = current.clone();
        completed.setup_completed = true;
        completed.save()?;
        *current = completed;
    }
    Ok(result)
}

fn same_trial_config(saved: &AppConfig, expected: &AppConfig) -> bool {
    saved.active_profile_id == expected.active_profile_id
        && saved.provider == expected.provider
        && saved.provider.canonical_base_url(&saved.api_base_url)
            == expected.provider.canonical_base_url(&expected.api_base_url)
        && saved.model.trim() == expected.model.trim()
        && saved.source_lang == expected.source_lang
        && saved.target_lang == expected.target_lang
        && (!saved.provider.requires_api_key() || saved.api_key.trim() == expected.api_key.trim())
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
async fn save_config(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    config: AppConfig,
    expected_revision: u64,
) -> Result<SettingsSnapshot, String> {
    let mut revision = mutations.0.lock().await;
    let old_config = state.read().unwrap().clone();
    require_current_settings(&old_config, &config, *revision, expected_revision)?;
    let old_hotkey = old_config.hotkey.clone();
    let mut next_config = config;

    if !capabilities::native_shortcuts_supported() {
        next_config.hotkey.clone_from(&old_hotkey);
    }
    if old_hotkey == next_config.hotkey {
        persist_config_and_sync(
            &app,
            &state,
            &profiles_state,
            &old_config,
            &mut next_config,
            &mut revision,
            None,
        )?;
        return Ok(settings_snapshot(&state, &profiles_state, *revision));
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

    if let Err(e) = persist_config_and_sync(
        &app,
        &state,
        &profiles_state,
        &old_config,
        &mut next_config,
        &mut revision,
        None,
    ) {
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

    emit_hotkey_registered(&app, &next_config.hotkey);
    Ok(settings_snapshot(&state, &profiles_state, *revision))
}

#[tauri::command]
#[cfg(any(target_os = "android", target_os = "ios"))]
async fn save_config(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    mut config: AppConfig,
    expected_revision: u64,
) -> Result<SettingsSnapshot, String> {
    let mut revision = mutations.0.lock().await;
    require_current_settings(
        &state.read().unwrap(),
        &config,
        *revision,
        expected_revision,
    )?;
    commit_profile_config(&state, &profiles_state, &mut config, &mut revision, None)?;
    publish_config_update(&app, &config);
    Ok(settings_snapshot(&state, &profiles_state, *revision))
}

fn persist_config_and_sync(
    app: &AppHandle,
    state: &ConfigState,
    profiles_state: &ProfilesState,
    old_config: &AppConfig,
    config: &mut AppConfig,
    revision: &mut u64,
    next_profiles: Option<profiles::TranslationProfilesStore>,
) -> Result<(), String> {
    if !capabilities::automatic_clipboard_supported() {
        config.aura_mode_enabled = false;
    }
    secrets::persist_api_key(config, old_config)?;
    commit_profile_config(state, profiles_state, config, revision, next_profiles)?;
    secrets::remove_replaced_system_key(config, old_config);
    invalidate_readiness_probe_cache(app.state::<ReadinessState>().inner());
    publish_config_update(app, config);
    Ok(())
}

fn commit_profile_config(
    state: &ConfigState,
    profiles_state: &ProfilesState,
    config: &mut AppConfig,
    revision: &mut u64,
    next_profiles: Option<profiles::TranslationProfilesStore>,
) -> Result<(), String> {
    let mut current = state.write().unwrap();
    let mut profiles = profiles_state.write().unwrap();
    let mut next_profiles = next_profiles.unwrap_or_else(|| profiles.snapshot());
    preserve_runtime_config_fields(config, &current);
    config.save()?;
    if let Err(error) = next_profiles.sync_active_profile_from_config(config) {
        if let Err(restore_error) = current.save() {
            return Err(format!(
                "{error} Unable to restore the previous configuration: {restore_error}"
            ));
        }
        return Err(error);
    }
    *profiles = next_profiles;
    *current = config.clone();
    *revision += 1;
    Ok(())
}

fn preserve_runtime_config_fields(config: &mut AppConfig, current: &AppConfig) {
    config.setup_completed = current.setup_completed;
    config.settings_window_placement = current.settings_window_placement.clone();
    config.pinned_translation_placement = current.pinned_translation_placement.clone();
}

fn persist_global_config_change(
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

fn publish_config_update(app: &AppHandle, config: &AppConfig) {
    sync_existing_windows(app, config);
    emit_config_updated(app, config);
    // Wake the clipboard monitor so a paused/resumed automatic mode takes effect immediately
    // instead of waiting for the next poll period.
    app.state::<Arc<tokio::sync::Notify>>().notify_waiters();
    if let Err(error) = sync_tray_runtime_status(app, config) {
        emit_daemon_error(app, "tray-config-sync-failed", error, true);
    }
    refresh_tray_menu(app);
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
        config.provider.canonical_base_url(&config.api_base_url),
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

async fn ensure_window(app: &AppHandle, label: &str) -> Result<WindowHandoff, String> {
    let state = app.state::<UiReadyState>();
    let _creation = state.creation.lock().await;
    if let Some(window) = app.get_webview_window(label) {
        let window_state = state
            .windows
            .read()
            .unwrap()
            .get(label)
            .cloned()
            .ok_or_else(|| format!("Window state is missing for '{label}'."))?;
        return Ok(WindowHandoff {
            window,
            lifetime: WindowLifetime::new(window_state),
        });
    }

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == label)
        .ok_or_else(|| format!("Window config is missing for '{}'.", label))?;

    let builder = WebviewWindowBuilder::from_config(app, config)
        .map_err(|e| format!("Failed to prepare '{}' from config: {}", label, e))?;
    #[cfg(target_os = "linux")]
    let builder = if label == SETTINGS_WINDOW_LABEL && !linux_desktop::tray_available(app) {
        builder.skip_taskbar(false)
    } else {
        builder
    };
    let window_state = Arc::new(WindowState::default());
    state
        .windows
        .write()
        .unwrap()
        .insert(label.to_owned(), window_state.clone());
    let window = match builder.build() {
        Ok(window) => window,
        Err(error) => {
            state.windows.write().unwrap().remove(label);
            return Err(format!("Failed to build '{label}': {error}"));
        }
    };

    attach_window_event_forwarders(app, &window, window_state.clone());
    Ok(WindowHandoff {
        window,
        lifetime: WindowLifetime::new(window_state),
    })
}

fn attach_window_event_forwarders(
    app: &AppHandle,
    window: &WebviewWindow,
    window_state: Arc<WindowState>,
) {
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
            window_state.close();
            let state = app_handle.state::<UiReadyState>();
            let mut windows = state.windows.write().unwrap();
            if windows
                .get(&label)
                .is_some_and(|current| Arc::ptr_eq(current, &window_state))
            {
                if label == TRANSLATION_WINDOW_LABEL
                    && window_state.readiness.borrow().automatic_clipboard_blocked
                {
                    mark_automatic_clipboard_resumed(&app_handle);
                    app_handle.state::<Arc<tokio::sync::Notify>>().notify_one();
                }
                windows.remove(&label);
            }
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

/// Called on the GUI thread. The native dispatcher distinguishes the specific window even when
/// a replacement has the same label.
fn update_live_window(window: &WebviewWindow, update: impl FnOnce(&mut WindowReadiness)) -> bool {
    if window.is_visible().is_err() {
        return false;
    }
    if let Some(window_state) = window
        .app_handle()
        .state::<UiReadyState>()
        .windows
        .read()
        .unwrap()
        .get(window.label())
    {
        window_state.readiness.send_modify(update);
        true
    } else {
        false
    }
}

impl WindowHandoff {
    async fn wait_until_ready(&self) -> Result<bool, String> {
        match tokio::time::timeout(Duration::from_secs(5), self.lifetime.wait_until_ready()).await {
            Ok(ready) => Ok(ready),
            Err(_) if !self.lifetime.accepts_handoff() => Ok(false),
            Err(_) => Err(format!(
                "Timed out waiting for '{}' to finish initializing.",
                self.window.label()
            )),
        }
    }

    async fn emit<S: Serialize + Clone + Send + 'static>(
        &self,
        event: &'static str,
        payload: S,
        ticket: Option<DispatchTicket>,
    ) -> Result<bool, String> {
        self.emit_when(event, payload, ticket, |_| true).await
    }

    async fn emit_when<S: Serialize + Clone + Send + 'static>(
        &self,
        event: &'static str,
        payload: S,
        ticket: Option<DispatchTicket>,
        accepts_visibility: fn(bool) -> bool,
    ) -> Result<bool, String> {
        let window = self.window.clone();
        let lifetime = self.lifetime.clone();
        let (sender, receiver) = oneshot::channel();
        self.window
            .run_on_main_thread(move || {
                // Check the native window and deliver the event in the same GUI turn.
                let result = if lifetime.accepts_handoff()
                    && window.is_visible().is_ok_and(accepts_visibility)
                    && ticket.is_none_or(|ticket| ticket.can_dispatch(&lifetime))
                {
                    window
                        .emit_to(
                            tauri::EventTarget::webview_window(window.label()),
                            event,
                            payload,
                        )
                        .map(|()| true)
                        .map_err(|error| error.to_string())
                } else {
                    Ok(false)
                };
                let _ = sender.send(result);
            })
            .map_err(|error| error.to_string())?;
        receiver
            .await
            .map_err(|_| "Failed to deliver the window event.".to_string())?
    }

    async fn show_for_automatic_clipboard(&self, ticket: DispatchTicket) -> Result<bool, String> {
        let window = self.window.clone();
        let lifetime = self.lifetime.clone();
        let (sender, receiver) = oneshot::channel();
        self.window
            .run_on_main_thread(move || {
                let result = if ticket.can_dispatch(&lifetime) && window.is_visible().is_ok() {
                    trace_ui_event(window.app_handle(), "window-show:translation");
                    show_and_focus_translation_window(&window)
                        .map(|()| true)
                        .map_err(|error| error.to_string())
                } else {
                    Ok(false)
                };
                let _ = sender.send(result);
            })
            .map_err(|error| error.to_string())?;
        receiver
            .await
            .map_err(|_| "Failed to show the automatic translation window.".to_owned())?
    }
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

#[derive(Clone, Serialize)]
struct ReservedTranslationPayload {
    text: String,
    dispatch_id: u32,
    automatic: bool,
}

async fn prepare_reserved_translation(
    app: &AppHandle,
    identity: interaction::RequestIdentity,
    origin: DispatchOrigin,
) -> Result<Option<(WindowHandoff, DispatchTicket)>, String> {
    let window = ensure_window(app, TRANSLATION_WINDOW_LABEL).await?;
    let ticket = reserve_request_identity(app, identity, &window.lifetime, origin).await?;
    Ok(ticket.map(|ticket| (window, ticket)))
}

/// Shows the reserved window and hands off the request once its listeners are ready.
async fn trigger_translation(
    app: AppHandle,
    handoff: WindowHandoff,
    clipboard_text: String,
    ticket: DispatchTicket,
) {
    if !ticket.can_dispatch(&handoff.lifetime) {
        clear_pending_dispatch(&app, ticket.id).await;
        return;
    }
    let window = &handoff.window;
    let config = current_config(&app);
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_new_request(window, &config, &runtime).await {
        if ticket.can_dispatch(&handoff.lifetime) {
            emit_daemon_error(&app, "translation-window-prepare-failed", err, true);
        }
    }

    if !ticket.can_dispatch(&handoff.lifetime) {
        clear_pending_dispatch(&app, ticket.id).await;
        return;
    }

    if ticket.is_automatic() {
        match handoff.show_for_automatic_clipboard(ticket.clone()).await {
            Ok(true) => {}
            outcome => {
                if let Err(error) = outcome {
                    if ticket.can_dispatch(&handoff.lifetime) {
                        emit_daemon_error(&app, "translation-window-show-failed", error, true);
                    }
                }
                clear_pending_dispatch(&app, ticket.id).await;
                return;
            }
        }
    } else {
        trace_ui_event(&app, "window-show:translation");
        let _ = show_and_focus_translation_window(window);
    }
    match handoff.wait_until_ready().await {
        Ok(true) => {}
        outcome => {
            if let Err(error) = outcome {
                if ticket.can_dispatch(&handoff.lifetime) {
                    emit_daemon_error(&app, "translation-window-ui-timeout", error, true);
                }
            }
            clear_pending_dispatch(&app, ticket.id).await;
            return;
        }
    }

    let dispatch_id = ticket.id;
    let payload = ReservedTranslationPayload {
        text: clipboard_text,
        dispatch_id,
        automatic: ticket.is_automatic(),
    };
    match handoff
        .emit("trigger-translate", payload, Some(ticket))
        .await
    {
        Ok(true) => {}
        Ok(false) => clear_pending_dispatch(&app, dispatch_id).await,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-emit-failed", err, true);
            clear_pending_dispatch(&app, dispatch_id).await;
        }
    }
}

async fn wait_for_window(app: &AppHandle, handoff: &WindowHandoff, error_code: &str) -> bool {
    match handoff.wait_until_ready().await {
        Ok(ready) => ready,
        Err(error) => {
            emit_daemon_error(app, error_code, error, true);
            false
        }
    }
}

async fn trigger_translation_with_override(app: AppHandle, payload: HistoryReplayPayload) {
    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };
    let window = &handoff.window;

    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) =
        prepare_translation_window_for_new_request(window, &current_config(&app), &runtime).await
    {
        emit_daemon_error(&app, "translation-window-prepare-failed", err, true);
    }

    trace_ui_event(&app, "window-show:translation");
    let _ = show_and_focus_translation_window(window);

    if !wait_for_window(&app, &handoff, "translation-window-ui-timeout").await {
        return;
    }

    let _ = handoff
        .emit("trigger-translate-with-override", payload, None)
        .await;
}

async fn show_existing_translation_window(app: AppHandle) {
    // Start of a recall, whether it came from the hotkey or the menu bar. Paired with
    // `window-shown:translation-recall` this yields the local recall latency; the absolute
    // timestamp alone is just process uptime and would grow the longer the user waits to press.
    trace_ui_event(&app, "recall-requested");

    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };
    let _ = recall_translation_window(&app, handoff).await;
}

async fn recall_translation_window(app: &AppHandle, handoff: WindowHandoff) -> Result<(), String> {
    let window = &handoff.window;

    let config = current_config(app);
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_recall(window, &config, &runtime).await {
        emit_daemon_error(app, "translation-window-recall-failed", err, true);
    }

    // Only a successful show produces a completion marker. Recording one regardless meant a
    // window that never appeared still contributed a fast, passing sample.
    match show_and_focus_translation_window(window) {
        Ok(()) => {
            trace_ui_event(app, "window-shown:translation-recall");
        }
        Err(err) => {
            let message = format!("Failed to show the translation window: {err}");
            emit_daemon_error(app, "translation-window-show-failed", message.clone(), true);
            return Err(message);
        }
    }

    if !wait_for_window(app, &handoff, "translation-window-ui-timeout").await
        || !handoff.emit("show-existing-translation", (), None).await?
    {
        return Err("翻译浮窗已关闭或未能完成初始化。".to_owned());
    }

    Ok(())
}

/// Opens the translation window in an empty, directly editable state.
///
/// This replaces the previous split behaviour where automatic mode recalled a stale window and
/// manual mode emitted a `hotkey-empty-clipboard` error. Both modes now land on one editable
/// empty state, matching the documented contract.
async fn show_empty_translation_window(app: AppHandle) {
    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };
    let window = &handoff.window;

    let config = current_config(&app);
    #[cfg(target_os = "linux")]
    if config.pinned_translation_placement.is_none() || !config.window_pinned {
        let _ = window.set_size(LogicalSize::new(
            DEFAULT_TRANSLATION_WIDTH,
            TRANSLATION_EDITOR_HEIGHT,
        ));
    }
    let runtime = app.state::<RuntimeState>().inner().clone();
    if let Err(err) = prepare_translation_window_for_recall(window, &config, &runtime).await {
        emit_daemon_error(&app, "translation-window-recall-failed", err, true);
    }

    if let Err(err) = show_and_focus_translation_window(window) {
        emit_daemon_error(
            &app,
            "translation-window-show-failed",
            err.to_string(),
            true,
        );
        return;
    }
    trace_ui_event(&app, "window-show:translation-empty");

    if !wait_for_window(&app, &handoff, "translation-window-ui-timeout").await {
        return;
    }

    if let Err(err) = handoff_empty_translation(&handoff, &runtime, false).await {
        emit_daemon_error(
            &app,
            "translation-window-emit-failed",
            err.to_string(),
            true,
        );
    }
}

#[derive(Clone, Serialize)]
struct EmptyTranslationPayload {
    preserve_position: bool,
}

async fn handoff_empty_translation(
    handoff: &WindowHandoff,
    runtime: &RuntimeState,
    preserve_position: bool,
) -> Result<(), String> {
    // The UI clears the current result on this event. Retire its identity under the reservation
    // lock after the handoff succeeds, so a later hotkey can translate the source again.
    // A pending translation keeps its reservation until its own dispatch or abandonment.
    let mut state = runtime.lock().await;
    if handoff
        .emit(
            "show-empty-translation",
            EmptyTranslationPayload { preserve_position },
            None,
        )
        .await?
    {
        state.translation.discard_displayed_request();
    }
    Ok(())
}

async fn show_guest_trial_window(app: AppHandle) {
    let first_open = app.get_webview_window(TRANSLATION_WINDOW_LABEL).is_none();
    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };
    let window = &handoff.window;
    if first_open {
        let _ = window.set_size(LogicalSize::new(GUEST_TRIAL_WIDTH, GUEST_TRIAL_HEIGHT));
        let _ = window.center();
    }
    #[cfg(target_os = "linux")]
    if !linux_desktop::tray_available(&app) {
        let _ = window.set_skip_taskbar(false);
    }

    if let Err(err) = show_and_focus_translation_window(window) {
        emit_daemon_error(
            &app,
            "translation-window-show-failed",
            err.to_string(),
            true,
        );
        return;
    }
    trace_ui_event(&app, "window-show:guest-trial");

    if !wait_for_window(&app, &handoff, "translation-window-ui-timeout").await {
        return;
    }
    let _ = handoff
        .emit(
            "show-guest-trial",
            app.state::<guest_trial::GuestTrial>().status(),
            None,
        )
        .await;
}

async fn show_settings_window(app: AppHandle) {
    let _ = show_settings_window_at(&app, None).await;
}

async fn show_settings_window_at(
    app: &AppHandle,
    provider_resume_draft: Option<bool>,
) -> Result<(), String> {
    let handoff = match ensure_window(app, SETTINGS_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(app, "settings-window-create-failed", err.clone(), false);
            return Err(err);
        }
    };
    let window = &handoff.window;

    let config = current_config(app);
    restore_settings_window(window, &config);
    if let Err(err) = window.show() {
        let message = err.to_string();
        emit_daemon_error(app, "settings-window-show-failed", message.clone(), true);
        return Err(message);
    }
    trace_ui_event(app, "window-show:settings");
    let _ = window.set_focus();

    if !wait_for_window(app, &handoff, "settings-window-ui-timeout").await {
        return Err("设置窗口已关闭或未能完成初始化。".to_owned());
    }
    let Some(resume_draft) = provider_resume_draft else {
        return Ok(());
    };
    if !handoff
        .emit("show-provider-settings", resume_draft, None)
        .await?
    {
        return Err("设置窗口已关闭。".to_owned());
    }
    Ok(())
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
async fn open_translation_editor(
    app: AppHandle,
    settings_window: WebviewWindow,
    resume_existing: Option<bool>,
) -> Result<(), String> {
    if resume_existing == Some(true) {
        if settings_window.label() != SETTINGS_WINDOW_LABEL {
            return Err("请从设置窗口返回翻译。".to_owned());
        }
        // The retained draft is still available while provider settings are incomplete.
        let window = app
            .get_webview_window(TRANSLATION_WINDOW_LABEL)
            .ok_or_else(|| "翻译浮窗已关闭。".to_owned())?;
        let lifetime =
            translation_window_lifetime(&window).ok_or_else(|| "翻译浮窗已关闭。".to_owned())?;
        trace_ui_event(&app, "recall-requested");
        recall_translation_window(&app, WindowHandoff { window, lifetime }).await?;
        // Hiding the settings window lets Wayland move keyboard focus to the visible editor.
        settings_window.hide().map_err(|err| err.to_string())
    } else {
        handle_tray_primary_action(app).await;
        Ok(())
    }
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

    let lifetime =
        current_window_lifetime(&window).ok_or_else(|| "翻译浮窗已关闭。".to_string())?;
    invalidate_translation_blur(&window);
    handoff_empty_translation(&WindowHandoff { window, lifetime }, runtime.inner(), true)
        .await
        .map_err(|err| format!("无法打开空白翻译编辑器：{err}"))
}

#[tauri::command]
async fn open_translation_settings(
    app: AppHandle,
    resume_draft: Option<bool>,
) -> Result<(), String> {
    show_settings_window_at(&app, Some(resume_draft.unwrap_or_default())).await
}

#[tauri::command]
async fn dismiss_translation_window(window: WebviewWindow) -> Result<(), String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    let should_exit = exit_when_translation_is_last(window.app_handle());
    #[cfg(not(target_os = "linux"))]
    let should_exit = false;

    let actual = window.clone();
    let (sender, receiver) = oneshot::channel();
    window
        .run_on_main_thread(move || {
            // Soft collapse hides directly and leaves the handoff revision intact.
            let result = if !update_live_window(&actual, |state| state.dismissals += 1) {
                Ok(())
            } else {
                invalidate_translation_blur(&actual);
                if should_exit {
                    actual.app_handle().exit(0);
                    Ok(())
                } else {
                    actual.hide().map_err(|err| err.to_string())
                }
            };
            let _ = sender.send(result);
        })
        .map_err(|error| error.to_string())?;
    receiver
        .await
        .map_err(|_| "Failed to dismiss the translation window.".to_string())?
}

#[cfg(target_os = "linux")]
fn exit_when_translation_is_last(app: &AppHandle) -> bool {
    if linux_desktop::tray_available(app) || is_window_visible(app, SETTINGS_WINDOW_LABEL) {
        return false;
    }
    let config = current_config(app);
    let can_recall_by_shortcut = capabilities::native_shortcuts_supported()
        && readiness::is_translation_ready(&config)
        && [config.hotkey.as_str(), hotkey::default_hotkey()]
            .into_iter()
            .filter_map(|key| hotkey::parse_hotkey(key).ok())
            .any(|shortcut| app.global_shortcut().is_registered(shortcut));
    !can_recall_by_shortcut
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

async fn activate_profile_by_id(
    app: &AppHandle,
    profile_id: &str,
) -> Result<profiles::TranslationProfilesStore, String> {
    let mutations = app.state::<SettingsMutationState>();
    let mut revision = mutations.0.lock().await;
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
        &mut revision,
        None,
    )?;
    let profiles = profiles_state.read().unwrap().snapshot();
    Ok(profiles)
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

/// Change only Aura mode so a tray action cannot restore an older active profile.
async fn toggle_aura_mode_from_tray(app: &AppHandle) -> Result<(), String> {
    if !capabilities::automatic_clipboard_supported() {
        return Err("当前桌面会话不支持自动剪贴板翻译。".to_string());
    }
    let mutations = app.state::<SettingsMutationState>();
    let mut revision = mutations.0.lock().await;
    let config =
        persist_global_config_change(&app.state::<ConfigState>(), &mut revision, |config| {
            config.aura_mode_enabled = !config.aura_mode_enabled;
        })?;
    publish_config_update(app, &config);
    Ok(())
}

#[tauri::command]
async fn set_window_pinned(
    app: AppHandle,
    state: State<'_, ConfigState>,
    mutations: State<'_, SettingsMutationState>,
    pinned: bool,
) -> Result<(), String> {
    let mut revision = mutations.0.lock().await;
    if state.read().unwrap().window_pinned == pinned {
        return Ok(());
    }
    let config = persist_global_config_change(&state, &mut revision, |config| {
        config.window_pinned = pinned;
    })?;
    sync_existing_windows(&app, &config);
    emit_config_updated(&app, &config);
    Ok(())
}

fn sync_tray_menu(app: &AppHandle) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return Ok(());
    };

    tray.set_menu(Some(build_tray_menu(app)?))
        .map_err(|e| format!("Failed to refresh the tray menu: {}", e))
}

fn refresh_tray_menu(app: &AppHandle) {
    if let Err(error) = sync_tray_menu(app) {
        emit_daemon_error(app, "tray-menu-sync-failed", error, true);
    }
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
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = toggle_aura_mode_from_tray(&app_handle).await {
                        emit_daemon_error(&app_handle, "aura-mode-toggle-failed", err, true);
                    }
                });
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
                    if let Err(err) = activate_profile_by_id(&app_handle, &profile_id).await {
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
    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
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
    let wants_reservation = ready && !trimmed.is_empty();
    let ticket = if wants_reservation {
        match reserve_request_identity(
            &app,
            candidate_identity,
            &handoff.lifetime,
            DispatchOrigin::Explicit,
        )
        .await
        {
            Ok(ticket) => ticket,
            Err(err) => {
                emit_daemon_error(&app, "request-reservation-failed", err, true);
                return;
            }
        }
    } else {
        None
    };

    let outcome = interaction::decide_hotkey(interaction::HotkeyContext {
        window_visible: matches!(handoff.window.is_visible(), Ok(true)),
        clipboard_empty: trimmed.is_empty(),
        ready,
        matches_last_request: wants_reservation && ticket.is_none(),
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
            invalidate_translation_blur(&handoff.window);
            if handoff.window.hide().is_ok() {
                let _ = handoff
                    .emit_when("translation-soft-collapsed", (), None, |visible| !visible)
                    .await;
            }
        }
        interaction::HotkeyOutcome::Recall => {
            show_existing_translation_window(app).await;
        }
        interaction::HotkeyOutcome::TranslateNew => {
            // `trigger_translation` releases the reservation itself if the request never reaches
            // the frontend.
            if let Some(ticket) = ticket {
                trigger_translation(app, handoff, trimmed, ticket).await;
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Captured first so cold-start traces measure from process entry, not from builder setup.
    let process_start = ProcessStart(Instant::now());
    let http_client = translate::build_http_client();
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
    let ui_ready_state = UiReadyState::default();
    let runtime_state: RuntimeState = Arc::new(Mutex::new(AppRuntimeState::default()));

    let mut builder = tauri::Builder::default()
        .manage(http_client)
        .manage(guest_trial::GuestTrial::from_environment())
        .manage(config_state.clone())
        .manage(SettingsMutationState::default())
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
            get_settings_snapshot,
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
            set_automatic_clipboard_blocked,
            save_config,
            set_window_pinned,
            trial_translate,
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

#[cfg(test)]
mod settings_mutation_tests {
    use super::{
        preserve_runtime_config_fields, require_current_settings, AppConfig, WindowPlacement,
    };

    #[test]
    fn settings_save_requires_the_current_revision_and_active_profile() {
        let loaded = AppConfig::default();
        let draft = AppConfig {
            model: "a new model".to_string(),
            ..loaded.clone()
        };
        assert_eq!(require_current_settings(&loaded, &draft, 3, 3), Ok(()));
        assert_eq!(
            require_current_settings(&loaded, &draft, 4, 3),
            Err("settings_conflict".to_string())
        );

        let switched = AppConfig {
            active_profile_id: "another-profile".to_string(),
            ..loaded
        };
        assert_eq!(
            require_current_settings(&switched, &draft, 4, 4),
            Err("settings_conflict".to_string())
        );
    }

    #[test]
    fn settings_save_keeps_newer_window_placements_and_setup_completion() {
        let placement = WindowPlacement {
            x: 120.0,
            y: 90.0,
            width: Some(380.0),
            height: Some(180.0),
            monitor: None,
        };
        let mut draft = AppConfig {
            model: "a new model".to_string(),
            ..AppConfig::default()
        };
        let current = AppConfig {
            settings_window_placement: Some(placement.clone()),
            pinned_translation_placement: Some(placement),
            setup_completed: true,
            ..AppConfig::default()
        };

        preserve_runtime_config_fields(&mut draft, &current);

        assert_eq!(
            draft.settings_window_placement,
            current.settings_window_placement
        );
        assert_eq!(
            draft.pinned_translation_placement,
            current.pinned_translation_placement
        );
        assert!(draft.setup_completed);
        assert_eq!(draft.model, "a new model");
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod startup_tests {
    use super::{same_trial_config, should_show_settings_on_startup};
    use crate::config::{AppConfig, Provider};

    #[test]
    fn trial_matches_the_saved_profile_and_translation_settings() {
        let saved = AppConfig {
            provider: Provider::OpenRouter,
            api_base_url: Provider::OpenRouter.default_base_url().to_string(),
            api_key: "sk-test".to_string(),
            model: "sample-model".to_string(),
            ..AppConfig::default()
        };
        let expected = AppConfig {
            api_base_url: " https://openrouter.ai/api/ ".to_string(),
            api_key: " sk-test ".to_string(),
            model: " sample-model ".to_string(),
            notifications_enabled: !saved.notifications_enabled,
            ..saved.clone()
        };
        assert!(same_trial_config(&saved, &expected));

        for changed in [
            AppConfig {
                active_profile_id: "another-profile".to_string(),
                ..saved.clone()
            },
            AppConfig {
                provider: Provider::DeepSeek,
                ..saved.clone()
            },
            AppConfig {
                api_base_url: "https://example.test/api/v1".to_string(),
                ..saved.clone()
            },
            AppConfig {
                api_key: "sk-other".to_string(),
                ..saved.clone()
            },
            AppConfig {
                model: "another-model".to_string(),
                ..saved.clone()
            },
            AppConfig {
                source_lang: "Japanese".to_string(),
                ..saved.clone()
            },
            AppConfig {
                target_lang: "English".to_string(),
                ..saved.clone()
            },
        ] {
            assert!(!same_trial_config(&saved, &changed));
        }
    }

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
    use super::{AppConfig, DispatchOrigin, TranslationRuntimeState, WindowLifetime, WindowState};
    use crate::interaction::RequestIdentity;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use tokio::time::{timeout, Duration};
    use DispatchOrigin::{Automatic, Explicit};

    fn window_lifetime() -> (Arc<WindowState>, WindowLifetime) {
        let state = Arc::new(WindowState::default());
        (state.clone(), WindowLifetime::new(state))
    }

    fn identity(text: &str) -> RequestIdentity {
        RequestIdentity::from_config(text, &AppConfig::default())
    }

    #[test]
    fn replacing_the_result_with_an_empty_editor_keeps_pending_work_reserved() {
        let (_window, lifetime) = window_lifetime();
        let displayed = identity("Finished translation");
        let pending = identity("Preparing translation");
        let mut state = TranslationRuntimeState::default();
        assert_eq!(
            state.record(displayed.clone(), None, lifetime.clone()),
            Some(false)
        );
        assert!(state
            .reserve(displayed.clone(), &lifetime, Explicit)
            .is_none());
        assert!(state
            .reserve(pending.clone(), &lifetime, Explicit)
            .is_some());

        state.discard_displayed_request();

        assert!(state.reserve(pending, &lifetime, Explicit).is_none());
        assert!(state.reserve(displayed, &lifetime, Explicit).is_some());
    }

    #[test]
    fn old_release_and_claim_cannot_use_a_new_same_source_reservation() {
        let (_window, lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let a = identity("A");
        let old_a = state.reserve(a.clone(), &lifetime, Explicit).unwrap();
        let b = state.reserve(identity("B"), &lifetime, Explicit).unwrap();
        let new_a = state.reserve(a.clone(), &lifetime, Explicit).unwrap();
        assert!(!old_a.active.load(Ordering::SeqCst));
        assert!(!b.active.load(Ordering::SeqCst));
        assert_ne!(old_a.id, new_a.id);

        state.release(old_a.id);
        assert_eq!(
            state.record(a.clone(), Some(old_a.id), lifetime.clone()),
            None
        );
        assert!(state.reserve(a.clone(), &lifetime, Explicit).is_none());
        let mut actual = a.clone();
        actual.model = "Updated model after the reservation".to_owned();
        assert_eq!(
            state.record(actual.clone(), Some(new_a.id), lifetime.clone()),
            Some(false)
        );
        assert!(state.reserve(actual, &lifetime, Explicit).is_none());
        assert!(state.reserve(a, &lifetime, Explicit).is_some());
    }

    #[test]
    fn automatic_candidate_cannot_replace_an_explicit_reservation_or_fake_recall() {
        let (_window, lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let a = identity("A");
        let b = identity("B");
        let auto = state.reserve(a.clone(), &lifetime, Automatic(0)).unwrap();
        let explicit = state.reserve(a.clone(), &lifetime, Explicit).unwrap();

        assert!(!auto.can_dispatch(&lifetime));
        assert!(state.reserve(b.clone(), &lifetime, Automatic(0)).is_none());
        assert!(explicit.can_dispatch(&lifetime));
        state.release(auto.id);
        assert_eq!(
            state.record(a, Some(explicit.id), lifetime.clone()),
            Some(false)
        );

        let auto = state.reserve(b.clone(), &lifetime, Automatic(0)).unwrap();
        assert_eq!(
            state.record(b.clone(), Some(auto.id), lifetime.clone()),
            Some(true)
        );
        assert!(state.reserve(b, &lifetime, Explicit).is_none());
    }

    #[test]
    fn a_protected_editor_discards_queued_automation_even_after_it_unblocks() {
        let (window, lifetime) = window_lifetime();
        let (_replacement, new_lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let source = identity("Clipboard observation");
        let queued = state
            .reserve(source.clone(), &lifetime, Automatic(0))
            .unwrap();

        window.readiness.send_modify(|gate| {
            assert_eq!(gate.set_automatic_clipboard_blocked(false, 1), None);
        });
        assert!(queued.can_dispatch(&lifetime));
        window.readiness.send_modify(|gate| {
            assert_eq!(gate.set_automatic_clipboard_blocked(true, 3), Some(true));
            assert_eq!(gate.set_automatic_clipboard_blocked(false, 2), None);
        });
        assert!(state
            .reserve(source.clone(), &lifetime, Automatic(0))
            .is_none());
        assert!(!queued.can_dispatch(&lifetime));
        assert_eq!(
            state.record(source.clone(), Some(queued.id), lifetime.clone()),
            None
        );
        assert!(state
            .reserve(source.clone(), &new_lifetime, Automatic(0))
            .is_some());

        window.readiness.send_modify(|gate| {
            assert_eq!(gate.set_automatic_clipboard_blocked(false, 4), Some(false));
        });
        assert!(!queued.can_dispatch(&lifetime));
        assert!(state.reserve(source, &lifetime, Explicit).is_some());
    }

    #[test]
    fn a_late_block_cannot_restore_automation_from_before_its_protected_interval() {
        let (window, lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let source = identity("Clipboard observation");
        let queued = state
            .reserve(source.clone(), &lifetime, Automatic(0))
            .unwrap();

        window.readiness.send_modify(|gate| {
            assert_eq!(gate.set_automatic_clipboard_blocked(false, 2), Some(false));
            assert_eq!(gate.set_automatic_clipboard_blocked(true, 1), None);
        });
        assert!(!queued.can_dispatch(&lifetime));
        assert!(state.reserve(source, &lifetime, Automatic(1)).is_some());
    }

    #[tokio::test]
    async fn closing_a_cold_window_wakes_its_waiter_and_releases_only_its_reservation() {
        let (closed, old) = window_lifetime();
        let (replacement, current) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let source = identity("A");
        let old_ticket = state.reserve(source.clone(), &old, Explicit).unwrap();
        assert!(state.reserve(source.clone(), &old, Explicit).is_none());

        let waiter = tokio::spawn(async move { old.wait_until_ready().await });
        closed.close();
        replacement
            .readiness
            .send_modify(|state| state.ready = true);

        let new_ticket = state.reserve(source.clone(), &current, Explicit).unwrap();
        state.release(old_ticket.id);
        assert!(state.reserve(source.clone(), &current, Explicit).is_none());
        assert!(!timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap());
        assert!(current.wait_until_ready().await);
        assert_eq!(
            state.record(source.clone(), Some(new_ticket.id), current.clone()),
            Some(false)
        );

        replacement.close();
        let (_window, next) = window_lifetime();
        assert!(state.reserve(source, &next, Explicit).is_some());
    }

    #[tokio::test]
    async fn explicit_dismiss_cancels_a_cold_handoff_without_retiring_a_live_result() {
        let (window, old) = window_lifetime();
        let source = identity("Pending");
        let displayed = identity("Result");
        let mut state = TranslationRuntimeState::default();
        assert_eq!(
            state.record(displayed.clone(), None, old.clone()),
            Some(false)
        );
        let cancelled = state.reserve(source.clone(), &old, Explicit).unwrap();

        window.readiness.send_modify(|state| state.dismissals += 1);
        assert!(!old.wait_until_ready().await);
        let current = WindowLifetime::new(window.clone());
        window.readiness.send_modify(|state| state.ready = true);
        assert!(current.wait_until_ready().await);
        assert_eq!(
            state.record(source.clone(), Some(cancelled.id), current.clone()),
            None
        );
        assert!(state.reserve(displayed, &current, Explicit).is_none());
        assert!(state.reserve(source, &current, Explicit).is_some());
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
