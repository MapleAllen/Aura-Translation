# Translation Engine Module Description

## Module Name

Translation Engine

## Purpose

The Translation Engine is the core AI service bridge of Aura Translation. It accepts raw text from the frontend, constructs a structured prompt, and forwards the request to any **OpenAI-compatible chat completions endpoint** (DeepSeek, OpenRouter, Ollama, or self-hosted) with streaming enabled. It relays each translated token back to the UI in real time via Tauri event emission, allowing the user to watch the translation appear word-by-word rather than waiting for the full response.

The module targets any **OpenAI-compatible endpoint**, including self-hosted open-source models (e.g. Ollama running locally), so users who require privacy can operate the application entirely offline. Provider selection (DeepSeek, OpenRouter, Ollama), base URL, model list, and auth header format are driven by `AppConfig` and a centralized Rust provider mapping.

## Current Implementation

`TranslationWindowView.svelte` invokes `translate_text` with the source, language pair, provider settings, and request ID. The Rust handler builds a JSON body for `/chat/completions` with `"stream": true` and a temperature of `0.3`. A shared `reqwest::Client` reuses connection pools across requests. DeepSeek and OpenRouter use bearer authentication, OpenRouter also gets referer headers, and local Ollama needs no auth header.

Before the HTTP call, the command registers a `tokio::sync::oneshot` cancellation channel by `request_id`. A byte buffer assembles complete SSE lines before decoding them as UTF-8. Each non-empty `delta.content` becomes a `translation-chunk` event, and usage frames can arrive after the provider's last text.

The engine completes a translation after a `data: [DONE]` frame or after a clean end of the response following `finish_reason: "stop"`. Completion also requires readable text. A stream that closes without either completion signal, a blank output, or an explicit unsuccessful finish reason emits `translation-error` and records a failed request. The translation window keeps the original available, and history only stores a successful result after normal completion.

`cancel_translate` keeps the highest cancelled request ID for the calling window. Under the same lock it signals active requests up to that ID. If cancellation arrives before registration, those requests stop before contacting the provider or writing history. A new native window starts a fresh sequence, and translation events are delivered only to the window that started the request.

Transient network errors (connection failures, timeouts, HTTP 5xx) are retried with exponential back-off: 1 initial request plus up to 3 retries with delays of 200 ms, 600 ms, and 1800 ms. A `translation-retry { request_id, attempt }` event is emitted before each retry so the UI can indicate activity. HTTP 4xx errors (auth failure, bad request) are surfaced immediately without retry.

### Timeouts

The shared client is built by `build_http_client()` with an explicit `connect_timeout` (10 s) and `timeout` (45 s). `reqwest::Client::new()`, used previously, applied no timeout at all, so a provider that accepted a request and then went silent left the UI waiting indefinitely.

All attempts, retry delays, and stream reads share one 45-second deadline. Cancellation can
interrupt any of these stages. The desktop popup waits for a completion or a visible error.

Transport failures are rendered by `describe_transport_error()`, which appends the underlying cause chain. `reqwest::Error`'s own `Display` stops at "error sending request for url (...)", which hid whether the request timed out, the connection was refused, or DNS failed.

### First-run trial translation

`trial_translate` runs one real translation for onboarding and returns the text to the caller instead of streaming it through the translation-window events, which are not mounted while Settings is in front. It uses a `CollectingSink` that reuses the same streaming engine rather than a second request path. Inputs are validated by `validate_trial_inputs()` before any network call, and nothing from the trial is persisted.

Language directionality is controlled by a system prompt: when `source_lang == "auto"`, the prompt asks the model to auto-detect and translate; otherwise it explicitly names both languages.

### Capabilities

**Core workflow**
- Accepts `text`, `source_lang`, `target_lang`, `api_key`, `model`, `request_id`, `api_base_url`, and `provider` as command arguments
- Auto-detects source language when `source_lang == "auto"`
- Posts to `{api_base_url}/chat/completions` with `"stream": true`
- Uses temperature `0.3` for deterministic, professional translation quality
- Streams tokens using a byte buffer for complete SSE lines and keeps provider token usage when available
- Retries transient failures with exponential back-off (1 initial request plus up to 3 retries, 200/600/1800 ms)

**Event protocol**
- Emits `translation-chunk ({ request_id, content })` for each non-empty delta token
- Emits `translation-done ({ request_id })` on completed translations or to acknowledge cancellation
- Emits `translation-error ({ request_id, message })` on non-retryable failure, retry exhaustion, malformed SSE JSON, interrupted streams, or empty output
- Emits `translation-usage ({ request_id, usage })` when the provider supplies usage statistics
- Emits `translation-retry ({ request_id, attempt })` before each retry attempt

**Request cancellation**
- Each request is assigned a `request_id: u64` by the frontend
- Each native window scopes its cancellation registry and stores active senders by `request_id`
- The entire request runs under `tokio::select!`, with a cancellation receiver and the shared deadline
- Cancellation of an active stream emits `translation-done` as an acknowledgement and leaves the source available for another attempt
- Registry entries are cleaned up on completion, error, or cancellation
- `cancel_translate(request_id)` Tauri command triggers cancellation from the frontend

**Connection pooling**
- A single `reqwest::Client` is created at app startup and shared across all invocations via `tauri::State<Client>`
- Connection pools are reused across consecutive translations, avoiding per-request TLS handshake overhead

**Model selection**
- Supports provider default model lists from `AppConfig`, including `deepseek-chat`, `deepseek-reasoner`, OpenRouter defaults, and local Ollama model names; model name is passed directly by the caller

**Error handling**
- Non-retryable network errors surface as `translation-error` events immediately
- HTTP non-2xx errors include the status code and raw body text; 4xx errors are surfaced immediately, 5xx errors are retried
- Stream read failures produce a `Stream error: …` event
- After all retry attempts are exhausted, the last error is surfaced as `translation-error { request_id, message }`

## Architecture

The service uses Tauri commands, a shared `reqwest::Client`, and cancellation state owned by each native translation window. Rust reads the stream through `futures_util::StreamExt` and checks cancellation with `tokio::select!`.

### Rust Backend (`src-tauri/src/`)

- `translate.rs`
  - The cancellation registry keeps active senders and the highest cancelled request ID
  - `translate_text` registers a live request, delegates to the streaming engine, and releases its registration at completion
  - `translate_stream_with_sink` owns the deadline, cancellation, and final event for `stream_translation`
  - `cancel_translate` cancels a request within its translation window
  - `StreamChunk` / `StreamChoice` / `StreamDelta`: private deserialization structs for the OpenAI-compatible SSE JSON format
  - A byte buffer keeps incomplete SSE lines across network chunks

### Integration Points

- `src-tauri/src/lib.rs`
  - `translate::translate_text` and `translate::cancel_translate`: both registered in the `invoke_handler` at builder construction.
  - `reqwest::Client` is registered as managed Tauri state. The window lifecycle owns its cancellation registry.
- `ui/lib/TranslationWindowView.svelte`
  - `invoke('translate_text', { text, sourceLang, targetLang, apiKey, model, requestId, apiBaseUrl, provider })`: caller passes runtime arguments including a monotonically incrementing request ID; the call is awaited to detect command-level errors.
  - `invoke('cancel_translate', { requestId })`: called when the user clicks the cancel button, changes language mid-stream, or triggers a new translation while one is in progress.
  - `listen('translation-chunk', …)`: ignores stale `request_id` values, accumulates current-request tokens into `translatedText`, and transitions `appState` from `loading` → `streaming` on first token.
  - `listen('translation-done', …)` renders the current completed result. Cancelling invalidates its request ID before this acknowledgement arrives.
  - `listen('translation-error', …)`: ignores stale `request_id` values, transitions `appState` to `error`, and stores the message.

## Current Limitations

- **Buffer edge cases** — malformed `data:` JSON is now surfaced as `translation-error`, but non-`data:` SSE lines are still ignored as comments/metadata.
- **Temperature is hardcoded** — `0.3` cannot be adjusted without a code change; no setting is exposed in the UI or config.

## Future Directions

- Add user-configurable temperature via `AppConfig` with a slider in the Settings panel.
