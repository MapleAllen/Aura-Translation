mod aura_guard;
mod autostart;
mod capabilities;
mod clipboard_monitor;
mod config;
mod desktop;
mod diagnostics;
#[cfg(feature = "dsh-companion")]
mod dsh;
#[cfg(feature = "guest-trial")]
mod guest_endpoint;
#[cfg(feature = "guest-trial")]
mod guest_trial;
mod history;
mod hotkey;
mod i18n;
pub mod interaction;
#[cfg(target_os = "linux")]
mod linux_desktop;
mod mcp;
#[cfg(windows)]
mod mcp_job;
mod network;
mod profiles;
mod readiness;
mod recovery;
mod secrets;
mod selection;
#[cfg(test)]
mod settings_commit_tests;
#[cfg(windows)]
mod transfer;
mod translate;
#[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod updates;
#[cfg(windows)]
mod windows_events;

use capabilities::get_system_capabilities;

use config::{AppConfig, Provider, WindowPlacement};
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
const TRAY_COPY_ID: &str = "copy-toggle";
const DEFAULT_TRANSLATION_WIDTH: f64 = 880.0;
const DEFAULT_TRANSLATION_HEIGHT: f64 = 520.0;
#[cfg(feature = "guest-trial")]
const GUEST_TRIAL_WIDTH: f64 = 464.0;
#[cfg(feature = "guest-trial")]
const GUEST_TRIAL_HEIGHT: f64 = 420.0;
const DEFAULT_SETTINGS_WIDTH: f64 = 1040.0;
const DEFAULT_SETTINGS_HEIGHT: f64 = 716.0;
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
    recovery_files: Vec<recovery::Target>,
    config: AppConfig,
    hotkey_registered: bool,
    revision: u64,
    profiles: profiles::TranslationProfilesStore,
    runtime_status: readiness::RuntimeStatus,
    credential_warning: Option<&'static str>,
}

const READINESS_PROBE_CACHE_TTL: Duration = Duration::from_secs(30);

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
    exit_sequence: AtomicU32,
}

#[derive(Clone, Copy, Default)]
struct WindowReadiness {
    ready: bool,
    destroyed: bool,
    dismissals: u64,
    pending_exit: Option<u32>,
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
    if window.label() == TRANSLATION_WINDOW_LABEL || window.label() == "aura" {
        current_window_lifetime(window)
    } else {
        None
    }
}

struct WindowHandoff {
    window: WebviewWindow,
    lifetime: WindowLifetime,
    created: bool,
}

#[derive(Clone)]
struct DispatchTicket {
    id: u32,
    active: Arc<AtomicBool>,
    automatic_clipboard_revision: Option<u64>,
    replay: Option<ReplayApproval>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DispatchOrigin<'a> {
    Explicit,
    History(&'a ReplayApproval),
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
    origin: DispatchOrigin<'_>,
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
    if ticket.is_some() && !matches!(origin, DispatchOrigin::Automatic(_)) {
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
    if let Some(replay) = state
        .translation
        .pending
        .as_ref()
        .filter(|p| Some(p.ticket.id) == dispatch_id)
        .and_then(|p| p.ticket.replay.as_ref())
    {
        let history = app.state::<HistoryState>();
        let store = history.lock().await;
        if store.find(&replay.entry_id).is_none() {
            return Err("这条记录已删除或过期".into());
        }
        replay.current.check(&current_config(app))?;
    }
    Ok(registration
        .while_active(|| {
            let text = identity.text.clone();
            match state
                .translation
                .record(identity, dispatch_id, lifetime, registration.request_id)
            {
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
    suppressed_sequence: Option<u32>,
    suppressed_texts: Vec<String>,
}

struct DisplayedRequest {
    identity: interaction::RequestIdentity,
    lifetime: WindowLifetime,
    request_id: u64,
    cacheable: bool,
}

impl DisplayedRequest {
    fn in_flight(&self) -> bool {
        self.lifetime.window.requests.is_active(self.request_id)
    }
}

#[derive(Default)]
struct TranslationRuntimeState {
    last_anchor: Option<CursorAnchor>,
    /// Identity of the last request that really reached the translator. Reuse is only allowed on a
    /// full match, so a language, provider, model, base URL, or profile change always issues a
    /// fresh request.
    last_request_identity: Option<DisplayedRequest>,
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
        origin: DispatchOrigin<'_>,
    ) -> Option<DispatchTicket> {
        let automatic_clipboard_revision = match origin {
            DispatchOrigin::Explicit | DispatchOrigin::History(_) => None,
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
                .filter(|last| {
                    last.lifetime.same_window(lifetime)
                        && !last.lifetime.window.readiness.borrow().destroyed
                        && ((last.cacheable && !matches!(origin, DispatchOrigin::History(_)))
                            || last.in_flight())
                })
                .map(|last| &last.identity),
            &identity,
        ) == interaction::ReservationOutcome::AlreadyInFlight
        {
            if !matches!(origin, DispatchOrigin::Automatic(_)) {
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
            replay: match origin {
                DispatchOrigin::History(approval) => Some(approval.clone()),
                _ => None,
            },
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
        request_id: u64,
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
                    || (pending.ticket.replay.is_some() && pending.identity != identity)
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
        self.last_request_identity = Some(DisplayedRequest {
            identity,
            lifetime,
            request_id,
            cacheable: true,
        });
        Some(automatic)
    }

    fn enter_incognito(&mut self) {
        if let Some(last) = &mut self.last_request_identity {
            last.cacheable = false;
            if !last.in_flight() {
                self.discard_displayed_request();
            }
        }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<u64>,
    code: String,
    message: String,
    recoverable: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReplayDestination {
    active_profile_id: String,
    provider: Provider,
    api_base_url: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stdio_binding: Option<String>,
}

impl ReplayDestination {
    fn check(&self, config: &AppConfig) -> Result<(), String> {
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

#[derive(Clone, PartialEq, Eq)]
struct ReplayApproval {
    entry_id: String,
    current: ReplayDestination,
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

#[derive(Default)]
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
fn get_config(state: State<'_, ConfigState>) -> secrets::EditorConfig {
    state.read().unwrap().clone().into()
}

#[tauri::command]
async fn get_settings_snapshot(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
) -> Result<SettingsSnapshot, String> {
    let revision = mutations.0.lock().await;
    Ok(settings_snapshot(&app, &state, &profiles_state, *revision))
}

fn settings_snapshot(
    app: &AppHandle,
    state: &ConfigState,
    profiles_state: &ProfilesState,
    revision: u64,
) -> SettingsSnapshot {
    let config = state.read().unwrap().clone();
    let credential_warning = secrets::credential_warning(&config);
    let runtime_status = readiness::build_runtime_status(&config);
    SettingsSnapshot {
        recovery_files: app.state::<recovery::Pending>().files(),
        hotkey_registered: hotkey_registered(app, &config.hotkey),
        config,
        credential_warning,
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
fn get_translation_profiles(state: State<'_, ProfilesState>) -> profiles::TranslationProfilesStore {
    state.read().unwrap().snapshot().for_editor()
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
    if config.provider == Provider::Mcp && config.api_base_url.starts_with("stdio:") {
        secrets::check_destination(&config, &old_config)?;
    }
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
    Ok(settings_snapshot(
        &app,
        &config_state,
        &profiles_state,
        *revision,
    ))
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
    activate_profile_by_id(&app, &profile_id)
        .await
        .map(profiles::TranslationProfilesStore::for_editor)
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

fn emit_history_changed(app: &AppHandle) {
    let _ = app.emit("translation-history-changed", ());
}

#[tauri::command]
async fn copy_translation_history_entry(
    app: AppHandle,
    runtime: State<'_, RuntimeState>,
    state: State<'_, HistoryState>,
    entry_id: String,
) -> Result<(), String> {
    let text = state.lock().await.translation_for_copy(&entry_id)?;
    copy_result_to_clipboard(app, runtime, text).await
}

#[tauri::command]
async fn get_translation_history(
    app: AppHandle,
    state: State<'_, HistoryState>,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let mut guard = history_state.lock().await;
    if guard.set_policy(&current_config(&app).desktop)? {
        emit_history_changed(&app);
    }
    let entries = guard.list();
    Ok(entries)
}

#[tauri::command]
async fn delete_translation_history_entry(
    app: AppHandle,
    state: State<'_, HistoryState>,
    entry_id: String,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let entries = history_state.lock().await.delete(&entry_id)?;
    emit_history_changed(&app);
    Ok(entries)
}

#[tauri::command]
async fn clear_translation_history(
    app: AppHandle,
    state: State<'_, HistoryState>,
) -> Result<Vec<history::TranslationHistoryEntry>, String> {
    let history_state = state.inner().clone();
    let entries = history_state.lock().await.clear()?;
    emit_history_changed(&app);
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
    approved_current: ReplayDestination,
) -> Result<(), String> {
    let entry = {
        let mut history = state.lock().await;
        if history.set_policy(&current_config(&app).desktop)? {
            emit_history_changed(&app);
        }
        history.find(&entry_id).ok_or("这条记录已删除或过期")?
    };
    let mut config = config_state.read().unwrap().clone();
    approved_current.check(&config)?;
    let approval = ReplayApproval {
        entry_id,
        current: approved_current,
    };
    if retry_with_original {
        apply_history_profile(&mut config, &entry, &profiles_state.read().unwrap())?;
    }
    desktop::validate(&config.desktop, &config.provider, &config.api_base_url)?;
    let identity = interaction::RequestIdentity::from_config(&entry.source_text, &config);
    match prepare_reserved_translation(&app, identity, DispatchOrigin::History(&approval)).await? {
        Some((window, ticket)) => {
            trigger_reserved_translation(
                app,
                window,
                entry.source_text,
                ticket,
                retry_with_original.then_some(config),
            )
            .await;
        }
        None => show_existing_translation_window(app).await,
    }
    Ok(())
}

fn apply_history_profile(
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
    secrets::hydrate_api_key(request_config)?;
    request_config.source_lang.clone_from(&entry.source_lang);
    request_config.target_lang.clone_from(&entry.target_lang);
    request_config.model.clone_from(&entry.model);
    Ok(())
}

#[tauri::command]
async fn probe_provider(
    app: AppHandle,
    readiness_state: State<'_, ReadinessState>,
    mut config: AppConfig,
) -> Result<readiness::ProviderProbeResult, String> {
    let saved = current_config(&app);
    desktop::validate(&saved.desktop, &config.provider, &config.api_base_url)?;
    desktop::validate(&config.desktop, &config.provider, &config.api_base_url)?;
    config.desktop.local_only |= saved.desktop.local_only;
    secrets::check_destination(&config, &saved)?;
    desktop::validate_model(&config.desktop, &config.model)?;
    config.desktop.proxy.clone_from(&saved.desktop.proxy);
    let client = app.state::<network::Clients>().for_service(&config)?;
    #[cfg(feature = "dsh-companion")]
    if config.provider == Provider::Dsh {
        // A sign-out or account change must invalidate the result immediately.
        return Ok(readiness::probe_provider(&client, &config).await);
    }
    if matches!(
        config.provider,
        Provider::Compatible | Provider::Mcp | Provider::Ollama
    ) {
        let result = translate::translate_setup_sample(&client, &config).await;
        return Ok(readiness::ProviderProbeResult {
            ok: result.ok,
            message: result.message,
        });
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
        let mut pending = None;
        if update_live_window(&actual, |state| {
            if !state.ready {
                pending = state.pending_exit;
                state.ready = true;
            }
        }) {
            trace_ui_event(actual.app_handle(), &format!("ui-ready:{}", actual.label()));
            if actual.label() == SETTINGS_WINDOW_LABEL {
                selection::replay_status(actual.app_handle());
            }
        }
        if let Some(id) = pending {
            ask_editor_to_exit(&actual, id);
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

    // Keep the copy and suppression update together so the monitor cannot dispatch between them.
    let mut state = runtime.lock().await;
    app.clipboard().write_text(text.as_str()).map_err(|e| {
        diagnostics::record(diagnostics::Code::ClipboardWrite);
        format!("无法写入剪贴板文本：{}", e)
    })?;

    #[cfg(target_os = "macos")]
    let sequence = clipboard_monitor::write_sequence(&app);
    #[cfg(not(target_os = "macos"))]
    let sequence = None;
    queue_suppressed_clipboard_text(&mut state.clipboard, text, sequence);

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
    config: AppConfig,
) -> Result<translate::TrialTranslationResult, String> {
    let saved = state.read().unwrap().clone();
    if !same_trial_config(&saved, &config) {
        return Ok(translate::TrialTranslationResult::config_changed());
    }

    desktop::validate(&saved.desktop, &saved.provider, &saved.api_base_url)?;
    let client = network::Clients::default().for_service(&saved)?;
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
        && saved.recipe == expected.recipe
        && saved.desktop.proxy == expected.desktop.proxy
        && saved.desktop.local_only == expected.desktop.local_only
        && (!saved.provider.supports_key() || saved.api_key.trim() == expected.api_key.trim())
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
    let mut next_config = config;
    preserve_runtime_config_fields(&mut next_config, &old_config);
    if !capabilities::native_shortcuts_supported() {
        next_config.hotkey.clone_from(&old_config.hotkey);
    }
    next_config.desktop.proxy.validate()?;
    let next_hotkey = next_config.hotkey.clone();
    save_with_hotkey_update(&app, &old_config.hotkey, &next_hotkey, || {
        // Changing a desktop control must not touch credentials, re-validate an
        // unrelated endpoint or overwrite an unsaved translation profile.
        if preferences_only(&old_config, &next_config) {
            let updated = persist_global_config_change(&state, &mut revision, |c| {
                apply_preferences(c, &next_config);
                // Consent is enough to finish onboarding. A paid sample is optional.
                if capabilities::harness_managed()
                    && old_config.desktop.local_only
                    && !c.desktop.local_only
                {
                    c.setup_completed = true;
                }
            })?;
            if appearance_only(&old_config, &updated) {
                emit_config_updated(&app, &updated);
                if old_config.desktop.language != updated.desktop.language {
                    let _ = sync_tray_runtime_status(&app, &updated);
                    refresh_tray_menu(&app);
                }
            } else {
                publish_config_update(&app, &updated);
            }
            return Ok(());
        }
        desktop::validate_profile_languages(&next_config)?;
        persist_config_and_sync(
            &app,
            &state,
            &profiles_state,
            &old_config,
            &mut next_config,
            &mut revision,
            None,
        )
    })?;
    let old = &old_config.desktop;
    let new = &next_config.desktop;
    if old.history != "none" && new.history == "none" {
        let runtime = app.state::<RuntimeState>();
        runtime.lock().await.translation.enter_incognito();
    }
    if (old.keep, old.days, &old.history) != (new.keep, new.days, &new.history) {
        let history = app.state::<HistoryState>().inner().clone();
        let result = history.lock().await.set_policy(new);
        if result.is_err() {
            emit_daemon_error(
                &app,
                "history-policy",
                "偏好已保存，历史记录整理失败，请重试。",
                true,
            );
        }
        emit_history_changed(&app);
    }
    Ok(settings_snapshot(&app, &state, &profiles_state, *revision))
}

fn apply_preferences(target: &mut AppConfig, saved: &AppConfig) {
    target.desktop.clone_from(&saved.desktop);
    target.hotkey.clone_from(&saved.hotkey);
    target.aura_mode_enabled = saved.aura_mode_enabled;
    target.aura_guard_enabled = saved.aura_guard_enabled;
    target.notifications_enabled = saved.notifications_enabled;
    target.window_pinned = saved.window_pinned;
}

fn preferences_only(old: &AppConfig, next: &AppConfig) -> bool {
    let mut comparable = old.clone();
    apply_preferences(&mut comparable, next);
    &comparable == next && comparable != *old
}

// Allowlist cosmetic fields. Any simultaneous change to permissions, routing,
// provider or translation options must still invalidate an in-flight request.
fn appearance_only(old: &AppConfig, next: &AppConfig) -> bool {
    let mut comparable = old.clone();
    comparable
        .desktop
        .language
        .clone_from(&next.desktop.language);
    comparable.desktop.face.clone_from(&next.desktop.face);
    comparable.desktop.font = next.desktop.font;
    comparable.desktop.opacity = next.desktop.opacity;
    comparable.desktop.theme.clone_from(&next.desktop.theme);
    comparable.desktop.reduced = next.desktop.reduced;
    old.desktop != next.desktop && &comparable == next
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn save_with_hotkey_update(
    app: &AppHandle,
    old_hotkey: &str,
    next_hotkey: &str,
    persist: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if old_hotkey == next_hotkey {
        return persist();
    }

    let restore = if hotkey_registered(app, old_hotkey) {
        old_hotkey
    } else {
        ""
    };
    if next_hotkey.is_empty() {
        app.global_shortcut()
            .unregister_all()
            .map_err(|e| e.to_string())?;
        return persist().inspect_err(|_| restore_previous_hotkey(app, restore));
    }
    let new_shortcut = match hotkey::parse_hotkey(next_hotkey) {
        Ok(shortcut) => shortcut,
        Err(parse_err) => {
            emit_hotkey_conflict(app, next_hotkey, parse_err.clone());
            return Err(format!("Hotkey save rejected: {}", parse_err));
        }
    };

    if app.global_shortcut().is_registered(new_shortcut) {
        return persist();
    }
    if let Err(e) = app.global_shortcut().unregister_all() {
        emit_daemon_error(
            app,
            "hotkey-unregister-failed",
            format!(
                "Failed to unregister the previous hotkey before saving '{}': {}",
                next_hotkey, e
            ),
            true,
        );
        return Err(format!("Failed to prepare hotkey update: {}", e));
    }

    if let Err(e) = app.global_shortcut().register(new_shortcut) {
        emit_hotkey_conflict(app, next_hotkey, e.to_string());
        restore_previous_hotkey(app, restore);
        return Err(format!("Hotkey save rejected: {}", e));
    }

    if let Err(e) = persist() {
        emit_daemon_error(
            app,
            "config-or-secret-save-failed",
            format!(
                "Failed to persist config or API key state after registering hotkey '{}': {}",
                next_hotkey, e
            ),
            false,
        );

        if let Err(unregister_err) = app.global_shortcut().unregister_all() {
            emit_daemon_error(
                app,
                "hotkey-unregister-after-save-failure",
                format!(
                    "Failed to unregister the new hotkey '{}' after a config save failure: {}",
                    next_hotkey, unregister_err
                ),
                false,
            );
        }

        restore_previous_hotkey(app, restore);
        return Err(format!("Failed to save config: {}", e));
    }

    emit_hotkey_registered(app, next_hotkey);
    Ok(())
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
    desktop::validate_profile_languages(&config)?;
    let mut revision = mutations.0.lock().await;
    require_current_settings(
        &state.read().unwrap(),
        &config,
        *revision,
        expected_revision,
    )?;
    persist_profile_config(
        &state,
        &profiles_state,
        None,
        &mut config,
        &mut revision,
        None,
    )?;
    publish_config_update(&app, &config);
    Ok(settings_snapshot(&app, &state, &profiles_state, *revision))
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
    if !config.api_base_url.is_empty()
        && (!config.desktop.local_only
            || config.api_base_url != old_config.api_base_url
            || config.provider != old_config.provider)
    {
        desktop::validate(&config.desktop, &config.provider, &config.api_base_url)?;
    }
    if config.provider == Provider::Mcp && config.recipe.approved != config.api_base_url {
        return Err("请先确认 MCP 服务".into());
    }
    let warning = persist_profile_config(
        state,
        profiles_state,
        Some(old_config),
        config,
        revision,
        next_profiles,
    )?;
    invalidate_readiness_probe_cache(app.state::<ReadinessState>().inner());
    publish_config_update(app, config);
    if let Some(message) = warning {
        emit_daemon_error(app, "credential-commit-failed", message, true);
    }
    Ok(())
}

fn persist_profile_config(
    state: &ConfigState,
    profiles_state: &ProfilesState,
    old_config: Option<&AppConfig>,
    config: &mut AppConfig,
    revision: &mut u64,
    next_profiles: Option<profiles::TranslationProfilesStore>,
) -> Result<Option<&'static str>, String> {
    let mut current = state.write().unwrap();
    let mut profiles = profiles_state.write().unwrap();
    preserve_runtime_config_fields(config, &current);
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
    selection::invalidate(app);
    sync_existing_windows(app, config);
    emit_config_updated(app, config);
    // Wake the clipboard monitor so a paused/resumed automatic mode takes effect immediately
    // instead of waiting for the next poll period.
    app.state::<Arc<tokio::sync::Notify>>().notify_one();
    if let Err(error) = sync_tray_runtime_status(app, config) {
        emit_daemon_error(app, "tray-config-sync-failed", error, true);
    }
    if let Some(clock) = app.try_state::<TrayPauseClock>() {
        clock.0.send_if_modified(|until| {
            let changed = *until != config.desktop.paused_until;
            *until = config.desktop.paused_until;
            changed
        });
    }
    refresh_tray_menu(app);
}

fn current_config(app: &AppHandle) -> AppConfig {
    app.state::<ConfigState>().read().unwrap().clone()
}

fn initialize_profiles_and_secrets(
    app: &AppHandle,
    issues: &StartupLoadIssues,
) -> Result<(), String> {
    let config_state = app.state::<ConfigState>();
    let profiles_state = app.state::<ProfilesState>();
    let mut config = config_state.read().unwrap().clone();

    // A startup fallback is never an authoritative source for a healthy file.
    // Defer migration and any two-file writes until the user has recovered it.
    if !issues.config.is_empty() {
        return Ok(());
    }
    if !issues.profiles.is_empty() {
        let result = secrets::hydrate_api_key(&mut config);
        *config_state.write().unwrap() = config;
        return result;
    }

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
    #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
    updates::preference_changed(app, config.desktop.check_updates);
    // Settings reloads its own privileged snapshot. The two editors only need
    // a credential reference to detect a stale request. The icon gets neither.
    let _ = app.emit_to(
        tauri::EventTarget::webview_window(SETTINGS_WINDOW_LABEL),
        "config-updated",
        (),
    );
    let editor = secrets::EditorConfig::from(config.clone());
    for label in [TRANSLATION_WINDOW_LABEL, "aura"] {
        let _ = app.emit_to(
            tauri::EventTarget::webview_window(label),
            "config-updated",
            &editor,
        );
    }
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
    let code = code.into();
    diagnostics::daemon(&code);
    let _ = app.emit(
        "daemon-error",
        DaemonErrorPayload {
            request_id: None,
            code,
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
        "已跳过敏感剪贴板内容",
        reason,
        &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
    );
}

fn emit_hotkey_conflict(app: &AppHandle, hotkey: &str, error: impl Into<String>) {
    diagnostics::record(diagnostics::Code::Hotkey);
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

fn queue_suppressed_clipboard_text(
    state: &mut ClipboardWatcherState,
    text: impl Into<String>,
    sequence: Option<u32>,
) {
    if sequence.is_some() {
        state.suppressed_texts.clear();
    }
    state.suppressed_sequence = sequence;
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
    if let Some(index) = state
        .suppressed_texts
        .iter()
        .position(|entry| entry == text)
    {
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
    #[cfg(windows)]
    if windows_events::quiet() {
        return;
    }
    if window_labels
        .iter()
        .any(|label| is_window_visible(app, label))
    {
        return;
    }

    let language = app
        .try_state::<ConfigState>()
        .and_then(|s| s.try_read().ok().map(|c| c.desktop.language.clone()))
        .unwrap_or_default();
    // File names and OS errors belong in the dashboard, not the lock screen.
    let body = if title == "Aura 配置提醒" {
        "请打开仪表盘检查本机设置。".to_owned()
    } else {
        body.into()
    };
    let _ = app
        .notification()
        .builder()
        .title(i18n::text(&language, title))
        .body(i18n::message(&language, &body))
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
        "{:?}\n{}\n{}\n{}\n{:?}",
        config.provider,
        config.provider.canonical_base_url(&config.api_base_url),
        config.model.trim(),
        config.api_key.trim(),
        config.desktop.proxy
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
            created: false,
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
    let builder = if matches!(label, "aura" | selection::ICON_WINDOW) {
        builder.focusable(false).focused(false)
    } else if cfg!(windows) && label == TRANSLATION_WINDOW_LABEL {
        // A cold editor may be created by an automatic selection. Only explicit
        // actions request focus via show_and_focus_translation_window.
        builder.focused(false)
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
        created: true,
    })
}

fn ask_editor_to_exit(window: &WebviewWindow, id: u32) {
    if let Err(error) = window.emit_to(
        tauri::EventTarget::webview_window(TRANSLATION_WINDOW_LABEL),
        "translation-exit-requested",
        id,
    ) {
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
        if updates::resolve_exit(window.app_handle(), id, ExitDecision::Cancel) {
            update_live_window(window, |state| {
                state.accept_exit_decision(id, ExitDecision::Cancel);
            });
        }
        emit_daemon_error(
            window.app_handle(),
            "exit-check-failed",
            error.to_string(),
            true,
        );
    }
}

fn request_app_exit(app: &AppHandle) {
    let Some(window) = app.get_webview_window(TRANSLATION_WINDOW_LABEL) else {
        app.exit(0);
        return;
    };
    let _ = request_editor_exit(app, &window, |_| {});
}

fn request_editor_exit(
    app: &AppHandle,
    window: &WebviewWindow,
    before: impl FnOnce(u32),
) -> Option<u32> {
    let id = app
        .state::<UiReadyState>()
        .exit_sequence
        .fetch_add(1, Ordering::Relaxed);
    let mut ready = None;
    update_live_window(window, |state| {
        if state.destroyed {
            return;
        }
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
        if let Some(previous) = state.pending_exit {
            updates::resolve_exit(app, previous, ExitDecision::Cancel);
        }
        before(id);
        state.pending_exit = Some(id);
        ready = Some(state.ready);
    });
    if ready? {
        ask_editor_to_exit(window, id);
    }
    Some(id)
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ExitDecision {
    Prompt,
    Cancel,
    Exit,
}

impl WindowReadiness {
    fn accept_exit_decision(&mut self, id: u32, decision: ExitDecision) -> bool {
        if self.destroyed || self.pending_exit != Some(id) {
            return false;
        }
        if decision != ExitDecision::Prompt {
            self.pending_exit = None;
        }
        true
    }
}

#[tauri::command]
fn respond_to_exit(
    window: WebviewWindow,
    request_id: u32,
    decision: ExitDecision,
) -> Result<(), String> {
    if window.label() != TRANSLATION_WINDOW_LABEL {
        return Err("请在独立翻译窗口确认退出。".into());
    }
    let mut accepted = false;
    update_live_window(&window, |state| {
        accepted = state.accept_exit_decision(request_id, decision);
    });
    if accepted {
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
        if updates::resolve_exit(window.app_handle(), request_id, decision) {
            return Ok(());
        }
        match decision {
            ExitDecision::Prompt => {
                show_and_focus_translation_window(&window).map_err(|error| error.to_string())?
            }
            ExitDecision::Cancel => (),
            ExitDecision::Exit => window.app_handle().exit(0),
        }
    }
    Ok(())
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
        WindowEvent::CloseRequested { api, .. }
            if label == SETTINGS_WINDOW_LABEL
                && !linux_desktop::tray_available(&app_handle)
                && !is_window_visible(&app_handle, TRANSLATION_WINDOW_LABEL) =>
        {
            api.prevent_close();
            request_app_exit(&app_handle);
        }
        WindowEvent::CloseRequested { api, .. }
            if label == SETTINGS_WINDOW_LABEL
                && current_config(&app_handle).desktop.hide_on_close
                && app_handle.tray_by_id(TRAY_ID).is_some() =>
        {
            api.prevent_close();
            let _ = forwarded.hide();
        }
        WindowEvent::CloseRequested { api, .. } if label == SETTINGS_WINDOW_LABEL => {
            api.prevent_close();
            request_app_exit(&app_handle);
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
            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            if let Some(id) = window_state.readiness.borrow().pending_exit {
                updates::resolve_exit(&app_handle, id, ExitDecision::Cancel);
            }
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
    let _ = window.unminimize();
    let _ = window.set_focus();
    Ok(())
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
    let (min_width, min_height) = if window.label() == SETTINGS_WINDOW_LABEL {
        (740., 530.)
    } else {
        (360., 300.)
    };
    let width = placement
        .width
        .unwrap_or(fallback_width)
        .max(min_width)
        .min(work_area.width);
    let height = placement
        .height
        .unwrap_or(fallback_height)
        .max(min_height)
        .min(work_area.height);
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
    !config.setup_completed || secrets::credential_warning(config).is_some()
}

#[cfg(feature = "guest-trial")]
fn should_show_guest_trial(app: &AppHandle, config: &AppConfig) -> bool {
    !config.desktop.local_only
        && readiness::should_prompt_for_setup(config)
        && secrets::credential_warning(config).is_none()
        && app.state::<guest_trial::GuestTrial>().status().available
}

async fn capture_cursor_anchor(window: &WebviewWindow, runtime: &RuntimeState) {
    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return;
    }
    // The pointer can disappear during a desktop switch. Do not reuse a stale
    // position or interrupt an explicit request when only placement is missing.
    let anchor = window
        .cursor_position()
        .ok()
        .map(|p| CursorAnchor { x: p.x, y: p.y });
    runtime.lock().await.translation.last_anchor = anchor;
}

fn translation_y(anchor: f64, height: f64, min: f64, max: f64) -> f64 {
    let below = anchor + TRANSLATION_CURSOR_GAP;
    let above = anchor - height - TRANSLATION_CURSOR_GAP;
    if below <= max || (above < min && below - max < min - above) {
        below
    } else {
        above
    }
}

fn translation_margin(area: &LogicalWorkArea, width: f64, height: f64) -> f64 {
    TRANSLATION_EDGE_MARGIN
        .min((area.width - width) / 2.)
        .min((area.height - height) / 2.)
        .max(0.)
}

async fn position_translation_near_anchor(
    window: &WebviewWindow,
    runtime: &RuntimeState,
    restore_size: Option<&AppConfig>,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if !linux_desktop::is_x11_session() {
        return Ok(());
    }
    let anchor = runtime.lock().await.translation.last_anchor;
    let monitor = match anchor {
        Some(anchor) => window
            .monitor_from_point(anchor.x, anchor.y)
            .map_err(|e| format!("Failed to locate monitor for cursor anchor: {}", e))?,
        None => None,
    }
    .or_else(|| window.current_monitor().ok().flatten())
    .or_else(|| window.primary_monitor().ok().flatten());
    let area = monitor.as_ref().map(logical_work_area);
    let size = restore_size.map(|config| translation_window_size(config, area.as_ref()));
    if let Some(size) = size {
        window.set_size(size).map_err(|e| e.to_string())?;
    }
    let (Some(anchor), Some(monitor), Some(area)) = (anchor, monitor, area) else {
        return window.center().map_err(|e| e.to_string());
    };

    let scale = monitor.scale_factor();
    let size = match size {
        Some(size) => size,
        None => window
            .outer_size()
            .map_err(|e| e.to_string())?
            .to_logical(scale),
    };
    let margin = translation_margin(&area, size.width, size.height);
    let min_y = area.y + margin;
    let max_y = area.y + area.height - size.height - margin;
    let (x, y) = clamp_logical_origin(
        &area,
        size.width,
        size.height,
        anchor.x / scale - size.width / 2.,
        translation_y(anchor.y / scale, size.height, min_y, max_y),
        margin,
    );

    window
        .set_position(PhysicalPosition::new(x * scale, y * scale))
        .map_err(|e| format!("Failed to position translation window: {}", e))
}

fn translation_window_size(config: &AppConfig, area: Option<&LogicalWorkArea>) -> LogicalSize<f64> {
    let saved = config.pinned_translation_placement.as_ref();
    let mut size = LogicalSize::new(
        saved
            .and_then(|p| p.width)
            .unwrap_or(DEFAULT_TRANSLATION_WIDTH)
            .max(360.),
        saved
            .and_then(|p| p.height)
            .unwrap_or(DEFAULT_TRANSLATION_HEIGHT)
            .max(300.),
    );
    if let Some(area) = area {
        size.width = size.width.min(area.width);
        size.height = size.height.min(area.height);
    }
    size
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
                0.,
            );
        }
        return Ok(());
    }

    capture_cursor_anchor(window, runtime).await;
    position_translation_near_anchor(window, runtime, Some(config)).await
}

#[derive(Clone, Serialize)]
struct ReservedTranslationPayload {
    text: String,
    dispatch_id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    approved_current: Option<ReplayDestination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_config: Option<secrets::EditorConfig>,
    automatic: bool,
}

async fn prepare_reserved_translation(
    app: &AppHandle,
    identity: interaction::RequestIdentity,
    origin: DispatchOrigin<'_>,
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
    trigger_reserved_translation(app, handoff, clipboard_text, ticket, None).await;
}

async fn trigger_reserved_translation(
    app: AppHandle,
    handoff: WindowHandoff,
    clipboard_text: String,
    ticket: DispatchTicket,
    original_config: Option<AppConfig>,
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
        approved_current: ticket.replay.as_ref().map(|r| r.current.clone()),
        original_config: original_config.map(Into::into),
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
    if let Err(err) = prepare_translation_window_for_new_request(window, &config, &runtime).await {
        emit_daemon_error(app, "translation-window-recall-failed", err, true);
    }

    // Only a successful show produces a completion marker. Recording one regardless meant a
    // window that never appeared still contributed a fast, passing sample.
    match show_and_focus_translation_window(window) {
        Ok(()) => {
            let marker = if handoff.created {
                "window-show:translation-empty"
            } else {
                "window-shown:translation-recall"
            };
            trace_ui_event(app, marker);
        }
        Err(err) => {
            let message = format!("Failed to show the translation window: {err}");
            emit_daemon_error(app, "translation-window-show-failed", message.clone(), true);
            return Err(message);
        }
    }

    if !wait_for_window(app, &handoff, "translation-window-ui-timeout").await
        || !handoff
            .emit_when("show-existing-translation", (), None, |visible| visible)
            .await?
    {
        return Err("翻译浮窗已关闭或未能完成初始化。".to_owned());
    }

    Ok(())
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

#[cfg(feature = "guest-trial")]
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
    if handoff.created {
        restore_settings_window(window, &config);
    }
    let _ = window.unminimize();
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

/// The explicit translation menu item recalls the editor without reading the clipboard.
async fn handle_tray_primary_action(app: AppHandle) {
    let config = current_config(&app);
    if readiness::should_prompt_for_setup(&config) {
        #[cfg(feature = "guest-trial")]
        if should_show_guest_trial(&app, &config) {
            return show_guest_trial_window(app).await;
        }
        return show_settings_window(app).await;
    }

    show_existing_translation_window(app).await;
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
        let handoff = WindowHandoff {
            window,
            lifetime,
            created: false,
        };
        recall_translation_window(&app, handoff).await?;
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
    let handoff = WindowHandoff {
        window,
        lifetime,
        created: false,
    };
    handoff_empty_translation(&handoff, runtime.inner(), true)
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
                    request_app_exit(actual.app_handle());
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
    let can_recall_by_shortcut =
        readiness::is_translation_ready(&config) && hotkey_registered(app, &config.hotkey);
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

fn prepare_profile_activation(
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
    prepare_profile_activation(&profile, &mut next_config)?;
    #[cfg(windows)]
    if transfer::unconfigured_mcp(&next_config) {
        persist_profile_config(
            &config_state,
            &profiles_state,
            None,
            &mut next_config,
            &mut revision,
            None,
        )?;
        invalidate_readiness_probe_cache(app.state::<ReadinessState>().inner());
        publish_config_update(app, &next_config);
        return Ok(profiles_state.read().unwrap().snapshot());
    }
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

#[cfg(any(windows, target_os = "macos"))]
fn selection_menu_title(p: &desktop::Preferences) -> String {
    let status = match p.selection.as_str() {
        "instant" => "选中即译",
        "icon" => "点击图标",
        "modifier" => p.modifier.as_str(),
        _ => "关闭",
    };
    format!(
        "{} · {}…",
        i18n::text(&p.language, "划词翻译"),
        i18n::text(&p.language, status)
    )
}

#[cfg(all(test, windows))]
#[test]
fn english_selection_menu_and_status_keep_model_identifiers() {
    let mut c = AppConfig::default();
    c.desktop.language = "en".into();
    c.desktop.selection = "icon".into();
    assert_eq!(
        selection_menu_title(&c.desktop),
        "Translate selection · Click icon…"
    );
    c.api_key = "fixture".into();
    c.model = "通用设置".into();
    let ready = readiness::build_runtime_status(&c);
    assert!(ready.summary.contains("Ready"));
    assert!(ready.summary.contains("通用设置"));
    assert_eq!(ready.checklist[1].label, "API URL configured");
    c.api_key.clear();
    assert!(readiness::build_runtime_status(&c)
        .summary
        .contains("API key"));
}

const PAUSE_INDEFINITELY: u64 = 9_007_199_254_740_991;

fn tray_pause_item(until: u64, now: u64) -> (&'static str, &'static str) {
    if until > now {
        ("resume", "恢复自动翻译")
    } else {
        ("pause", "暂停自动翻译")
    }
}

fn tray_pause_change(id: &str, until: u64, now: u64) -> u64 {
    match id {
        "resume" => 0,
        "pause" if until <= now => PAUSE_INDEFINITELY,
        _ => until,
    }
}

struct TrayPauseClock(watch::Sender<u64>);

async fn watch_tray_pause(
    mut deadlines: watch::Receiver<u64>,
    now: impl Fn() -> u64,
    refresh: impl Fn(),
) {
    'changed: loop {
        let until = *deadlines.borrow_and_update();
        if (1..PAUSE_INDEFINITELY).contains(&until) {
            while now() < until {
                tokio::select! {
                    result = deadlines.changed() => {
                        if result.is_err() {
                            return;
                        }
                        continue 'changed;
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
            }
            refresh();
        }
        if deadlines.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tray_pause_tests {
    use super::*;

    #[tokio::test]
    async fn timed_pauses_refresh_the_menu_without_another_event() {
        for minutes in [5, 30] {
            let until = 1000 + minutes * 60;
            let (sender, deadlines) = watch::channel(until);
            let clock = AtomicU64::new(1000);
            let (done, mut refreshed) = tokio::sync::mpsc::unbounded_channel();
            let task = tokio::spawn(watch_tray_pause(
                deadlines,
                move || clock.swap(until, Ordering::Relaxed),
                move || done.send(()).unwrap(),
            ));
            let wake = tokio::time::timeout(Duration::from_secs(3), refreshed.recv()).await;
            assert_eq!(wake, Ok(Some(())));
            drop(sender);
            task.await.unwrap();
            assert_eq!(refreshed.recv().await, None);
        }
    }

    #[test]
    fn an_open_resume_item_cannot_pause_again_after_expiry() {
        for minutes in [5, 30] {
            let until = 1000 + minutes * 60;
            let (id, text) = tray_pause_item(until, 1000);
            assert_eq!(text, "恢复自动翻译");
            assert_eq!(tray_pause_change(id, until, until - 1), 0);
            assert_eq!(tray_pause_change(id, until, until), 0);
            assert_eq!(tray_pause_item(until, until).1, "暂停自动翻译");
        }
    }

    #[test]
    fn repeated_pause_and_resume_actions_are_idempotent() {
        let pause = tray_pause_item(0, 1000).0;
        let until = tray_pause_change(pause, 0, 1000);
        assert_eq!(until, PAUSE_INDEFINITELY);
        assert_eq!(tray_pause_change(pause, until, 1001), until);
        let (resume, text) = tray_pause_item(until, 1002);
        assert_eq!(text, "恢复自动翻译");
        assert_eq!(tray_pause_change(resume, until, 1002), 0);
        assert_eq!(tray_pause_change(resume, 0, 1003), 0);
    }
}

fn build_tray_menu(app: &AppHandle) -> Result<Menu<tauri::Wry>, String> {
    let config = current_config(app);
    let tr = |label: &'static str| i18n::text(&config.desktop.language, label);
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
    let profiles_submenu = Submenu::with_items(app, tr("配置方案"), true, &profile_refs)
        .map_err(|e| format!("Failed to build tray Profiles submenu: {}", e))?;

    // Direct actions first: the menu bar is the always-available control surface, so opening the
    // translator and pausing automatic translation must not require a trip through Settings.
    let open_item = MenuItem::with_id(
        app,
        TRAY_OPEN_TRANSLATION_ID,
        tr("打开翻译"),
        true,
        None::<&str>,
    )
    .map_err(|e| format!("Failed to build tray Open item: {}", e))?;
    let copy_supported = capabilities::automatic_clipboard_supported();
    let copy_item = CheckMenuItem::with_id(
        app,
        TRAY_COPY_ID,
        tr("复制后翻译"),
        copy_supported,
        config.aura_mode_enabled,
        None::<&str>,
    )
    .map_err(|e| format!("Failed to build tray copy item: {}", e))?;
    let item = |id: &str, title: &str| {
        MenuItem::with_id(app, id, title, true, None::<&str>).map_err(|e| e.to_string())
    };
    let dash = item("dashboard", tr("打开仪表盘"))?;
    #[cfg(any(windows, target_os = "macos"))]
    let bubble_actions = Submenu::with_items(
        app,
        tr("划词图标与浮窗"),
        true,
        &[
            &item("bubble-confirm", tr("确认翻译选区"))?,
            &item("bubble-copy", tr("复制译文"))?,
            &item("bubble-pin", tr("固定或取消固定"))?,
            &item("bubble-close", tr("关闭浮窗"))?,
        ],
    )
    .map_err(|e| e.to_string())?;
    let hist = item("history", tr("历史记录"))?;
    #[cfg(any(windows, target_os = "macos"))]
    let selection_link = item("selection", &selection_menu_title(&config.desktop))?;
    let (pause_id, pause_label) = tray_pause_item(config.desktop.paused_until, desktop::now());
    let pause = item(pause_id, tr(pause_label))?;
    let a = app
        .state::<selection::SelectionState>()
        .last
        .read()
        .unwrap()
        .clone();
    let app_toggle = MenuItem::with_id(
        app,
        "app-toggle",
        if a.id.is_empty() {
            tr("应用管理").to_string()
        } else {
            format!(
                "{} · {}",
                if config.desktop.app_enabled(&a.id) {
                    tr("停用")
                } else {
                    tr("启用")
                },
                a.name
            )
        },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let mode = CheckMenuItem::with_id(
        app,
        "mode",
        tr("Aura 模式"),
        true,
        config.desktop.mode == "aura",
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let actions_separator = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("Failed to build tray separator: {}", e))?;

    let settings_item = MenuItem::with_id(app, "settings", tr("设置"), true, None::<&str>)
        .map_err(|e| format!("Failed to build tray Settings item: {}", e))?;
    let separator = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("Failed to build tray separator: {}", e))?;
    let quit_item = MenuItem::with_id(app, "quit", tr("退出"), true, None::<&str>)
        .map_err(|e| format!("Failed to build tray Quit item: {}", e))?;

    Menu::with_items(
        app,
        &[
            &dash,
            &open_item,
            &mode,
            &pause,
            &app_toggle,
            &hist,
            #[cfg(any(windows, target_os = "macos"))]
            &selection_link,
            #[cfg(any(windows, target_os = "macos"))]
            &bubble_actions,
            &copy_item,
            &actions_separator,
            &profiles_submenu,
            &settings_item,
            &separator,
            &quit_item,
        ],
    )
    .map_err(|e| format!("Failed to build tray menu: {}", e))
}

/// Toggle only the clipboard trigger. Display mode and selection are independent.
async fn toggle_copy_from_tray(app: &AppHandle) -> Result<(), String> {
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
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        if let Err(error) = sync_tray_menu(&handle) {
            emit_daemon_error(&handle, "tray-menu-sync-failed", error, true);
        }
    }) {
        emit_daemon_error(app, "tray-menu-sync-failed", error.to_string(), true);
    }
}

fn hotkey_registered(app: &AppHandle, hotkey: &str) -> bool {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        capabilities::native_shortcuts_supported()
            && hotkey::parse_hotkey(hotkey)
                .is_ok_and(|key| app.global_shortcut().is_registered(key))
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        false
    }
}

fn register_saved_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    if !capabilities::native_shortcuts_supported() {
        return Err("当前桌面会话不支持全局快捷键。".into());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    hotkey::register_if_missing(
        hotkey,
        |key| app.global_shortcut().is_registered(key),
        |key| {
            app.global_shortcut()
                .register(key)
                .map_err(|e| e.to_string())
        },
    )?;
    Ok(())
}

#[tauri::command]
async fn retry_saved_hotkey(
    app: AppHandle,
    state: State<'_, ConfigState>,
    profiles_state: State<'_, ProfilesState>,
    mutations: State<'_, SettingsMutationState>,
    hotkey: String,
) -> Result<SettingsSnapshot, String> {
    let revision = mutations.0.lock().await;
    if hotkey.is_empty() || state.read().unwrap().hotkey != hotkey {
        return Err("settings_conflict".into());
    }
    register_saved_hotkey(&app, &hotkey).map_err(|error| {
        emit_hotkey_conflict(&app, &hotkey, &error);
        format!("Hotkey save rejected: {error}")
    })?;
    emit_hotkey_registered(&app, &hotkey);
    Ok(settings_snapshot(&app, &state, &profiles_state, *revision))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn restore_previous_hotkey(app: &AppHandle, hotkey: &str) {
    if hotkey.is_empty() {
        return;
    }
    if let Err(err) = register_saved_hotkey(app, hotkey) {
        emit_hotkey_conflict(app, hotkey, err);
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
        .show_menu_on_left_click(!cfg!(target_os = "windows"))
        .on_menu_event(move |app, event| match event.id.as_ref() {
            #[cfg(any(windows, target_os = "macos"))]
            id if id.starts_with("bubble-") => selection::tray_action(app, &id[7..]),
            TRAY_OPEN_TRANSLATION_ID => {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    handle_tray_primary_action(app_handle).await;
                });
            }
            TRAY_COPY_ID => {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = toggle_copy_from_tray(&app_handle).await {
                        emit_daemon_error(&app_handle, "copy-toggle-failed", err, true);
                    }
                });
            }
            "dashboard" | "history" | "settings" | "selection" | "mode" | "pause" | "resume"
            | "app-toggle" => {
                let app = app.clone();
                let id = event.id.as_ref().to_owned();
                tauri::async_runtime::spawn(async move {
                    let a = app
                        .state::<selection::SelectionState>()
                        .last
                        .read()
                        .unwrap()
                        .clone();
                    if matches!(id.as_str(), "pause" | "resume" | "mode")
                        || id == "app-toggle" && !a.id.is_empty()
                    {
                        let mutations = app.state::<SettingsMutationState>();
                        let mut rev = mutations.0.lock().await;
                        if matches!(id.as_str(), "pause" | "resume") {
                            let until = current_config(&app).desktop.paused_until;
                            if id != tray_pause_item(until, desktop::now()).0 {
                                refresh_tray_menu(&app);
                                return;
                            }
                        }
                        match persist_global_config_change(
                            &app.state::<ConfigState>(),
                            &mut rev,
                            |c| {
                                let p = &mut c.desktop;
                                match id.as_str() {
                                    "pause" | "resume" => {
                                        p.paused_until =
                                            tray_pause_change(&id, p.paused_until, desktop::now())
                                    }
                                    "mode" => {
                                        p.mode =
                                            if p.mode == "aura" { "normal" } else { "aura" }.into()
                                    }
                                    _ => {
                                        let on = !p.app_enabled(&a.id);
                                        let key = p.rule_id(&a.id).into_owned();
                                        let r = p.rules.entry(key).or_default();
                                        r.name = a.name;
                                        r.enabled = (on != p.default_on).then_some(on);
                                    }
                                }
                            },
                        ) {
                            Ok(c) => publish_config_update(&app, &c),
                            Err(e) => emit_daemon_error(&app, "tray", e, true),
                        }
                    } else {
                        show_settings_window(app.clone()).await;
                        let page = match id.as_str() {
                            "history" => "history",
                            "settings" => "system",
                            "selection" => "general",
                            "app-toggle" => "apps",
                            _ => "overview",
                        };
                        let _ = app.emit_to(
                            tauri::EventTarget::webview_window(SETTINGS_WINDOW_LABEL),
                            "dashboard-page",
                            page,
                        );
                    }
                });
            }
            "quit" => request_app_exit(app),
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
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                #[cfg(target_os = "windows")]
                {
                    let app = tray.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        show_settings_window(app).await;
                    });
                }
            }
        })
        .build(app)
        .map_err(|e| format!("Failed to build tray icon: {}", e))?;

    let (sender, deadlines) = watch::channel(current_config(app).desktop.paused_until);
    app.manage(TrayPauseClock(sender));
    let tray = app.clone();
    tauri::async_runtime::spawn(watch_tray_pause(deadlines, desktop::now, move || {
        refresh_tray_menu(&tray);
    }));
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn register_startup_hotkey(app: &AppHandle) {
    restore_previous_hotkey(app, &current_config(app).hotkey);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
async fn handle_hotkey_pressed(app: AppHandle) {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    let config = current_config(&app);
    #[cfg(feature = "guest-trial")]
    if should_show_guest_trial(&app, &config) {
        show_guest_trial_window(app).await;
        return;
    }
    if !interaction::is_ready(&config) {
        show_settings_window(app).await;
        return;
    }
    let input = match selection::explicit_selection(&app, || {
        app.clipboard().read_text().unwrap_or_default()
    })
    .await
    {
        Ok(input) => input,
        Err(message) => {
            emit_daemon_error(&app, "hotkey-selection-unavailable", message, true);
            notify_shell_background(
                &app,
                "快捷键翻译",
                message,
                &[TRANSLATION_WINDOW_LABEL, SETTINGS_WINDOW_LABEL],
            );
            return;
        }
    };
    let handoff = match ensure_window(&app, TRANSLATION_WINDOW_LABEL).await {
        Ok(window) => window,
        Err(err) => {
            emit_daemon_error(&app, "translation-window-create-failed", err, false);
            return;
        }
    };

    let trimmed = input.trim().to_string();
    let wants_reservation = !trimmed.is_empty();
    let ticket = if wants_reservation {
        let candidate_identity = interaction::RequestIdentity::from_config(&trimmed, &config);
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
        matches_last_request: wants_reservation && ticket.is_none(),
    });

    match outcome {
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
            trace_ui_event(&app, "recall-requested");
            let _ = recall_translation_window(&app, handoff).await;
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

// Only the primary instance may touch config, prune history or migrate secrets.
fn load_primary_state(app: &AppHandle) -> StartupLoadIssues {
    let (mut config, config_load_issues) = AppConfig::load_with_issues();
    if !capabilities::automatic_clipboard_supported() {
        config.aura_mode_enabled = false;
    }
    let (mut history, mut history_load_issues) =
        history::TranslationHistoryStore::load_with_issues();
    if let Err(e) = history.set_policy(&config.desktop) {
        history_load_issues.push(e)
    }
    let (profiles, profiles_load_issues) = profiles::TranslationProfilesStore::load_with_issues();
    let config_state: ConfigState = Arc::new(RwLock::new(config));
    let history_state: HistoryState = Arc::new(Mutex::new(history));
    let profiles_state: ProfilesState = Arc::new(RwLock::new(profiles));
    app.manage(config_state);
    app.manage(history_state);
    app.manage(profiles_state);
    StartupLoadIssues {
        config: config_load_issues,
        profiles: profiles_load_issues,
        history: history_load_issues,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Launch {
    #[default]
    Normal,
    Login,
    Translate,
    Settings,
}

impl Launch {
    fn parse(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) -> Self {
        args.into_iter()
            .skip(1)
            .map(|arg| match arg.as_ref().to_str() {
                Some("--settings") => Self::Settings,
                Some("--translate") => Self::Translate,
                Some("--login") => Self::Login,
                _ => Self::Normal,
            })
            .max()
            .unwrap_or_default()
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(feature = "dsh-companion")]
    if !dsh::handshake() {
        return;
    }
    #[cfg(all(feature = "dsh-companion", debug_assertions))]
    if std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--check-dsh-pipes")) {
        dsh::check_development_pipes();
        return;
    }
    let process_start = ProcessStart(Instant::now());
    diagnostics::install_panic_hook();
    let readiness_state: ReadinessState = Arc::new(RwLock::new(ReadinessProbeCache::default()));
    let ui_ready_state = UiReadyState::default();
    let runtime_state: RuntimeState = Arc::new(Mutex::new(AppRuntimeState::default()));

    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let (wake, mut activations) = watch::channel(Launch::Normal);
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(move |_, args, _| {
        let launch = Launch::parse(args);
        if launch != Launch::Login {
            // Coalesce rapid clicks, including those arriving during startup.
            wake.send_replace(launch);
        }
    }));
    #[cfg(windows)]
    let builder = builder.manage(transfer::Pending::default());
    #[cfg(feature = "guest-trial")]
    let builder = builder.manage(guest_trial::GuestTrial::from_environment());
    let mut builder = builder
        .manage(selection::SelectionState::default())
        .manage(network::Clients::default())
        .manage(SettingsMutationState::default())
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

    #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder
        .invoke_handler(tauri::generate_handler![
            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            updates::update_status,
            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            updates::check_for_update,
            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            updates::install_update,
            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            updates::cancel_update,
            get_config,
            diagnostics::copy_diagnostics,
            diagnostics::report_frontend_error,
            #[cfg(windows)]
            diagnostics::open_local_folder,
            #[cfg(windows)]
            transfer::export_backup,
            #[cfg(windows)]
            transfer::preview_backup,
            #[cfg(windows)]
            transfer::commit_backup,
            #[cfg(windows)]
            transfer::cancel_backup,
            autostart::get_autostart,
            autostart::set_autostart,
            desktop::discover_models,
            selection::applications,
            selection::accept_selection,
            selection::bubble_bounds,
            selection::bubble_pin,
            selection::dismiss_bubble,
            get_settings_snapshot,
            recovery::recover_data_file,
            retry_saved_hotkey,
            get_provider_defaults,
            get_system_capabilities,
            get_translation_profiles,
            create_translation_profile,
            rename_translation_profile,
            activate_translation_profile,
            delete_translation_profile,
            get_translation_history,
            copy_translation_history_entry,
            delete_translation_history_entry,
            clear_translation_history,
            replay_translation_history_entry,
            probe_provider,
            mark_ui_ready,
            respond_to_exit,
            set_automatic_clipboard_blocked,
            save_config,
            set_window_pinned,
            trial_translate,
            release_request_reservation,
            save_window_placement,
            open_translation_editor,
            start_new_translation,
            open_translation_settings,
            dismiss_translation_window,
            read_translation_clipboard,
            copy_result_to_clipboard,
            #[cfg(feature = "guest-trial")]
            guest_trial::get_guest_trial_status,
            #[cfg(feature = "guest-trial")]
            guest_trial::guest_trial_translate,
            translate::translate_text,
            translate::cancel_translate
        ])
        .setup(move |app| {
            #[cfg(feature = "dsh-companion")]
            {
                let handle = app.handle().clone();
                dsh::attach(move || handle.exit(0))?;
            }
            trace_ui_event(app.app_handle(), "setup-start");
            diagnostics::start();
            let startup_load_issues = load_primary_state(app.app_handle());
            let recovery = recovery::Pending::startup(&startup_load_issues);
            let needs_recovery = !recovery.files().is_empty();
            app.manage(recovery);

            if let Err(err) =
                initialize_profiles_and_secrets(app.app_handle(), &startup_load_issues)
            {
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

            #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
            updates::start(app.app_handle(), startup_config.desktop.check_updates);
            #[cfg(windows)]
            let foreground = {
                let wake = app.state::<Arc<tokio::sync::Notify>>().inner().clone();
                let (events, foreground) = windows_events::Events::start(wake);
                app.manage(events);
                foreground
            };
            selection::spawn(
                app.app_handle(),
                #[cfg(windows)]
                foreground,
            );
            if capabilities::automatic_clipboard_supported() {
                clipboard_monitor::spawn(app.app_handle());
            }

            #[cfg(windows)]
            {
                let handle = app.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    while activations.changed().await.is_ok() {
                        let target = *activations.borrow_and_update();
                        if target == Launch::Translate
                            && interaction::is_ready(&current_config(&handle))
                        {
                            show_existing_translation_window(handle.clone()).await;
                        } else {
                            show_settings_window(handle.clone()).await;
                        }
                    }
                });
            }
            let launch = Launch::parse(std::env::args_os());
            if tray_ready && launch == Launch::Login {
                return Ok(());
            }
            #[cfg(feature = "guest-trial")]
            if !needs_recovery
                && launch != Launch::Settings
                && should_show_guest_trial(app.app_handle(), &startup_config)
            {
                tauri::async_runtime::spawn(show_guest_trial_window(app.handle().clone()));
                return Ok(());
            }
            if needs_recovery {
                tauri::async_runtime::spawn(show_settings_window(app.handle().clone()));
            } else if launch == Launch::Translate && interaction::is_ready(&startup_config) {
                tauri::async_runtime::spawn(show_existing_translation_window(app.handle().clone()));
            } else if should_show_settings_on_startup(&startup_config)
                || !tray_ready
                || matches!(launch, Launch::Settings | Launch::Translate)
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
        .run(|app, event| {
            #[cfg(windows)]
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(events) = app.try_state::<windows_events::Events>() {
                    events.stop();
                }
            }
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                #[cfg(target_os = "linux")]
                if linux_desktop::tray_available(app) {
                    api.prevent_exit();
                    return;
                }
                if app.get_webview_window(TRANSLATION_WINDOW_LABEL).is_some() {
                    api.prevent_exit();
                    request_app_exit(app);
                }
            }
        });
}

#[test]
fn launch_only_honors_explicit_window_switches() {
    assert_eq!(Launch::parse(["--settings"]), Launch::Normal);
    assert_eq!(Launch::parse(["aura", "--login"]), Launch::Login);
    assert_eq!(Launch::parse(["aura", "--translate"]), Launch::Translate);
    assert_eq!(
        Launch::parse(["aura", "--settings", "--login"]),
        Launch::Settings
    );
    assert_eq!(
        Launch::parse(["aura", "--settings=foo", "other"]),
        Launch::Normal
    );
}

#[test]
fn exit_answers_cannot_outlive_the_request_or_its_editor() {
    use ExitDecision::*;
    let mut state = WindowReadiness::default();
    assert!(!state.accept_exit_decision(1, Exit));
    state.pending_exit = Some(1);
    assert!(state.accept_exit_decision(1, Prompt));
    assert!(state.accept_exit_decision(1, Cancel));
    assert!(!state.accept_exit_decision(1, Exit));
    state.pending_exit = Some(2);
    assert!(!state.accept_exit_decision(1, Exit));
    assert!(state.accept_exit_decision(2, Exit));
    assert!(!state.accept_exit_decision(2, Exit));
    state.pending_exit = Some(3);
    state.destroyed = true;
    assert!(!state.accept_exit_decision(3, Exit));
}

#[cfg(test)]
mod editor_size_tests {
    use super::*;

    fn unpinned(width: f64, height: f64) -> AppConfig {
        AppConfig {
            window_pinned: false,
            pinned_translation_placement: Some(WindowPlacement {
                x: 800.,
                y: 360.,
                width: Some(width),
                height: Some(height),
                monitor: None,
            }),
            ..AppConfig::default()
        }
    }

    #[test]
    fn unpinned_size_survives_new_text_and_reopening_saved_preferences() {
        let config = unpinned(720., 460.);
        let saved = serde_json::to_string(&config).unwrap();
        let restored = serde_json::from_str(&saved).unwrap();
        for prefs in [&config, &restored] {
            assert_eq!(
                translation_window_size(prefs, None),
                LogicalSize::new(720., 460.)
            );
        }
        assert_eq!(
            translation_window_size(&AppConfig::default(), None),
            LogicalSize::new(880., 520.)
        );
    }

    #[test]
    fn unpinned_size_fits_the_target_work_area() {
        let area = LogicalWorkArea {
            x: -640.,
            y: 0.,
            width: 640.,
            height: 400.,
        };
        let size = translation_window_size(&unpinned(1100., 650.), Some(&area));
        assert!(size.width >= 360. && size.width <= area.width);
        assert!(size.height >= 300. && size.height <= area.height);
        let margin = translation_margin(&area, size.width, size.height);
        let (x, y) = clamp_logical_origin(&area, size.width, size.height, 800., 360., margin);
        assert!(x >= area.x && x + size.width <= area.x + area.width);
        assert!(y >= area.y && y + size.height <= area.y + area.height);
        assert_eq!(
            translation_window_size(&unpinned(500., 320.), Some(&area)),
            LogicalSize::new(500., 320.)
        );
    }

    #[test]
    fn pinned_position_stays_at_the_saved_work_area_edge() {
        let area = LogicalWorkArea {
            x: 0.,
            y: 0.,
            width: 1920.,
            height: 1080.,
        };
        assert_eq!(
            clamp_logical_origin(&area, 720., 460., 0., 40., 0.),
            (0., 40.)
        );
    }
}

#[cfg(test)]
mod settings_mutation_tests {
    use super::{
        preserve_runtime_config_fields, require_current_settings, AppConfig, WindowPlacement,
    };

    #[test]
    fn changing_selection_or_history_cannot_bypass_service_validation() {
        let old = AppConfig::default();
        let mut next = old.clone();
        assert!(!super::preferences_only(&old, &next));
        next.desktop.selection = "instant".into();
        next.desktop.keep = 10;
        assert!(super::preferences_only(&old, &next));
        for change in [
            |c: &mut AppConfig| c.api_key = "test".into(),
            |c: &mut AppConfig| c.model.push_str("-new"),
            |c: &mut AppConfig| c.active_profile_id = "another".into(),
            |c: &mut AppConfig| c.api_base_url.push_str("/new"),
            |c: &mut AppConfig| c.recipe.args.push("arg".into()),
        ] {
            let mut mixed = next.clone();
            change(&mut mixed);
            assert!(!super::preferences_only(&old, &mixed));
        }
    }

    #[test]
    fn appearance_changes_alone_keep_pinned_results() {
        let old = AppConfig::default();
        let mut display = old.clone();
        display.desktop.face = "serif".into();
        display.desktop.font = 23;
        display.desktop.opacity = 85;
        display.desktop.reduced = true;
        display.desktop.theme = "dark".into();
        assert!(super::appearance_only(&old, &display));
        for change in [
            |c: &mut AppConfig| c.desktop.local_only = true,
            |c: &mut AppConfig| c.desktop.selection = "instant".into(),
            |c: &mut AppConfig| c.aura_mode_enabled = true,
            |c: &mut AppConfig| c.desktop.history = "none".into(),
            |c: &mut AppConfig| c.desktop.default_on = false,
            |c: &mut AppConfig| c.api_base_url.push_str("/other"),
            |c: &mut AppConfig| c.recipe.prompt = "different".into(),
        ] {
            let mut mixed = display.clone();
            change(&mut mixed);
            assert!(!super::appearance_only(&old, &mixed));
        }
    }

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

#[cfg(test)]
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
    fn bubble_flips_above_the_cursor_at_the_bottom_edge() {
        assert!(super::translation_y(22., 75., 10., 700.) > 22.);
        assert!(super::translation_y(720., 75., 10., 700.) < 645.);
    }

    #[test]
    fn changed_tool_arguments_or_privacy_cannot_complete_an_old_trial() {
        let saved = AppConfig::default();
        let mut changed = saved.clone();
        changed.recipe.args.push("new".into());
        assert!(!same_trial_config(&saved, &changed));
        let mut changed = saved.clone();
        changed.desktop.local_only = true;
        assert!(!same_trial_config(&saved, &changed));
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
    fn entering_incognito_forgets_the_completed_hotkey_match() {
        let (_, lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let known = identity("same");
        state
            .record(known.clone(), None, lifetime.clone(), 1)
            .unwrap();
        assert!(state.reserve(known.clone(), &lifetime, Explicit).is_none());
        state.enter_incognito();
        assert!(state.reserve(known, &lifetime, Explicit).is_some());
    }

    #[test]
    fn history_reservation_requires_the_approved_destination_at_dispatch() {
        let (_, lifetime) = window_lifetime();
        let mut state = TranslationRuntimeState::default();
        let config = AppConfig::default();
        let approval = super::ReplayApproval {
            entry_id: "saved".into(),
            current: serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap(),
        };
        let mut changed = config.clone();
        changed.api_base_url = "https://c.invalid".into();
        assert!(approval.current.check(&changed).is_err());
        assert!(approval.current.check(&config).is_ok());
        let approved = identity("saved");
        let ticket = state
            .reserve(
                approved.clone(),
                &lifetime,
                DispatchOrigin::History(&approval),
            )
            .unwrap();
        let other = RequestIdentity::from_config("saved", &changed);
        assert_eq!(
            state.record(other, Some(ticket.id), lifetime.clone(), 1),
            None
        );
        assert_eq!(
            state.record(approved, Some(ticket.id), lifetime, 1),
            Some(false)
        );
    }

    #[test]
    fn replacing_the_result_with_an_empty_editor_keeps_pending_work_reserved() {
        let (_window, lifetime) = window_lifetime();
        let displayed = identity("Finished translation");
        let pending = identity("Preparing translation");
        let mut state = TranslationRuntimeState::default();
        assert_eq!(
            state.record(displayed.clone(), None, lifetime.clone(), 1),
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
            state.record(a.clone(), Some(old_a.id), lifetime.clone(), 1),
            None
        );
        assert!(state.reserve(a.clone(), &lifetime, Explicit).is_none());
        let mut actual = a.clone();
        actual.model = "Updated model after the reservation".to_owned();
        assert_eq!(
            state.record(actual.clone(), Some(new_a.id), lifetime.clone(), 1),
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
            state.record(a, Some(explicit.id), lifetime.clone(), 1),
            Some(false)
        );

        let auto = state.reserve(b.clone(), &lifetime, Automatic(0)).unwrap();
        assert_eq!(
            state.record(b.clone(), Some(auto.id), lifetime.clone(), 1),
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
            state.record(source.clone(), Some(queued.id), lifetime.clone(), 1),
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
            state.record(source.clone(), Some(new_ticket.id), current.clone(), 1),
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
            state.record(displayed.clone(), None, old.clone(), 1),
            Some(false)
        );
        let cancelled = state.reserve(source.clone(), &old, Explicit).unwrap();

        window.readiness.send_modify(|state| state.dismissals += 1);
        assert!(!old.wait_until_ready().await);
        let current = WindowLifetime::new(window.clone());
        window.readiness.send_modify(|state| state.ready = true);
        assert!(current.wait_until_ready().await);
        assert_eq!(
            state.record(source.clone(), Some(cancelled.id), current.clone(), 1),
            None
        );
        assert!(state.reserve(displayed, &current, Explicit).is_none());
        assert!(state.reserve(source, &current, Explicit).is_some());
    }
}

#[cfg(test)]
mod p2_tests {
    use super::apply_history_profile;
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
            stdio_binding: None,
            usage: None,
            status: TranslationHistoryStatus::Success,
            created_at_ms: 1,
        };
        let profiles = TranslationProfilesStore {
            active_profile_id: active_config.active_profile_id.clone(),
            profiles: vec![TranslationProfile {
                recipe: Default::default(),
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

        let mut replay = active_config.clone();
        apply_history_profile(&mut replay, &entry, &profiles).unwrap();
        assert_eq!(replay.api_key, "sk-original");
        assert_eq!(profiles.active_profile_id, active_config.active_profile_id);
    }
}
