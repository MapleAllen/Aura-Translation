# Daemon Core Module Description

## Module Name

Daemon Core

## Purpose

The Daemon Core is the system-facing runtime for Aura Translation. It owns startup, tray integration, global hotkey registration, lazy window creation, window positioning, config persistence, translation-profile switching, and the backend commands the frontend consumes. Its job is to keep the app effectively invisible until the user triggers translation or opens Settings, while still exposing enough control to support pinned-window comparison and provider-backed streaming translation.

## Current Implementation

The entry point is `src-tauri/src/lib.rs::run()`, called from `main.rs`. At startup it creates multiple managed state objects:

- a shared `reqwest::Client`
- a `CancellationRegistry`
- a `ConfigState` (`Arc<RwLock<AppConfig>>`)
- a `HistoryState`
- a `ProfilesState`
- a `UiReadyState`
- a `RuntimeState` (clipboard watcher state, translation runtime state)
- an `Arc<tokio::sync::Notify>` used to wake the clipboard monitor when configuration changes
- a `ProcessStart` marker used by opt-in `AURA_TRACE` timing output

The Tauri builder registers the clipboard manager plugin and, on desktop targets, the global shortcut plugin with a builder-level handler. That handler delegates to `handle_hotkey_pressed()`, which asks `interaction::decide_hotkey()` what the press means and then dispatches. Both automatic and manual modes share this one path, so the documented "press again to recall or hide" behaviour holds in both. Instead of assuming the window already exists, the daemon calls `trigger_translation()`, `show_existing_translation_window()`, `show_empty_translation_window()`, or `show_settings_window()`. Each ensures the webview exists, applies current window preferences, shows and focuses the window, waits up to 5 seconds for the frontend to call `mark_ui_ready`, and only then emits the corresponding frontend event.

Window creation is lazy because `tauri.conf.json` sets `"create": false` for the `main` window. `ensure_main_window()` uses `WebviewWindowBuilder::from_config()` to instantiate the configured window when first needed, then attaches a `Focused(false)` listener that re-emits `window-blur` to the frontend.

`AppConfig` is loaded once at startup and kept in managed memory. `get_config` returns that in-memory copy with no disk I/O. `save_config` persists the new config, re-registers the hotkey when required, updates the in-memory state, and synchronizes `window_pinned` onto any already-created main window through `set_always_on_top`.

### Capabilities

**Global hotkey**
- Reads the configured accelerator from `AppConfig.hotkey`
- Registers the startup hotkey via `hotkey::parse_hotkey`
- On trigger, reads the clipboard through `tauri_plugin_clipboard_manager`
- Falls back to `CmdOrCtrl+T` if parsing or registration fails at startup

**Interaction contract (`interaction.rs`)**

`handle_hotkey_pressed()` builds an `interaction::HotkeyContext` and dispatches on
`interaction::decide_hotkey()`:

| Context | Outcome |
|---|---|
| Configuration incomplete | `Unavailable` -> open Settings |
| Clipboard empty | `ShowEmptyState` -> open an editable empty state |
| Same request identity, window visible | `Collapse` -> hide, leaving in-flight work running |
| Same request identity, window hidden | `Recall` -> show the existing result |
| New text | `TranslateNew` -> `trigger_translation()` |

`Collapse` and `Recall` never reach `trigger_translation()`, which is what prevents a repeated
hotkey from issuing a second paid request.

**Clipboard resume baseline**

`ClipboardResumeState::tick()` gates the monitor loop. While automatic translation is off it
returns `Paused` and the loop performs no pasteboard work. The first enabled tick after a pause
returns `ResumeBaseline`: the loop records the current sequence and translates nothing, so text
copied during the pause is never sent when automatic mode returns. Only the tick after that runs
normally.

A request identity (`interaction::RequestIdentity`) covers text, source language, target language,
provider, model, base URL, and profile id. Changing any of them makes the next press a new request
instead of reusing a stale result.

The identity is written by `record_request_identity()` from `translate::translate_text()`, the one
boundary every request passes through — hotkey, clipboard monitor, in-window draft re-translation,
and history replay. Recording it at the hotkey or monitor entry instead described a request that
had not been dispatched yet, so a draft re-translation or a history replay through another profile
could leave the stored identity stale and make a later hotkey press collapse the wrong result.

**Automatic translation toggle**
- The tray menu exposes an `自动翻译` check item backed by `AppConfig.aura_mode_enabled`
- Toggling it routes through `toggle_aura_mode_from_tray()` -> `persist_config_and_sync()`, the
  same persistence path `save_config` uses, so the menu, Settings, and the monitor cannot drift
- The item is disabled on platforms where `get_system_capabilities().aura_mode` is not `Ready`

**Runtime tracing (opt-in)**
- With `AURA_TRACE=1` (or `true`/`yes`), `trace_ui_event()` writes `[aura][trace] {"event":...,"t_ms":...}`
  records to stderr at `setup-start`, `tray-ready`, each window show, and `ui-ready:<label>`
- With the variable unset there is no output and no cost, so the milestone latency thresholds can be
  measured without shipping instrumentation noise

**Lazy window lifecycle**
- Main window is configured with `create: false` and is built only when first needed
- `UiReadyState` prevents backend events from racing ahead of the frontend mount lifecycle
- `mark_ui_ready` is the frontend handshake that flips the ready flag
- `show_translation_window()` emits `trigger-translate` only after the UI is ready
- `show_settings_window()` emits `show-settings` only after the UI is ready

**Window behavior and positioning**
- Applies `window_pinned` to the live Tauri window with `set_always_on_top`
- Uses `current_monitor()` first, then `primary_monitor()` as fallback
- Positions the window inside the monitor work area using the actual window size and a roughly 18 px right/bottom inset
- Supports a resizable frameless window defined in `tauri.conf.json` (`640x460`, min `560x380`)

**System tray / menu bar**
- Builds a tray icon from the default bundled app icon; the tooltip carries the readiness summary
- Left click opens the action menu, which is the always-available control surface
- Menu actions:
  - `打开翻译`: recalls the latest result, or opens Settings when Aura still needs setup
  - `自动翻译`: check item reflecting and toggling `aura_mode_enabled` (disabled when unsupported)
  - `Profiles`: checked submenu for switching the active translation profile
  - `Settings`: opens the dedicated settings window
  - `Quit`: calls `app.exit(0)`
- Right click keeps the previous one-click recall behaviour

**Focus-loss propagation**
- Re-emits `WindowEvent::Focused(false)` as `window-blur`
- Lets the frontend decide whether blur should dismiss the shell based on settings visibility and pin state

**Platform capability reporting**
- Exposes `get_system_capabilities()` returning static platform feature support (`FeatureCapability::Ready` or `FeatureCapability::Unsupported`)
- The frontend relies on this capability payload instead of OS string checks or frontend platform branching
- Platform-specific implementations are gated behind `#[cfg(windows)]` and `#[cfg(target_os = "macos")]`

**Config persistence**
- `AppConfig` fields: `api_key`, `api_key_storage`, `active_profile_id`, `model`, `source_lang`, `target_lang`, `hotkey`, `aura_mode_enabled`, `aura_guard_enabled`, `window_pinned`, `provider`, `api_base_url`, `available_models`, `settings_window_placement`, `pinned_translation_placement`, `setup_completed`, `notifications_enabled`
- Config path: `{config_dir}/aura-translation/config.json`
- Provider API keys default to the system credential store on supported desktop builds; `config.json` keeps an explicit plaintext fallback mode only when the user selects it
- Defaults are provider-aware through custom `Deserialize`
- `setup_completed` is an explicit onboarding flag. When absent from an older file it is inferred
  from translation readiness or a saved settings placement, so upgrading users are not re-onboarded
- `notifications_enabled` defaults to `true` and gates background translation notifications only;
  startup configuration failures are always reported
- Saves are atomic from the filesystem perspective: write to `config.json.tmp`, then rename into place
- Named translation profiles are stored separately in `{config_dir}/aura-translation/profiles.json`

**Hotkey re-registration**
- If `hotkey` changes, `save_config` unregisters all current shortcuts, validates and registers the new one, then persists config
- If new hotkey registration fails, the previous hotkey is restored
- Emits `hotkey-conflict` on registration rejection
- Emits `hotkey-registered` after a successful hotkey save

**Daemon error surface**
- `emit_daemon_error()` pushes structured `daemon-error` events to the frontend
- Used for tray-build failures, window creation failures, UI-ready timeout, hotkey restore failures, and pin-application failures

**Usage telemetry**
- Requests now ask compatible providers to include stream usage metadata.
- The daemon emits `translation-usage` events when prompt, completion, and total token counts arrive.
- Successful history entries persist the usage snapshot so Settings can show token summaries later without recalculating cost.

**Exposed Tauri commands**
- `get_config() -> AppConfig`
- `get_settings_snapshot() -> SettingsSnapshot`
- `get_provider_defaults(provider) -> ProviderDefaults`
- `get_system_capabilities() -> SystemCapabilities`
- `load_provider_api_key(provider) -> Result<String, String>`
- `translation-usage` event payloads when supported by the active provider stream
- `get_translation_profiles() -> TranslationProfilesStore`
- `create_translation_profile(config, name, expected_revision) -> Result<TranslationProfilesStore, String>`
- `rename_translation_profile(profile_id, name) -> Result<TranslationProfilesStore, String>`
- `activate_translation_profile(profile_id) -> Result<TranslationProfilesStore, String>`
- `delete_translation_profile(profile_id) -> Result<TranslationProfilesStore, String>`
- `mark_ui_ready()`
- `save_config(config, expected_revision) -> Result<SettingsSnapshot, String>`
- `set_window_pinned(pinned) -> Result<(), String>`
- `translate_text(...)`
- `trial_translate(config: AppConfig) -> Result<TrialTranslationResult, String>`
- `cancel_translate(request_id)`

## Architecture

Single Tauri application bootstrap in `lib.rs` with companion modules for config, hotkey parsing, and translation streaming.

### Rust Backend (`src-tauri/src/`)

- `lib.rs`
  - `run()`: builds the Tauri application, registers managed state, plugins, tray, commands, and startup hotkey
  - `capabilities::get_system_capabilities()`: returns structured capability status
  - `ensure_main_window()`: lazily creates the main webview from `tauri.conf.json`
  - `wait_for_ui_ready()`: polls `UiReadyState` until the frontend reports readiness or timeout expires
  - `prepare_main_window()`: applies pinning preferences and positions the window
  - `show_translation_window()` / `show_settings_window()`: show the window and emit frontend events after readiness
  - `save_config()`: hotkey-safe config persistence, secret storage coordination, and live pin-state sync

- `config.rs`
  - `Provider`: `DeepSeek | OpenRouter | Ollama`
  - `Provider::default_base_url()` / `default_models()`
  - `AppConfig`: provider-aware config model with custom deserialization defaults
  - `AppConfig::load()` / `save()`

- `secrets.rs`
  - system credential store integration for supported desktop builds
  - one-time migration of legacy plaintext keys
  - provider-scoped secret load/save/delete helpers used by config persistence

- `profiles.rs`
  - profile snapshot/load/save helpers
  - active-profile sync between `profiles.json`, `AppConfig`, and tray switching

- `hotkey.rs`
  - `parse_hotkey()`: parses Electron-style accelerator strings requiring at least one modifier plus an alphanumeric key

- `interaction.rs`
  - Pure interaction decisions with no Tauri types, so they are assertable in CI:
    `RequestIdentity`, `decide_hotkey()`, `decide_clipboard_tick()`, `is_ready()`

- `translate.rs`
  - Request streaming and cancellation backend used by the UI shell

- `main.rs`
  - Calls `aura_translation_lib::run()`

### Window Configuration (`src-tauri/tauri.conf.json`)

- `label: "translation"` for the floating translation bubble
- `label: "settings"` for the dedicated tool window
- both windows are frameless, transparent, hidden at startup, and skipped from the taskbar
- pinning remains runtime-controlled rather than fixed in static config

### Integration Points

- `ui/routes/+page.svelte`
  - `invoke('get_config')`
  - `invoke('save_config', { config })`
  - `invoke('get_translation_profiles')`
  - `invoke('create_translation_profile', { config, name })`
  - `invoke('rename_translation_profile', { profileId, name })`
  - `invoke('activate_translation_profile', { profileId })`
  - `invoke('delete_translation_profile', { profileId })`
  - `invoke('mark_ui_ready')`
  - `listen('trigger-translate')`
  - `listen('show-settings')`
  - `listen('window-blur')`
  - `listen('hotkey-conflict')`
  - `listen('hotkey-registered')`
  - `listen('daemon-error')`

- `src-tauri/src/translate.rs`
  - `translate_text` and `cancel_translate` are registered in the same invoke handler and share the managed HTTP client and cancellation registry

- `src-tauri/capabilities/`
  - Grants include clipboard, global shortcut, window show/hide/focus, and core event permissions required by the shell

## Current Limitations

- **Monitor targeting is still window-centric**: positioning uses the current or primary monitor, not cursor location or tray-edge detection.
- **Automatic mode still polls while enabled**: macOS has no general-purpose pasteboard change notification, so a 275 ms `changeCount()` poll runs while automatic translation is on. While it is off, the loop performs no pasteboard call at all and idles at a 1 s configuration check.
- **No lifecycle log file**: daemon events surface to the UI but are not persisted to rotating logs.
- **UI-ready wait uses polling**: readiness is checked every 25 ms rather than through a one-shot event or condition variable.
- **Linux clipboard monitoring is session-dependent**. X11 uses clipboard text as the pause/resume baseline. Wayland exposes manual paste and input through the translation window.

## Future Directions

- Add cursor-aware multi-monitor positioning and taskbar-edge detection.
- Emit config load failures through the same structured daemon event pathway used elsewhere.
- Add richer tray status/actions beyond the current open, automatic-translation, settings, profile, and quit entries.
- Add history access directly into the tray alongside profile switching.
- Add rotating daemon logs in the app data directory.
- Make window offsets user-configurable in `AppConfig`.
