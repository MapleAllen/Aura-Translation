# Runtime Readiness Module Description

## Module Name

Runtime Readiness

## Purpose

Runtime Readiness evaluates whether Aura has enough configuration to translate and communicates that status to both the daemon and the frontend. Settings uses the saved readiness state to open the appropriate category and show the available translation action. The provider probe lets users test their current API key, model, and endpoint before saving.

## Current Implementation

`readiness.rs` exposes a set of pure functions that inspect `AppConfig` fields without any async I/O (except `probe_provider`, which is async). The module itself still has no managed state of its own, but `lib.rs` now wraps provider probing with a `ReadinessState` cache so repeated probe requests can reuse a recent result for 30 seconds when the provider, base URL, model, and hydrated API key have not changed.

`is_translation_ready(config)` returns `true` when `api_base_url` is non-empty, `model` is non-empty, and the provider's API key requirement is satisfied (`api_key` is non-empty or the provider is Ollama). `should_prompt_for_setup(config)` is its inverse.

`is_translation_ready` has two consumers:

- `handle_tray_primary_action()` opens the online guest editor when the provider needs setup and the
  guest service is configured. It opens Settings when the provider needs setup and guest trial is
  unavailable.
- `interaction::is_ready()` wraps it as the hotkey readiness gate, so an incomplete configuration routes to setup rather than failing a request.

At startup, an unready configuration opens the online guest editor when the guest service is
configured. Otherwise macOS and Linux use the explicit `setup_completed` flag to decide whether
to open Settings. Linux also opens Settings when the tray is unavailable.

`build_runtime_status(config)` constructs a `RuntimeStatus` value containing:
- `level`: `Ready` or `NeedsSetup`
- `summary`: a human-readable Chinese string describing the ready state or the first missing item
- `can_translate_now`: boolean shorthand for `level == Ready`
- `checklist`: four `RuntimeChecklistItem` records (provider, base_url, model, api_key), each with a `code`, a localised `label`, and an `ok` boolean

`probe_provider(client, config)` sends a minimal non-streaming POST to `{api_base_url}/chat/completions` with `max_tokens: 4` and a `"ping"` message. It returns `ok: false` before making a request if the base URL, model, or required API key is missing. A successful HTTP status must include a JSON chat completion with a message object and no provider error. The body limit is 256 KiB for successful HTTP responses. For HTTP errors, 401 reports an authentication failure, 403 reports a permissions issue, 429 reports a rate limit, and other statuses show up to 160 characters of the response body when available.

### Capabilities

**Readiness inspection (synchronous)**
- `is_translation_ready(config)`: checks base URL, model, and API key
- `should_prompt_for_setup(config)`: inverse of `is_translation_ready`
- `build_runtime_status(config)`: structured status with readiness, a summary, and a checklist
  - Checklist codes: `"provider"`, `"base_url"`, `"model"`, `"api_key"`
  - Checklist labels are in Chinese and reflect the active provider's name and the Ollama no-key exception

**Desktop consumers**
- `interaction::is_ready()` exposes `is_translation_ready` as the hotkey readiness gate
- The example translation persists the setup flag when the tested profile and translation settings still match the saved configuration.
- The connection test runs `probe_provider` with the draft configuration. Saving and translating an
  example verifies the provider settings that subsequent translations will use.

**Provider probe (async)**
- `probe_provider(client, config)`: sends a minimal non-streaming completion request
  - Checks preconditions before making any network call
  - Returns structured `ok` + `message` result
  - Adds `HTTP-Referer` and `X-Title` headers for OpenRouter requests
  - Truncates raw error bodies at 160 characters (multibyte-safe via `chars()` iterator)

## Architecture

Stateless utility module. All functions are pure except the provider probe. The `lib.rs`
commands `get_runtime_status` and `probe_provider` expose readiness and connection testing to
the frontend.

### Rust Backend (`src-tauri/src/`)

- `readiness.rs`
  - `RuntimeStatusLevel`: `Ready | NeedsSetup` (serialised as `"ready" | "needs_setup"`)
  - `RuntimeChecklistItem`: `{ code: String, label: String, ok: bool }`
  - `RuntimeStatus`: `{ level, summary, can_translate_now, checklist }`
  - `ProviderProbeResult`: `{ ok: bool, message: String }`
  - `is_translation_ready(config: &AppConfig) -> bool`
  - `should_prompt_for_setup(config: &AppConfig) -> bool`
  - `build_runtime_status(config: &AppConfig) -> RuntimeStatus`
  - `probe_provider(client: &Client, config: &AppConfig) -> ProviderProbeResult` (async)
  - `Provider::chat_completions_url(api_base_url)`: resolves the provider's versioned base URL and appends `/chat/completions`
  - `provider_headers(provider, api_key)`: returns `Authorization: Bearer {key}` for DeepSeek; adds `HTTP-Referer` and `X-Title` for OpenRouter; empty for Ollama
  - `preview_body(body, max_chars)`: multibyte-safe truncation via `chars().take(max_chars)`

### Integration Points

- `src-tauri/src/lib.rs`
  - `get_runtime_status()`: calls `readiness::build_runtime_status` with the current `ConfigState` and returns the result
  - `probe_provider()`: hydrates the current API key, checks `ReadinessState`, and only calls `readiness::probe_provider` when the cached result is absent or stale
  - `ReadinessState`: stores the last probe fingerprint, timestamp, and `ProviderProbeResult`; invalidated after successful config persistence
  - Tray setup and config-save flow: call `readiness::build_runtime_status(config)` to keep the tray tooltip summary aligned with the current readiness state
  - Startup: uses `readiness::should_prompt_for_setup(config)` and guest availability to decide
    whether to open the online trial editor

- `ui/lib/SettingsPanel.svelte`
  - Reads current readiness alongside the active profile and config in `get_settings_snapshot`
  - Uses `get_guest_trial_status` with saved readiness to expose the guest editor while the service
    is unconfigured
  - Calls `probe_provider` with the current form when the user clicks the connection test
  - Saves the provider settings before the example translation. If the active profile or translation settings change during the sample, reloads the current settings and offers a retry.

## Current Limitations

- **Provider probe uses `max_tokens: 4`**: the probe request is minimal but still consumes API quota; there is no free "ping" endpoint for OpenAI-compatible providers.
- **No tray icon badge variants yet**: readiness now syncs to the tray tooltip, but the icon itself still does not switch between ready and warning states.
- **Checklist labels are hard-coded in Chinese**: internationalisation requires changing the Rust source.
- **No periodic background readiness check**: readiness is only evaluated on demand (at startup and after settings save), not continuously.

## Future Directions

- Add separate ready/warning tray icon variants so readiness is visible even before the tooltip opens.
- Internationalise checklist labels by moving them to the frontend rather than generating them in Rust.
- Add a `health_check` Tauri command that can be polled by the frontend to detect provider connectivity degradation during a session.
