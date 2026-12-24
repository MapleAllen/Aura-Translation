use crate::selection::valid_token;
use crate::{
    config::{AppConfig, Provider},
    history::TranslationUsage,
    readiness::provider_http_error_message,
};
use futures_util::StreamExt;
use reqwest::{
    header::{HeaderName, HeaderValue},
    Client, Response, StatusCode,
};
use serde::{Deserialize, Serialize};
use std::collections::{hash_map::Entry, HashMap};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;

/// Request IDs increase within one translation WebView. Keep cancellation and registration
/// under the same lock so async IPC arriving out of order cannot restart a canceled request.
#[derive(Default)]
pub(super) struct CancellationRegistry {
    state: Mutex<RequestCancellations>,
}

#[derive(Default)]
struct RequestCancellations {
    cancelled_through: Option<u64>,
    active: HashMap<u64, oneshot::Sender<()>>,
    closed: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum RegistrationError {
    Cancelled,
    AlreadyActive,
}

pub(super) struct RegisteredTranslation<'a> {
    registry: &'a CancellationRegistry,
    pub(super) request_id: u64,
}

impl CancellationRegistry {
    fn register(
        &self,
        request_id: u64,
    ) -> Result<(RegisteredTranslation<'_>, oneshot::Receiver<()>), RegistrationError> {
        let mut state = self.state.lock().unwrap();
        if state.closed || state.cancelled_through.is_some_and(|id| request_id <= id) {
            return Err(RegistrationError::Cancelled);
        }
        let Entry::Vacant(slot) = state.active.entry(request_id) else {
            return Err(RegistrationError::AlreadyActive);
        };
        let (sender, receiver) = oneshot::channel();
        slot.insert(sender);
        Ok((
            RegisteredTranslation {
                registry: self,
                request_id,
            },
            receiver,
        ))
    }

    fn cancel(&self, request_id: u64) {
        let mut state = self.state.lock().unwrap();
        let cutoff = state
            .cancelled_through
            .map_or(request_id, |id| id.max(request_id));
        state.cancelled_through = Some(cutoff);
        // Dropping a sender wakes the same cancellation branch as sending a value.
        state.active.retain(|id, _| *id > cutoff);
    }

    pub(super) fn is_active(&self, request_id: u64) -> bool {
        self.state.lock().unwrap().active.contains_key(&request_id)
    }

    pub(super) fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.active.clear();
    }
}

impl RegisteredTranslation<'_> {
    pub(super) fn while_active<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let state = self.registry.state.lock().unwrap();
        state.active.contains_key(&self.request_id).then(f)
    }
}

impl Drop for RegisteredTranslation<'_> {
    fn drop(&mut self) {
        self.registry
            .state
            .lock()
            .unwrap()
            .active
            .remove(&self.request_id);
    }
}

const ABANDONED_TRANSLATION: &str = "本次翻译已被取消或替换。";

/// How long to wait for the TCP/TLS connection to a provider.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Default deadline for provider I/O, including the response body.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const EMPTY_TRANSLATION_ERROR: &str = "翻译服务未返回译文。请重试。";
const INTERRUPTED_TRANSLATION_ERROR: &str = "服务商提前中断了翻译。请重试，或切换服务商。";

fn optional_usage<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<TranslationUsage>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
}

/// A single delta chunk from the streaming response.
#[derive(Debug, Deserialize)]
struct StreamChoice {
    delta: Option<StreamDelta>,
    message: Option<StreamDelta>,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Vec<StreamChoice>,
    #[serde(default, deserialize_with = "optional_usage")]
    usage: Option<TranslationUsage>,
    error: Option<serde::de::IgnoredAny>,
}

#[derive(Clone, Serialize)]
struct TranslationChunkPayload {
    request_id: u64,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_lang: Option<String>,
}

#[derive(Clone, Serialize)]
struct TranslationDonePayload {
    request_id: u64,
}

#[derive(Clone, Serialize)]
struct TranslationErrorPayload {
    request_id: u64,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
}

#[derive(Clone, Serialize)]
struct TranslationRetryPayload {
    request_id: u64,
    attempt: u8,
}

#[derive(Clone, Serialize)]
struct TranslationUsagePayload {
    request_id: u64,
    usage: TranslationUsage,
}

#[derive(Debug, PartialEq, Eq)]
enum SseLine {
    Ignore,
    Done,
    Update(StreamUpdate),
}

#[derive(Debug, PartialEq, Eq)]
struct StreamUpdate {
    contents: Vec<String>,
    usage: Option<TranslationUsage>,
    stopped: bool,
    finish_failure: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct RetryConfig {
    max_retries: u8,
    base_retry_ms: u64,
    total_timeout: Duration,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_retry_ms: 200,
            total_timeout: REQUEST_TIMEOUT,
        }
    }
}

struct TranslationRequest<'a> {
    config: Option<&'a AppConfig>,
    text: &'a str,
    source_lang: &'a str,
    target_lang: &'a str,
    api_key: &'a str,
    model: &'a str,
    api_base_url: &'a str,
    provider: &'a Provider,
}

struct StreamCompletion {
    translated_text: String,
    cancelled: bool,
    usage: Option<TranslationUsage>,
}

enum StreamFailure {
    Http(StatusCode),
    Other(String),
}

impl From<String> for StreamFailure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

trait TranslationEventSink {
    fn emit_chunk(&mut self, request_id: u64, content: String);
    fn emit_done(&mut self, request_id: u64);
    fn emit_error(&mut self, payload: TranslationErrorPayload);
    fn emit_retry(&mut self, request_id: u64, attempt: u8);
    fn emit_usage(&mut self, _request_id: u64, _usage: TranslationUsage) {}
    fn notify_background_success(&mut self) {}
    fn notify_background_error(&mut self, _message: &str) {}
    fn notify_background_retry(&mut self, _attempt: u8) {}
}

struct TauriEventSink<'a> {
    app: &'a AppHandle,
    window: &'a tauri::WebviewWindow,
    lifetime: &'a crate::WindowLifetime,
    token: Option<u64>,
    first_chunk_target: Option<String>,
}

impl TauriEventSink<'_> {
    fn emit<S: Serialize + Clone + Send + 'static>(&self, event: &'static str, payload: S) {
        let window = self.window.clone();
        let lifetime = self.lifetime.clone();
        let token = self.token;
        let _ = self.window.run_on_main_thread(move || {
            // The receiver's request IDs restart on recreation. A same-label replacement
            // must not receive queued events from this window.
            if !lifetime.window.readiness.borrow().destroyed
                && window.is_visible().is_ok()
                && token.is_none_or(|t| valid_token(window.app_handle(), t))
            {
                let _ = window.emit_to(
                    tauri::EventTarget::webview_window(window.label()),
                    event,
                    payload,
                );
            }
        });
    }
}

impl TranslationEventSink for TauriEventSink<'_> {
    fn emit_chunk(&mut self, request_id: u64, content: String) {
        let target_lang = self.first_chunk_target.take();
        self.emit(
            "translation-chunk",
            TranslationChunkPayload {
                request_id,
                content,
                target_lang,
            },
        );
    }

    fn emit_done(&mut self, request_id: u64) {
        self.emit("translation-done", TranslationDonePayload { request_id });
    }

    fn emit_error(&mut self, payload: TranslationErrorPayload) {
        self.emit("translation-error", payload);
    }

    fn emit_retry(&mut self, request_id: u64, attempt: u8) {
        self.emit(
            "translation-retry",
            TranslationRetryPayload {
                request_id,
                attempt,
            },
        );
    }

    fn emit_usage(&mut self, request_id: u64, usage: TranslationUsage) {
        self.emit(
            "translation-usage",
            TranslationUsagePayload { request_id, usage },
        );
    }

    fn notify_background_success(&mut self) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(
            self.app,
            "翻译完成",
            "最新译文已准备好。左键点击托盘图标可重新打开 Aura。",
        );
    }

    fn notify_background_error(&mut self, _message: &str) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(self.app, "翻译失败", "请打开翻译窗口查看原因并重试。");
    }

    fn notify_background_retry(&mut self, attempt: u8) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(
            self.app,
            "正在重试翻译",
            format!("Aura 正在后台重试上一次请求（第 {} 次）。", attempt),
        );
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn notify_translation_background(app: &AppHandle, title: &str, body: impl Into<String>) {
    if !background_notifications_enabled(app) {
        return;
    }

    crate::notify_shell_background(app, title, body, &[crate::TRANSLATION_WINDOW_LABEL]);
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn notify_translation_background(_app: &AppHandle, _title: &str, _body: impl Into<String>) {}

/// Whether the user allows background translation notifications.
///
/// This gates translation chatter only. Startup configuration failures are reported through the
/// separate `lib.rs` path and stay unconditional, because those describe a broken install rather
/// than routine translation activity.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn background_notifications_enabled(app: &AppHandle) -> bool {
    app.try_state::<crate::ConfigState>()
        .map(|state| {
            state
                .read()
                .map(|config| config.notifications_enabled)
                .unwrap_or(true)
        })
        .unwrap_or(true)
}

fn automatic_allowed(config: &AppConfig, text: &str) -> bool {
    !config.desktop.paused()
        && text.chars().count() <= config.desktop.limit
        && (!config.aura_guard_enabled
            || crate::aura_guard::detect_sensitive_clipboard(text).is_none())
}

fn check_binding(
    config: &AppConfig,
    provider: &Provider,
    base: &str,
    model: &str,
    auto: bool,
) -> Result<(), String> {
    if provider != &config.provider
        || provider.canonical_base_url(base) != provider.canonical_base_url(&config.api_base_url)
    {
        return Err("服务地址已更改，请确认当前方案后重试".into());
    }
    if (auto || provider == &Provider::Mcp || crate::capabilities::harness_managed())
        && model != config.model
    {
        return Err("服务绑定已更改，请重新选择".into());
    }
    crate::desktop::validate_service(config)?;
    if auto {
        crate::desktop::validate_profile_languages(config)?;
    }
    crate::desktop::validate_terms(&config.recipe)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EditorRequest {
    text: String,
    source_lang: String,
    target_lang: String,
    credential_ref: String,
    model: String,
    request_id: u64,
    dispatch_id: Option<u32>,
    api_base_url: String,
    provider: Provider,
    profile_id: Option<String>,
    automatic: Option<bool>,
    automatic_token: Option<u64>,
    history_stdio_binding: Option<String>,
}

impl EditorRequest {
    fn parse(body: &tauri::ipc::InvokeBody) -> Result<Self, String> {
        let tauri::ipc::InvokeBody::Json(value) = body else {
            return Err("无效的翻译请求".into());
        };
        // Keep the flat IPC shape. Serde errors may quote private request data.
        Self::deserialize(value).map_err(|_| "无效的翻译请求".into())
    }
}

/// Emits request-scoped `translation-error` on failure.
#[tauri::command]
pub async fn translate_text(
    app: AppHandle,
    window: tauri::WebviewWindow,
    clients: State<'_, crate::network::Clients>,
    history: State<'_, crate::HistoryState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let EditorRequest {
        text,
        source_lang,
        target_lang,
        credential_ref,
        model,
        request_id,
        dispatch_id,
        api_base_url,
        provider,
        profile_id,
        automatic,
        automatic_token,
        history_stdio_binding,
    } = EditorRequest::parse(request.body())?;
    let mut config = crate::current_config(&app);
    let auto = automatic.unwrap_or(false);
    // X11 uses a reservation ticket because there is no cross-app selection source.
    let legacy_copy = cfg!(target_os = "linux")
        && auto
        && dispatch_id.is_some()
        && automatic_token.is_none()
        && window.label() == crate::TRANSLATION_WINDOW_LABEL;
    if (!legacy_copy && auto != automatic_token.is_some())
        || (legacy_copy && (!config.aura_mode_enabled || !automatic_allowed(&config, &text)))
        || (window.label() == "aura" && (!auto || config.desktop.mode != "aura"))
        || (automatic_token.is_some() && config.desktop.mode == "aura" && window.label() != "aura")
        || automatic_token.is_some_and(|t| {
            !valid_token(&app, t)
                || !automatic_allowed(&config, &text)
                || crate::automatic_clipboard_guard(&app).0
        })
    {
        return Err(ABANDONED_TRANSLATION.into());
    }
    if text.trim().is_empty() {
        return Err("请先输入原文".into());
    }
    if let Some(id) = profile_id.as_ref() {
        if id != &config.active_profile_id {
            let profile = app
                .state::<crate::ProfilesState>()
                .read()
                .unwrap()
                .find(id)
                .ok_or("翻译方案已移除")?;
            profile.apply_to_config(&mut config);
            crate::secrets::hydrate_api_key(&mut config)?;
        }
    }
    check_binding(&config, &provider, &api_base_url, &model, auto)?;
    if let Some(binding) = history_stdio_binding.as_deref() {
        crate::history::verify_stdio_binding(&config, Some(binding))?;
    }
    crate::desktop::validate_model(&config.desktop, &model)?;
    if crate::secrets::credential_ref(&config) != credential_ref {
        return Err("服务凭据已更改，请刷新后重试".into());
    }
    if let Some(message) = validate_trial_inputs(&provider, &config.api_key, &model) {
        return Err(message.into());
    }
    let prefs = config.desktop.clone();
    let client = clients.for_service(&config)?;

    config.model = model.clone();
    let target_lang = if source_lang == "auto" && target_lang == config.target_lang {
        crate::desktop::choose_language(&text, &target_lang, &config.recipe).to_owned()
    } else {
        target_lang
    };

    let api_base_url = provider.canonical_base_url(&api_base_url);
    let lifetime = crate::translation_window_lifetime(&window)
        .ok_or_else(|| ABANDONED_TRANSLATION.to_owned())?;
    let (registration, cancel_rx) = match lifetime.window.requests.register(request_id) {
        Ok(active) => active,
        Err(RegistrationError::Cancelled) => {
            if let Some(dispatch_id) = dispatch_id {
                crate::clear_pending_dispatch(&app, dispatch_id).await;
            }
            return Err(ABANDONED_TRANSLATION.to_owned());
        }
        // A duplicate must not release the ticket or replace the active registration.
        Err(RegistrationError::AlreadyActive) => return Err(ABANDONED_TRANSLATION.to_owned()),
    };

    // Record the identity of the request that is really being sent.
    //
    // Every path funnels through here — the hotkey, the automatic clipboard monitor, an in-window
    // draft re-translation, and a history replay with an original configuration. Recording it at
    // any earlier point left the stored identity describing a request that was never dispatched,
    // so a later hotkey press could collapse the wrong result or re-send text that was already
    // translated.
    let mut identity = crate::interaction::RequestIdentity::from_request(
        &text,
        &source_lang,
        &target_lang,
        provider.as_str(),
        &model,
        api_base_url,
        profile_id.as_deref(),
    );
    identity.recipe = config.recipe.clone();
    identity.dictionary = config.desktop.dictionary;
    let recorded = if window.label() == "aura" {
        Ok(true)
    } else {
        crate::record_request_identity(&app, lifetime.clone(), &registration, identity, dispatch_id)
            .await
    };
    if !matches!(recorded, Ok(true)) {
        if let Some(dispatch_id) = dispatch_id {
            crate::clear_pending_dispatch(&app, dispatch_id).await;
        }
        return Err(recorded
            .err()
            .unwrap_or_else(|| ABANDONED_TRANSLATION.to_owned()));
    }

    let request = TranslationRequest {
        config: Some(&config),
        text: &text,
        source_lang: &source_lang,
        target_lang: &target_lang,
        api_key: &config.api_key,
        model: &model,
        api_base_url,
        provider: &provider,
    };

    let mut sink = TauriEventSink {
        app: &app,
        window: &window,
        lifetime: &lifetime,
        token: automatic_token,
        first_chunk_target: Some(request.target_lang.to_owned()),
    };
    let allowed = || {
        let latest = crate::current_config(&app);
        crate::desktop::validate(&latest.desktop, &provider, api_base_url).is_ok()
            && latest.desktop.proxy == prefs.proxy
            && (!latest.desktop.local_only || prefs.local_only)
            && (!legacy_copy
                || (latest.aura_mode_enabled
                    && automatic_allowed(&latest, &text)
                    && !crate::automatic_clipboard_guard(&app).0))
            && automatic_token.is_none_or(|t| {
                valid_token(&app, t)
                    && !crate::automatic_clipboard_guard(&app).0
                    && automatic_allowed(&latest, &text)
            })
    };
    // Check on every wakeup (including retries and MCP handshake completion).
    // The timer also drops a silent transport after a policy change.
    let result = {
        let translation = translate_stream_with_sink(
            &mut sink,
            &client,
            cancel_rx,
            request,
            request_id,
            RetryConfig::default(),
        );
        tokio::pin!(translation);
        let mut timer = tokio::time::interval(Duration::from_millis(50));
        std::future::poll_fn(|cx| {
            if !allowed() {
                return std::task::Poll::Ready(Err(ABANDONED_TRANSLATION.into()));
            }
            if timer.poll_tick(cx).is_ready() {
                cx.waker().wake_by_ref();
            }
            std::future::Future::poll(translation.as_mut(), cx)
        })
        .await
    };
    let mut reusable = result.as_ref().is_ok_and(|r| {
        !r.cancelled && crate::aura_guard::detect_sensitive_clipboard(&r.translated_text).is_none()
    }) && allowed()
        && prefs.history != "none"
        && crate::current_config(&app).desktop.history != "none"
        && crate::aura_guard::detect_sensitive_clipboard(&text).is_none();
    if window.label() != "aura" {
        let runtime = app.state::<crate::RuntimeState>();
        let mut state = runtime.lock().await;
        if let Some(last) = state
            .translation
            .last_request_identity
            .as_ref()
            .filter(|last| last.request_id == request_id && last.lifetime.same_window(&lifetime))
        {
            reusable &= last.cacheable;
            if !reusable {
                state.translation.discard_displayed_request();
            }
        }
    }
    let completion = result?;
    if !reusable || !prefs.records(auto) {
        return Ok(());
    }
    let mut store = history.lock().await;
    let latest = crate::current_config(&app);
    if latest.desktop.records(auto) && allowed() && registration.while_active(|| ()).is_some() {
        let saved = store
            .set_policy(&latest.desktop)
            .map_err(|_| crate::history::WRITE_WARNING)
            .and_then(|_| {
                store.record_success(
                    &text,
                    &completion.translated_text,
                    &source_lang,
                    &target_lang,
                    &config,
                    completion.usage,
                )
            });
        drop(store);
        match saved {
            Ok(()) => crate::emit_history_changed(&app),
            Err(message) => sink.emit(
                "daemon-error",
                crate::DaemonErrorPayload {
                    request_id: Some(request_id),
                    code: "history-write-failed".into(),
                    message: message.into(),
                    recoverable: true,
                },
            ),
        }
    }
    Ok(())
}

/// Bounds the entire translation and owns the single terminal event.
async fn translate_stream_with_sink<S: TranslationEventSink>(
    sink: &mut S,
    client: &Client,
    cancel_rx: oneshot::Receiver<()>,
    request: TranslationRequest<'_>,
    request_id: u64,
    retry_config: RetryConfig,
) -> Result<StreamCompletion, String> {
    let mut retry_config = retry_config;
    if let Some(c) = request.config {
        retry_config.total_timeout = Duration::from_secs(crate::desktop::timeout(&c.recipe))
    }
    let mut completion = StreamCompletion {
        translated_text: String::new(),
        cancelled: false,
        usage: None,
    };

    let result = tokio::select! {
        biased;
        _ = cancel_rx => {
            completion.cancelled = true;
            Ok(())
        }
        _ = tokio::time::sleep(retry_config.total_timeout) => {
            Err(format!("Provider request timed out after {:?}", retry_config.total_timeout).into())
        }
        result = stream_translation(sink, client, request, request_id, retry_config, &mut completion) => result,
    };

    let result = result.and_then(|()| {
        if !completion.cancelled && !has_translation_text(&completion.translated_text) {
            Err(EMPTY_TRANSLATION_ERROR.to_owned().into())
        } else {
            Ok(())
        }
    });

    match result {
        Ok(()) => {
            sink.emit_done(request_id);
            if !completion.cancelled {
                sink.notify_background_success();
            }
            Ok(completion)
        }
        Err(failure) => {
            let (message, http_status) = match failure {
                StreamFailure::Http(status) => {
                    (provider_http_error_message(status), Some(status.as_u16()))
                }
                StreamFailure::Other(message) => (message, None),
            };
            sink.emit_error(TranslationErrorPayload {
                request_id,
                message: message.clone(),
                http_status,
            });
            sink.notify_background_error(&message);
            Err(message)
        }
    }
}

async fn stream_translation<S: TranslationEventSink>(
    sink: &mut S,
    client: &Client,
    request: TranslationRequest<'_>,
    request_id: u64,
    retry_config: RetryConfig,
    completion: &mut StreamCompletion,
) -> Result<(), StreamFailure> {
    crate::desktop::validate_language_pair(request.source_lang, request.target_lang)?;
    #[cfg(feature = "dsh-companion")]
    if request.provider == &Provider::Dsh {
        let config = request.config.ok_or_else(|| String::from("缺少翻译方案"))?;
        let stream = config.recipe.stream != "json";
        let (text, usage) =
            crate::dsh::translate(config, &prompt(&request), request.text, |part| {
                if stream {
                    sink.emit_chunk(request_id, part);
                }
            })
            .await?;
        if !stream {
            sink.emit_chunk(request_id, text.clone());
        }
        completion.translated_text = text;
        if let Some(counts) = &usage {
            sink.emit_usage(request_id, counts.clone());
        }
        completion.usage = usage;
        return Ok(());
    }
    if request.provider == &Provider::Mcp {
        let config = request.config.ok_or_else(|| String::from("缺少工具配置"))?;
        let msg = crate::mcp::translate(
            client,
            config,
            request.text,
            request.source_lang,
            request.target_lang,
            &prompt(&request),
            |part| sink.emit_chunk(request_id, part.to_owned()),
        )
        .await?;
        completion.translated_text = msg;
        return Ok(());
    }
    let json = request.config.is_some_and(|c| c.recipe.stream == "json");
    let deadline = tokio::time::Instant::now() + retry_config.total_timeout * 2 / 3;
    let response = if request.config.is_some() && !json {
        tokio::time::timeout_at(
            deadline,
            send_translation_request(sink, client, request, request_id, retry_config),
        )
        .await
        .map_err(first_token_timeout)??
    } else {
        send_translation_request(sink, client, request, request_id, retry_config).await?
    };
    read_translation_stream(sink, response, request_id, completion, deadline, json).await
}

async fn send_translation_request<S: TranslationEventSink>(
    sink: &mut S,
    client: &Client,
    request: TranslationRequest<'_>,
    request_id: u64,
    retry_config: RetryConfig,
) -> Result<Response, StreamFailure> {
    let body = build_chat_request_body(&request);
    let url = request.provider.chat_completions_url(request.api_base_url);
    let mut attempt = 0;
    loop {
        let headers = provider_headers(request.provider, request.api_key)?;
        let mut http_request = client.post(&url).header("Content-Type", "application/json");
        for (name, value) in headers {
            http_request = http_request.header(name, value);
        }

        let failure = match http_request.json(&body).send().await {
            Ok(response) if response.status().is_success() => return Ok(response),
            Ok(response) => {
                let status = response.status();
                if request.provider == &Provider::Compatible
                    && body["stream"] == true
                    && matches!(
                        status,
                        StatusCode::BAD_REQUEST
                            | StatusCode::NOT_ACCEPTABLE
                            | StatusCode::UNPROCESSABLE_ENTITY
                            | StatusCode::NOT_IMPLEMENTED
                    )
                {
                    return Err("服务拒绝流式请求，请检查模型或改用同一端点的 JSON 模式"
                        .to_string()
                        .into());
                }
                let failure = StreamFailure::Http(status);
                if !is_retryable_status(status) {
                    return Err(failure);
                }
                failure
            }
            Err(error) => {
                let failure =
                    StreamFailure::Other(describe_transport_error(&error, request.config));
                if !is_retryable_transport_error(&error) {
                    return Err(failure);
                }
                failure
            }
        };

        if attempt >= retry_config.max_retries {
            return Err(failure);
        }

        let delay = retry_config.base_retry_ms * 3u64.pow(attempt as u32);
        attempt += 1;
        sink.emit_retry(request_id, attempt);
        sink.notify_background_retry(attempt);
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
}

fn first_token_timeout(_: tokio::time::error::Elapsed) -> String {
    crate::diagnostics::record(crate::diagnostics::Code::NetworkTimeout);
    "等待首字超时，请调整服务时限".to_owned()
}

fn has_translation_text(text: &str) -> bool {
    text.chars()
        .any(|ch| !ch.is_whitespace() && ch != '\u{feff}')
}

async fn read_translation_stream<S: TranslationEventSink>(
    sink: &mut S,
    response: Response,
    request_id: u64,
    completion: &mut StreamCompletion,
    deadline: tokio::time::Instant,
    json_only: bool,
) -> Result<(), StreamFailure> {
    const MAX_RESPONSE: usize = 4 * 1024 * 1024;
    let mut stream = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut stopped = false;
    let mut unfinished = String::new();
    let mut is_json = json_only.then_some(true);
    let mut waiting_for_text = !json_only;
    let mut total = 0;
    loop {
        let part = if waiting_for_text {
            tokio::time::timeout_at(deadline, stream.next())
                .await
                .map_err(first_token_timeout)?
        } else {
            stream.next().await
        };
        let Some(chunk) = part else { break };
        let chunk = chunk.map_err(|e| {
            crate::diagnostics::service_failure(&e, None);
            if e.is_timeout() {
                "Provider request timed out".to_string()
            } else {
                "Stream error: 翻译服务连接中断".to_string()
            }
        })?;
        total += chunk.len();
        if total > MAX_RESPONSE {
            return Err("服务响应超限".to_string().into());
        }
        if is_json.is_none() {
            is_json = chunk
                .iter()
                .find(|b| !b.is_ascii_whitespace())
                .map(|b| *b == b'{');
            if is_json.is_none() {
                continue;
            }
        }
        if is_json == Some(true) {
            buffer.extend_from_slice(&chunk);
            continue;
        }
        // HTTP chunks can split UTF-8 characters. Assemble complete SSE lines
        // as bytes and normalize CRLF before decoding.
        buffer.extend(chunk.iter().copied().filter(|byte| *byte != b'\r'));
        let mut processed = 0;
        for bytes in buffer.split_inclusive(|byte| *byte == b'\n') {
            if !bytes.ends_with(b"\n") {
                break;
            }
            processed += bytes.len();
            let line = std::str::from_utf8(bytes).map_err(|_| "流式数据编码无效".to_owned())?;
            let line = line.trim().trim_start_matches('\u{feff}');
            let parsed = if let Some(data) = line.strip_prefix("data:") {
                if !unfinished.is_empty() {
                    unfinished.push('\n');
                    unfinished.push_str(data);
                } else {
                    unfinished.push_str(line);
                }
                match parse_sse_line(&unfinished) {
                    Ok(update) => {
                        unfinished.clear();
                        update
                    }
                    Err(_) if unfinished.len() < MAX_RESPONSE => continue,
                    Err(e) => return Err(e.into()),
                }
            } else if line.is_empty() && !unfinished.is_empty() {
                return Err("无法解析服务返回的流式数据".to_owned().into());
            } else {
                continue;
            };
            match parsed {
                SseLine::Ignore => {}
                SseLine::Done => return Ok(()),
                SseLine::Update(update) => {
                    if let Some(next_usage) = update.usage {
                        completion.usage = Some(next_usage.clone());
                        sink.emit_usage(request_id, next_usage);
                    }

                    if let Some(message) = update.finish_failure {
                        return Err(message.to_owned().into());
                    }

                    // Keep reading after a normal stop for any final usage.
                    stopped |= update.stopped;
                    for content in update.contents {
                        if waiting_for_text && has_translation_text(&content) {
                            waiting_for_text = false;
                        }
                        completion.translated_text.push_str(&content);
                        sink.emit_chunk(request_id, content);
                    }
                }
            }
        }
        buffer.drain(..processed);
    }

    if is_json == Some(true) {
        let body: StreamChunk =
            serde_json::from_slice(&buffer).map_err(|_| "服务没有返回有效 JSON".to_owned())?;
        if body.error.is_some() {
            return Err(INTERRUPTED_TRANSLATION_ERROR.to_owned().into());
        }
        let choice = body
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| EMPTY_TRANSLATION_ERROR.to_owned())?;
        if let Some(error) = choice
            .finish_reason
            .as_deref()
            .and_then(finish_failure_message)
        {
            return Err(error.to_owned().into());
        }
        let text = choice
            .message
            .and_then(|m| m.content)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| EMPTY_TRANSLATION_ERROR.to_owned())?;
        sink.emit_chunk(request_id, text.clone());
        completion.translated_text = text;
        if let Some(usage) = body.usage {
            sink.emit_usage(request_id, usage.clone());
            completion.usage = Some(usage);
        }
        return Ok(());
    }
    if !unfinished.is_empty() {
        return Err("无法解析服务返回的流式数据".to_owned().into());
    }
    if stopped {
        Ok(())
    } else {
        Err(
            "Stream error: provider stream ended without a completion signal"
                .to_owned()
                .into(),
        )
    }
}

fn prompt(r: &TranslationRequest<'_>) -> String {
    let mut prompt = build_system_prompt(r.source_lang, r.target_lang);
    if let Some(c) = r.config {
        let word = r.text.trim();
        if c.desktop.dictionary
            && word
                .split(['-', '\''])
                .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic))
            && word.chars().count() <= 48
            && (word.is_ascii()
                || word.chars().count() <= 4
                || word.chars().all(|ch| (ch as u32) < 0x3000))
        {
            let source = match r.source_lang {
                "auto" => "Auto-detect the source language.".to_owned(),
                lang => format!("Use {lang} as the source language for pronunciation and meaning."),
            };
            prompt = format!(
                "{source} For this word return only IPA, part of speech and concise meanings in {}.",
                r.target_lang
            )
        }
        prompt.push_str("\nPreserve code, identifiers, paragraph breaks and formatting.");
        if !c.recipe.prompt.trim().is_empty() {
            prompt.push('\n');
            prompt.push_str(&c.recipe.prompt)
        }
        if !c.recipe.terms.trim().is_empty() {
            prompt.push_str("\nUse this glossary:\n");
            prompt.push_str(&c.recipe.terms)
        }
    }
    prompt
}
fn build_chat_request_body(request: &TranslationRequest<'_>) -> serde_json::Value {
    let system_prompt = prompt(request);
    let mut body = serde_json::json!({
        "model": request.model,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": request.text }
        ],
        "temperature": 0.3,
        "stream": request.config.is_none_or(|c| c.recipe.stream != "json")
    });

    if matches!(request.provider, Provider::DeepSeek | Provider::OpenRouter)
        && body["stream"] == true
    {
        body["stream_options"] = serde_json::json!({
            "include_usage": true
        });
    }

    body
}

fn build_system_prompt(source_lang: &str, target_lang: &str) -> String {
    if source_lang == "auto" {
        format!(
            "You are a professional translator. Auto-detect the source language of the following text \
             and translate it into {}. Output ONLY the translated text, nothing else. \
             Do not add any explanations, notes, or quotation marks.",
            target_lang
        )
    } else {
        format!(
            "You are a professional translator. Translate the following text from {} to {}. \
             Output ONLY the translated text, nothing else. \
             Do not add any explanations, notes, or quotation marks.",
            source_lang, target_lang
        )
    }
}

pub(crate) fn provider_headers(
    provider: &Provider,
    api_key: &str,
) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
    match provider {
        Provider::Compatible | Provider::Mcp if !api_key.trim().is_empty() => {
            Ok(vec![authorization_header(api_key)?])
        }
        Provider::Compatible | Provider::Mcp | Provider::Ollama => Ok(Vec::new()),
        #[cfg(feature = "dsh-companion")]
        Provider::Dsh => Err("插件版仅支持 Harness 账号的 DeepSeek Flash 模型。".into()),
        Provider::DeepSeek => Ok(vec![authorization_header(api_key)?]),
        Provider::OpenRouter => Ok(vec![
            authorization_header(api_key)?,
            (
                HeaderName::from_static("http-referer"),
                HeaderValue::from_static("https://github.com/MapleAllen/Aura-Translation"),
            ),
            (
                HeaderName::from_static("x-title"),
                HeaderValue::from_static("Aura Translation"),
            ),
        ]),
    }
}

fn authorization_header(api_key: &str) -> Result<(HeaderName, HeaderValue), String> {
    let mut value = HeaderValue::from_str(&format!("Bearer {}", api_key.trim()))
        .map_err(|err| format!("API Key 请求头无效：{}", err))?;
    value.set_sensitive(true);
    Ok((HeaderName::from_static("authorization"), value))
}

fn is_retryable_status(status: StatusCode) -> bool {
    status.is_server_error()
}

fn is_retryable_transport_error(err: &reqwest::Error) -> bool {
    err.is_connect() || err.is_timeout()
}

pub(crate) fn describe_transport_error(err: &reqwest::Error, config: Option<&AppConfig>) -> String {
    crate::diagnostics::service_failure(err, config);
    if err.is_timeout() && err.is_connect() {
        "连接翻译服务超时"
    } else if err.is_timeout() {
        "Provider request timed out"
    } else if err.is_connect() {
        "无法连接翻译服务，请检查地址或服务是否启动"
    } else {
        "翻译服务网络请求失败"
    }
    .to_owned()
}

fn parse_sse_line(line: &str) -> Result<SseLine, String> {
    let Some(payload) = line.strip_prefix("data:") else {
        return Ok(SseLine::Ignore);
    };
    let payload = payload.strip_prefix(' ').unwrap_or(payload);

    if payload.is_empty() {
        return Ok(SseLine::Ignore);
    }

    if payload == "[DONE]" {
        return Ok(SseLine::Done);
    }

    let parsed = serde_json::from_str::<StreamChunk>(payload)
        .map_err(|_| "无法解析服务返回的流式数据".to_owned())?;

    let stopped = parsed
        .choices
        .iter()
        .any(|choice| choice.finish_reason.as_deref() == Some("stop"));
    let finish_failure = parsed
        .choices
        .iter()
        .filter_map(|choice| choice.finish_reason.as_deref())
        .find_map(finish_failure_message)
        .or(parsed.error.map(|_| INTERRUPTED_TRANSLATION_ERROR));
    let contents = parsed
        .choices
        .into_iter()
        .filter_map(|choice| choice.delta.or(choice.message).and_then(|m| m.content))
        .filter(|content| !content.is_empty())
        .collect();

    Ok(SseLine::Update(StreamUpdate {
        contents,
        usage: parsed.usage,
        stopped,
        finish_failure,
    }))
}

fn finish_failure_message(reason: &str) -> Option<&'static str> {
    match reason {
        "length" => Some("服务商达到了输出长度上限，译文未完成。请缩短原文后重试。"),
        "content_filter" => Some("服务商的内容检查中断了翻译。请检查原文后重试。"),
        "tool_calls" => Some("服务商返回了工具调用，未生成完整译文。请切换模型后重试。"),
        "error" | "aborted" | "insufficient_system_resource" => Some(INTERRUPTED_TRANSLATION_ERROR),
        _ => None,
    }
}

/// Cancel this window's current request and any older requests that have not ended yet.
/// Remember the cutoff if the cancel IPC reached Rust before the translate IPC.
#[tauri::command]
pub async fn cancel_translate(window: tauri::WebviewWindow, request_id: u64) -> Result<(), String> {
    if let Some(lifetime) = crate::translation_window_lifetime(&window) {
        lifetime.window.requests.cancel(request_id);
    }
    Ok(())
}

/// Text used by the first-run trial translation.
const TRIAL_SAMPLE_TEXT: &str = "Hello, world!";

/// Sink that collects the streamed result instead of emitting events.
///
/// First-run onboarding needs the translated text back at the call site, not through the
/// translation-window event pipeline, which is not mounted while Settings is in front.
struct CollectingSink {
    error: Option<String>,
}

impl TranslationEventSink for CollectingSink {
    fn emit_chunk(&mut self, _request_id: u64, _content: String) {}

    fn emit_done(&mut self, _request_id: u64) {}

    fn emit_error(&mut self, payload: TranslationErrorPayload) {
        if self.error.is_none() {
            self.error = Some(payload.message);
        }
    }

    fn emit_retry(&mut self, _request_id: u64, _attempt: u8) {}
}

/// Result of the first-run trial translation shown to the user.
#[derive(Clone, Serialize)]
pub struct TrialTranslationResult {
    pub ok: bool,
    pub message: String,
    /// The translated sample, present only on success.
    pub translated_text: Option<String>,
    pub config_changed: bool,
}

impl TrialTranslationResult {
    pub fn config_changed() -> Self {
        Self {
            config_changed: true,
            ..Self::failure("当前配置已切换，请用新配置重新试译。")
        }
    }

    fn failure(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            translated_text: None,
            config_changed: false,
        }
    }
}

/// Validates the trial inputs before any network call, so a missing model or credential produces
/// an actionable message instead of a provider error.
fn validate_trial_inputs(provider: &Provider, api_key: &str, model: &str) -> Option<&'static str> {
    if model.trim().is_empty() {
        return Some("请先选择要使用的模型。");
    }
    if provider.requires_api_key() && api_key.trim().is_empty() {
        return Some("请先填入 API Key，或切换到本地 Ollama。");
    }
    None
}

/// Translate a real sample with the same provider settings as ordinary translation.
pub async fn translate_setup_sample(client: &Client, config: &AppConfig) -> TrialTranslationResult {
    if let Err(message) = crate::desktop::validate_service(config)
        .and_then(|_| crate::desktop::validate_profile_languages(config))
        .and_then(|_| crate::desktop::validate_model(&config.desktop, &config.model))
    {
        return TrialTranslationResult::failure(message);
    }
    // Probes send only the built-in sample, never a user's glossary or writing instructions.
    let mut sample = config.clone();
    sample.recipe.prompt.clear();
    sample.recipe.terms.clear();
    sample.desktop.dictionary = false;
    let config = &sample;
    if let Some(message) = validate_trial_inputs(&config.provider, &config.api_key, &config.model) {
        return TrialTranslationResult::failure(message);
    }

    let request = TranslationRequest {
        config: Some(config),
        text: TRIAL_SAMPLE_TEXT,
        source_lang: &config.source_lang,
        target_lang: &config.target_lang,
        api_key: &config.api_key,
        model: &config.model,
        api_base_url: &config.api_base_url,
        provider: &config.provider,
    };

    let mut sink = CollectingSink { error: None };
    // The setup trial relies on the managed HTTP deadline and has no user cancel button.
    let (_cancel_tx, cancel_rx) = oneshot::channel::<()>();

    let completion = translate_stream_with_sink(
        &mut sink,
        client,
        cancel_rx,
        request,
        0,
        RetryConfig::default(),
    )
    .await;

    match completion {
        Ok(completion) if completion.cancelled => TrialTranslationResult::failure("试译已取消。"),
        Ok(completion) => TrialTranslationResult {
            ok: true,
            message: "试译成功。".to_string(),
            translated_text: Some(completion.translated_text),
            config_changed: false,
        },
        Err(err) if err == EMPTY_TRANSLATION_ERROR => {
            TrialTranslationResult::failure("服务返回了空结果，请确认模型名称是否正确。")
        }
        Err(err) => TrialTranslationResult::failure(sink.error.unwrap_or(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex as StdMutex};

    #[test]
    fn history_replay_deduplicates_pending_and_active_but_not_completed_requests() {
        use crate::interaction::RequestIdentity;
        use crate::{DispatchOrigin, ReplayApproval, TranslationRuntimeState, WindowLifetime};

        let mut config = AppConfig::default();
        let window = Arc::new(crate::WindowState::default());
        let lifetime = WindowLifetime::new(window.clone());
        let mut state = TranslationRuntimeState::default();
        let identity = RequestIdentity::from_config("sample", &config);
        let (first, _) = window.requests.register(1).unwrap();
        state
            .record(identity.clone(), None, lifetime.clone(), 1)
            .unwrap();
        drop(first);
        assert!(state
            .reserve(identity.clone(), &lifetime, DispatchOrigin::Explicit)
            .is_none());

        config.desktop.history = "none".into();
        let approval = ReplayApproval {
            entry_id: "saved".into(),
            current: serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap(),
        };
        let replay = DispatchOrigin::History(&approval);
        let ticket = state
            .reserve(identity.clone(), &lifetime, replay)
            .expect("a completed translation must not swallow a new history replay");
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        let (second, _) = window.requests.register(2).unwrap();
        state
            .record(identity.clone(), Some(ticket.id), lifetime.clone(), 2)
            .unwrap();
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        state.enter_incognito();
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        drop(second);
        assert!(state.reserve(identity, &lifetime, replay).is_some());
    }

    #[test]
    fn cancelling_before_start_rejects_late_ids_through_the_cutoff() {
        let requests = CancellationRegistry::default();
        requests.cancel(10);
        requests.cancel(3);
        for id in [1, 9, 10] {
            assert!(matches!(
                requests.register(id),
                Err(RegistrationError::Cancelled)
            ));
        }

        let (next, mut receiver) = requests.register(11).unwrap();
        assert_eq!(next.while_active(|| "accepted"), Some("accepted"));
        assert_eq!(
            receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
    }

    #[test]
    fn cancelling_an_active_request_also_stops_older_requests() {
        let requests = CancellationRegistry::default();
        let (older, mut older_receiver) = requests.register(8).unwrap();
        let (current, mut current_receiver) = requests.register(9).unwrap();
        let (newer, mut newer_receiver) = requests.register(10).unwrap();

        requests.cancel(9);

        let closed = Err(oneshot::error::TryRecvError::Closed);
        assert_eq!(older_receiver.try_recv(), closed);
        assert_eq!(current_receiver.try_recv(), closed);
        assert!(older.while_active(|| ()).is_none());
        assert!(current.while_active(|| ()).is_none());
        assert_eq!(
            newer_receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(newer.while_active(|| ()).is_some());
    }

    #[test]
    fn destroyed_window_cancellation_and_cleanup_do_not_reach_its_replacement() {
        let old = crate::WindowState::default();
        let replacement = crate::WindowState::default();
        old.requests.cancel(10);
        let (old_request, mut old_receiver) = old.requests.register(11).unwrap();
        let (new_request, mut new_receiver) = replacement.requests.register(11).unwrap();
        let (_restart, mut first_receiver) = replacement.requests.register(1).unwrap();

        old.close();
        drop(old_request);

        assert_eq!(
            old_receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
        assert!(matches!(
            old.requests.register(12),
            Err(RegistrationError::Cancelled)
        ));
        assert!(new_request.while_active(|| ()).is_some());
        assert_eq!(
            new_receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert_eq!(
            first_receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
    }

    #[test]
    fn duplicate_registration_leaves_the_active_sender_intact() {
        let requests = CancellationRegistry::default();
        let (first, mut receiver) = requests.register(7).unwrap();
        assert!(matches!(
            requests.register(7),
            Err(RegistrationError::AlreadyActive)
        ));
        assert!(first.while_active(|| ()).is_some());
        assert_eq!(
            receiver.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        requests.cancel(7);
        drop(first);
        assert!(matches!(
            requests.register(7),
            Err(RegistrationError::Cancelled)
        ));
        assert!(requests.register(8).is_ok());
    }
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::oneshot;
    use wiremock::{
        matchers::{header, method, path},
        Mock, MockServer, Request, Respond, ResponseTemplate,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum CapturedEvent {
        Chunk(String),
        Done,
        Error(String),
        Retry(u8),
        Usage(TranslationUsage),
    }

    #[derive(Default)]
    struct TestSink {
        events: Vec<CapturedEvent>,
        http_status: Option<u16>,
    }

    impl TranslationEventSink for TestSink {
        fn emit_chunk(&mut self, _request_id: u64, content: String) {
            self.events.push(CapturedEvent::Chunk(content));
        }

        fn emit_done(&mut self, _request_id: u64) {
            self.events.push(CapturedEvent::Done);
        }

        fn emit_error(&mut self, payload: TranslationErrorPayload) {
            self.http_status = payload.http_status;
            self.events.push(CapturedEvent::Error(payload.message));
        }

        fn emit_retry(&mut self, _request_id: u64, attempt: u8) {
            self.events.push(CapturedEvent::Retry(attempt));
        }

        fn emit_usage(&mut self, _request_id: u64, usage: TranslationUsage) {
            self.events.push(CapturedEvent::Usage(usage));
        }
    }

    #[derive(Clone)]
    struct SequenceResponder {
        responses: Arc<StdMutex<VecDeque<ResponseTemplate>>>,
    }

    impl SequenceResponder {
        fn new(responses: Vec<ResponseTemplate>) -> Self {
            Self {
                responses: Arc::new(StdMutex::new(responses.into())),
            }
        }
    }

    impl Respond for SequenceResponder {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            let mut responses = self.responses.lock().unwrap();
            if responses.len() > 1 {
                responses.pop_front().unwrap()
            } else {
                responses.front().cloned().unwrap()
            }
        }
    }

    fn sse_body(content: &str) -> String {
        format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{}\"}}}}]}}\n\ndata: [DONE]\n",
            content
        )
    }

    async fn accept_translation_request(listener: &TcpListener) -> BufReader<TcpStream> {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        let mut content_length = 0;
        let mut header = String::new();
        loop {
            assert!(socket.read_line(&mut header).await.unwrap() > 0);
            if header == "\r\n" {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().unwrap();
                }
            }
            header.clear();
        }
        socket
            .read_exact(&mut vec![0; content_length])
            .await
            .unwrap();
        socket
    }

    fn test_request<'a>(
        api_base_url: &'a str,
        provider: &'a Provider,
        api_key: &'a str,
    ) -> TranslationRequest<'a> {
        TranslationRequest {
            config: None,
            text: "hello",
            source_lang: "English",
            target_lang: "Chinese",
            api_key,
            model: "test-model",
            api_base_url,
            provider,
        }
    }

    async fn run_request(
        sink: &mut TestSink,
        api_base_url: &str,
        provider: &Provider,
        api_key: &str,
        retry_config: RetryConfig,
    ) -> Result<StreamCompletion, String> {
        let (_cancel_tx, cancel_rx) = oneshot::channel();
        translate_stream_with_sink(
            sink,
            &Client::new(),
            cancel_rx,
            test_request(api_base_url, provider, api_key),
            42,
            retry_config,
        )
        .await
    }

    /// Same as `run_request` but with an injected client, so timeout behaviour can be exercised
    /// on a millisecond budget instead of the production seconds-long budget.
    async fn run_request_with_client(
        api_base_url: &str,
        provider: &Provider,
        api_key: &str,
        retry_config: RetryConfig,
        client: Client,
    ) -> (TestSink, Result<StreamCompletion, String>) {
        let mut sink = TestSink::default();
        let (_cancel_tx, cancel_rx) = oneshot::channel();
        let result = translate_stream_with_sink(
            &mut sink,
            &client,
            cancel_rx,
            test_request(api_base_url, provider, api_key),
            42,
            retry_config,
        )
        .await;
        (sink, result)
    }

    #[test]
    fn parses_valid_sse_chunk() {
        let line = r#"data: {"choices":[{"delta":{"content":"hello"}}]}"#;
        let parsed = parse_sse_line(line).expect("valid SSE should parse");
        assert_eq!(
            parsed,
            SseLine::Update(StreamUpdate {
                contents: vec!["hello".to_string()],
                usage: None,
                stopped: false,
                finish_failure: None,
            })
        );
    }

    #[test]
    fn parses_done_sentinel() {
        let parsed = parse_sse_line("data: [DONE]").expect("DONE should parse");
        assert_eq!(parsed, SseLine::Done);
    }

    #[test]
    fn ignores_empty_content_and_non_data_lines() {
        let empty = r#"data: {"choices":[{"delta":{"content":""}}]}"#;
        assert_eq!(
            parse_sse_line(empty).expect("empty content JSON is valid"),
            SseLine::Update(StreamUpdate {
                contents: Vec::new(),
                usage: None,
                stopped: false,
                finish_failure: None,
            })
        );
        assert_eq!(
            parse_sse_line(": keep-alive").expect("comments are ignored"),
            SseLine::Ignore
        );
    }

    #[test]
    fn parses_usage_only_chunk() {
        let line = r#"data: {"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18}}"#;
        let parsed = parse_sse_line(line).expect("usage-only SSE should parse");
        assert_eq!(
            parsed,
            SseLine::Update(StreamUpdate {
                contents: Vec::new(),
                usage: Some(TranslationUsage {
                    prompt_tokens: 11,
                    completion_tokens: 7,
                    total_tokens: 18,
                }),
                stopped: false,
                finish_failure: None,
            })
        );
    }

    #[test]
    fn distinguishes_known_failed_finish_reasons() {
        for reason in [
            "length",
            "content_filter",
            "tool_calls",
            "error",
            "aborted",
            "insufficient_system_resource",
        ] {
            assert!(finish_failure_message(reason).is_some(), "{reason}");
        }

        assert_eq!(finish_failure_message("stop"), None);
        assert_eq!(finish_failure_message("provider-specific"), None);
    }

    #[test]
    fn rejects_malformed_data_json() {
        let err = parse_sse_line(r#"data: {"choices":["#).expect_err("malformed JSON should fail");
        assert_eq!(err, "无法解析服务返回的流式数据");
    }

    #[test]
    fn parses_crlf_normalized_line() {
        let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\r\n";
        let line = raw.replace('\r', "");
        let line = line.trim();
        assert_eq!(
            parse_sse_line(line).expect("CRLF-normalized line should parse"),
            SseLine::Update(StreamUpdate {
                contents: vec!["ok".to_string()],
                usage: None,
                stopped: false,
                finish_failure: None,
            })
        );
    }

    #[tokio::test]
    async fn streams_data_frames_with_or_without_a_separator_space() {
        let server = MockServer::start().await;
        let content = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"绿灯在桌上。\"}}]}\n\n",
            "data:\n\n",
            "data:{\"choices\":[{\"delta\":{\"content\":\"蓝灯在门边。\"}}]}\n\n",
        );
        Mock::given(method("POST"))
            .respond_with(SequenceResponder::new(vec![
                ResponseTemplate::new(200).set_body_string(format!("{content}data: [DONE]\n\n")),
                ResponseTemplate::new(200).set_body_string(format!("{content}data:[DONE]\n\n")),
            ]))
            .mount(&server)
            .await;

        for _ in 0..2 {
            let mut sink = TestSink::default();
            let completion = run_request(
                &mut sink,
                &server.uri(),
                &Provider::Ollama,
                "",
                RetryConfig::default(),
            )
            .await
            .expect("both SSE data field forms should complete the translation");
            assert_eq!(completion.translated_text, "绿灯在桌上。蓝灯在门边。");
            assert_eq!(
                sink.events,
                vec![
                    CapturedEvent::Chunk("绿灯在桌上。".into()),
                    CapturedEvent::Chunk("蓝灯在门边。".into()),
                    CapturedEvent::Done,
                ]
            );
        }
    }

    #[tokio::test]
    async fn preserves_multibyte_translation_split_between_http_chunks() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let expected = "你好，🌿";
        let body = sse_body(expected).replace('\n', "\r\n");
        let chinese_split = body.find('你').unwrap() + 1;
        let emoji_split = body.find('🌿').unwrap() + 2;

        let server = tokio::spawn(async move {
            let mut socket = accept_translation_request(&listener).await;
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")
                .await
                .unwrap();
            // HTTP framing forces both boundaries inside a character without timing assumptions.
            let body = body.as_bytes();
            for chunk in [
                &body[..chinese_split],
                &body[chinese_split..emoji_split],
                &body[emoji_split..],
            ] {
                socket
                    .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                    .await
                    .unwrap();
                socket.write_all(chunk).await.unwrap();
                socket.write_all(b"\r\n").await.unwrap();
            }
            socket.write_all(b"0\r\n\r\n").await.unwrap();
        });

        let (sink, result) = run_request_with_client(
            &api_base_url,
            &Provider::Ollama,
            "",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
            Client::builder()
                .no_proxy()
                .http1_only()
                .timeout(Duration::from_secs(3))
                .build()
                .unwrap(),
        )
        .await;

        server.await.unwrap();
        let result = result.expect("valid SSE should complete");
        assert!(!result.cancelled);
        assert_eq!(result.translated_text, expected);
        assert_eq!(
            sink.events,
            vec![CapturedEvent::Chunk(expected.into()), CapturedEvent::Done]
        );
    }

    #[test]
    fn openrouter_headers_include_referer_and_title() {
        let headers = provider_headers(&Provider::OpenRouter, "sk-openrouter").unwrap();
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0].0, HeaderName::from_static("authorization"));
        assert_eq!(headers[1].0, HeaderName::from_static("http-referer"));
        assert_eq!(headers[2].0, HeaderName::from_static("x-title"));
    }

    #[tokio::test]
    async fn deepseek_requests_use_bearer_auth() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer sk-deepseek"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("你好")))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        run_request(
            &mut sink,
            &server.uri(),
            &Provider::DeepSeek,
            "sk-deepseek",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await
        .expect("deepseek request should succeed");

        assert_eq!(
            sink.events,
            vec![CapturedEvent::Chunk("你好".into()), CapturedEvent::Done]
        );
    }

    #[tokio::test]
    async fn openrouter_requests_include_required_headers() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/proxy/v2/chat/completions"))
            .and(header("authorization", "Bearer sk-openrouter"))
            .and(header(
                "http-referer",
                "https://github.com/MapleAllen/Aura-Translation",
            ))
            .and(header("x-title", "Aura Translation"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("hola")))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        run_request(
            &mut sink,
            &format!("{}/proxy/v2/", server.uri()),
            &Provider::OpenRouter,
            "sk-openrouter",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await
        .expect("openrouter request should succeed");

        assert_eq!(
            sink.events,
            vec![CapturedEvent::Chunk("hola".into()), CapturedEvent::Done]
        );
    }

    #[tokio::test]
    async fn ollama_requests_do_not_send_auth_headers() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("bonjour")))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        run_request(
            &mut sink,
            &server.uri(),
            &Provider::Ollama,
            "",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await
        .expect("ollama request should succeed");

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert!(!requests[0].headers.contains_key("authorization"));
        assert_eq!(
            sink.events,
            vec![CapturedEvent::Chunk("bonjour".into()), CapturedEvent::Done]
        );
    }

    #[tokio::test]
    async fn client_errors_do_not_retry() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401).set_body_string("bad key"))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::DeepSeek,
            "sk-bad",
            RetryConfig {
                max_retries: 3,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await;

        assert_eq!(
            result.err().expect("401 should fail"),
            "认证失败。请检查当前服务商的 API Key。"
        );
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(sink.events.len(), 1);
        assert_eq!(sink.http_status, Some(401));
        assert!(matches!(sink.events[0], CapturedEvent::Error(_)));
        assert!(!sink
            .events
            .iter()
            .any(|event| matches!(event, CapturedEvent::Retry(_))));
    }

    #[tokio::test]
    async fn translation_reports_authentication_without_waiting_for_the_error_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut socket = accept_translation_request(&listener).await;
            socket
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 40\r\n\r\n")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let client = Client::builder().no_proxy().build().unwrap();

        let result = tokio::time::timeout(
            Duration::from_secs(1),
            run_request_with_client(
                &api_base_url,
                &Provider::Ollama,
                "",
                RetryConfig::default(),
                client,
            ),
        )
        .await;

        server.abort();
        let (sink, result) = result.expect("a completed status line should classify the error");
        let message = result.err().expect("401 should fail");
        assert_eq!(message, "认证失败。请检查当前服务商的 API Key。");
        assert_eq!(sink.events, vec![CapturedEvent::Error(message)]);
        assert_eq!(sink.http_status, Some(401));
    }

    #[tokio::test]
    async fn retries_a_server_error_without_waiting_for_the_error_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut first = accept_translation_request(&listener).await;
            first
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 40\r\n\r\n")
                .await
                .unwrap();

            let mut retry = accept_translation_request(&listener).await;
            let body = sse_body("重试成功");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            retry.write_all(response.as_bytes()).await.unwrap();
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            run_request_with_client(
                &api_base_url,
                &Provider::Ollama,
                "",
                RetryConfig {
                    base_retry_ms: 1,
                    ..RetryConfig::default()
                },
                client,
            ),
        )
        .await;

        if result.is_err() {
            server.abort();
        }
        let (sink, result) = result.expect("the first error body must not delay the retry");
        server.await.unwrap();
        assert_eq!(result.unwrap().translated_text, "重试成功");
        assert_eq!(
            sink.events,
            vec![
                CapturedEvent::Retry(1),
                CapturedEvent::Chunk("重试成功".into()),
                CapturedEvent::Done,
            ]
        );
    }

    #[tokio::test]
    async fn server_errors_retry_before_success() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(SequenceResponder::new(vec![
                ResponseTemplate::new(500).set_body_string("temporary"),
                ResponseTemplate::new(502).set_body_string("temporary"),
                ResponseTemplate::new(503).set_body_string("temporary"),
                ResponseTemplate::new(200).set_body_string(sse_body("重试成功")),
            ]))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        run_request(
            &mut sink,
            &server.uri(),
            &Provider::DeepSeek,
            "sk-ok",
            RetryConfig {
                max_retries: 3,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await
        .expect("request should eventually succeed");

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 4);
        assert_eq!(
            sink.events,
            vec![
                CapturedEvent::Retry(1),
                CapturedEvent::Retry(2),
                CapturedEvent::Retry(3),
                CapturedEvent::Chunk("重试成功".into()),
                CapturedEvent::Done
            ]
        );
    }

    #[tokio::test]
    async fn cancellation_emits_done_without_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(250))
                    .set_body_string(sse_body("should-not-arrive")),
            )
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let cancel_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let _ = cancel_tx.send(());
        });

        let result = translate_stream_with_sink(
            &mut sink,
            &Client::new(),
            cancel_rx,
            test_request(&server.uri(), &Provider::DeepSeek, "sk-cancel"),
            7,
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await;

        cancel_task.await.unwrap();
        assert!(result.is_ok());
        assert_eq!(sink.events, vec![CapturedEvent::Done]);
    }

    #[tokio::test]
    async fn cancellation_stops_the_retry_after_closing_an_incomplete_http_error_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let (response_closed_tx, response_closed_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut socket = accept_translation_request(&listener).await;
            socket
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 40\r\n\r\nretry")
                .await
                .unwrap();
            // Keep the body incomplete and check whether the client releases the connection.
            match socket.read(&mut [0]).await {
                Ok(0) => {}
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
                outcome => panic!("expected the client to close the error response: {outcome:?}"),
            }
            response_closed_tx.send(()).unwrap();
        });
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let cancel = async move {
            response_closed_rx.await.unwrap();
            cancel_tx.send(()).unwrap();
        };
        let client = Client::builder().no_proxy().build().unwrap();
        let mut sink = TestSink::default();
        let translation = translate_stream_with_sink(
            &mut sink,
            &client,
            cancel_rx,
            test_request(&api_base_url, &Provider::Ollama, ""),
            7,
            RetryConfig {
                base_retry_ms: 1_000,
                ..RetryConfig::default()
            },
        );

        let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(translation, cancel)
        })
        .await
        .expect("cancellation should stop the wait before retry");

        assert!(result.unwrap().cancelled);
        assert_eq!(
            sink.events,
            vec![CapturedEvent::Retry(1), CapturedEvent::Done]
        );
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("the HTTP connection should close")
            .unwrap();
    }

    #[tokio::test]
    async fn malformed_sse_surfaces_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("data: {\"choices\":[\n"))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::DeepSeek,
            "sk-bad-stream",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
        )
        .await;

        assert!(result.is_err());
        assert_eq!(sink.events.len(), 1);
        assert!(matches!(sink.events[0], CapturedEvent::Error(_)));
    }

    #[tokio::test]
    async fn a_provider_error_frame_fails_the_request_after_a_partial_translation() {
        let server = MockServer::start().await;
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"部分译文\"}}],\"error\":null}\n\n",
            "data: {\"error\":{\"code\":502,\"message\":\"Local provider diagnostic\"}}\n\n",
            "data: [DONE]\n\n",
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::Ollama,
            "",
            RetryConfig::default(),
        )
        .await;
        let message = "服务商提前中断了翻译。请重试，或切换服务商。";
        assert_eq!(
            result.err().expect("the error frame must fail the request"),
            message
        );
        assert_eq!(
            sink.events,
            vec![
                CapturedEvent::Chunk("部分译文".into()),
                CapturedEvent::Error(message.into()),
            ]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_truncated_provider_stream_emits_one_error_and_no_completion() {
        let server = MockServer::start().await;
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"部分译文\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}],",
            "\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,\"total_tokens\":18}}\n\n",
            "data: [DONE]\n\n",
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::Ollama,
            "",
            RetryConfig::default(),
        )
        .await;
        let message = "服务商达到了输出长度上限，译文未完成。请缩短原文后重试。";
        assert!(matches!(result, Err(error) if error == message));
        assert_eq!(
            sink.events,
            vec![
                CapturedEvent::Chunk("部分译文".into()),
                CapturedEvent::Usage(TranslationUsage {
                    prompt_tokens: 11,
                    completion_tokens: 7,
                    total_tokens: 18,
                }),
                CapturedEvent::Error(message.into()),
            ]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn clean_eof_without_completion_emits_one_error_after_partial_text() {
        let server = MockServer::start().await;
        let partial = "data: {\"choices\":[{\"delta\":{\"content\":\"部分译文\"},\"finish_reason\":null}]}\n\n";
        let usage = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,\"total_tokens\":18}}\n\n";
        Mock::given(method("POST"))
            .respond_with(SequenceResponder::new(vec![
                ResponseTemplate::new(200).set_body_string(partial),
                ResponseTemplate::new(200).set_body_string(format!("{partial}{usage}data: [DONE]")),
            ]))
            .mount(&server)
            .await;

        for final_usage in [
            None,
            Some(TranslationUsage {
                prompt_tokens: 11,
                completion_tokens: 7,
                total_tokens: 18,
            }),
        ] {
            let mut sink = TestSink::default();
            let result = run_request(
                &mut sink,
                &server.uri(),
                &Provider::Ollama,
                "",
                RetryConfig::default(),
            )
            .await;

            let message = result.err().expect("EOF is not a completion signal");
            assert_eq!(
                message,
                "Stream error: provider stream ended without a completion signal"
            );
            let mut expected = vec![CapturedEvent::Chunk("部分译文".into())];
            expected.extend(final_usage.map(CapturedEvent::Usage));
            expected.push(CapturedEvent::Error(message));
            assert_eq!(sink.events, expected);
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn first_text_deadline_survives_metadata_and_whitespace() {
        for late_text in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let mut socket = accept_translation_request(&listener).await;
                let start = concat!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n",
                    "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"\\n\\t\\u3000\\ufeff\"}}]}\n\n"
                );
                socket.write_all(start.as_bytes()).await.unwrap();
                if late_text {
                    tokio::time::sleep(Duration::from_millis(720)).await;
                    let _ = socket.write_all(sse_body("late").as_bytes()).await;
                } else {
                    std::future::pending::<()>().await;
                }
            });
            let (sink, result) = run_request_with_client(
                &base,
                &Provider::Compatible,
                "",
                RetryConfig {
                    total_timeout: Duration::from_millis(900),
                    ..RetryConfig::default()
                },
                Client::builder().no_proxy().build().unwrap(),
            )
            .await;
            server.abort();
            let message = "等待首字超时，请调整服务时限";
            assert_eq!(
                sink.events,
                vec![
                    CapturedEvent::Chunk("\n\t\u{3000}\u{feff}".into()),
                    CapturedEvent::Error(message.into()),
                ]
            );
            assert_eq!(result.err().as_deref(), Some(message));
        }
    }

    #[tokio::test]
    async fn first_text_preserves_leading_and_following_whitespace_chunks() {
        let server = MockServer::start().await;
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"\\n\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"译文\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\" \\n\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .expect(1)
            .mount(&server)
            .await;
        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::Compatible,
            "",
            RetryConfig::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.translated_text, "\n译文 \n");
        assert_eq!(sink.events.last(), Some(&CapturedEvent::Done));
    }

    #[tokio::test]
    async fn terminal_signals_with_no_readable_text_emit_one_error() {
        let server = MockServer::start().await;
        let whitespace_stop = "data: {\"choices\":[{\"delta\":{\"content\":\" \\n\\t\\u3000\"},\"finish_reason\":\"stop\"}]}\n\n";
        Mock::given(method("POST"))
            .respond_with(SequenceResponder::new(vec![
                ResponseTemplate::new(200).set_body_string("data: [DONE]\n\n"),
                ResponseTemplate::new(200).set_body_string(whitespace_stop),
            ]))
            .mount(&server)
            .await;

        for intermediate_chunk in [None, Some(" \n\t\u{3000}")] {
            let mut sink = TestSink::default();
            let result = run_request(
                &mut sink,
                &server.uri(),
                &Provider::Ollama,
                "",
                RetryConfig::default(),
            )
            .await;

            let message = "翻译服务未返回译文。请重试。";
            assert!(matches!(result, Err(error) if error == message));
            let mut expected = Vec::new();
            expected.extend(intermediate_chunk.map(|text| CapturedEvent::Chunk(text.into())));
            expected.push(CapturedEvent::Error(message.into()));
            assert_eq!(sink.events, expected);
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn normal_stop_at_eof_completes_with_separate_final_usage() {
        let server = MockServer::start().await;
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"  完整译文。\\n\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,",
            "\"total_tokens\":18}}\n\n",
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;

        let mut sink = TestSink::default();
        let completion = run_request(
            &mut sink,
            &server.uri(),
            &Provider::Ollama,
            "",
            RetryConfig::default(),
        )
        .await
        .expect("a natural stop should complete");
        let usage = TranslationUsage {
            prompt_tokens: 11,
            completion_tokens: 7,
            total_tokens: 18,
        };
        assert_eq!(completion.translated_text, "  完整译文。\n");
        assert!(!completion.cancelled);
        assert_eq!(completion.usage, Some(usage.clone()));
        assert_eq!(
            sink.events,
            vec![
                CapturedEvent::Chunk("  完整译文。\n".into()),
                CapturedEvent::Usage(usage),
                CapturedEvent::Done,
            ]
        );
    }

    #[test]
    fn trial_inputs_are_validated_before_any_request() {
        // A missing model or credential must produce actionable guidance instead of a provider
        // error, and Ollama legitimately needs no credential.
        assert!(validate_trial_inputs(&Provider::DeepSeek, "sk-test", "").is_some());
        assert!(validate_trial_inputs(&Provider::DeepSeek, "  ", "deepseek-chat").is_some());
        assert!(validate_trial_inputs(&Provider::OpenRouter, "", "mistral").is_some());
        assert!(validate_trial_inputs(&Provider::DeepSeek, "sk-test", "deepseek-chat").is_none());
        assert!(validate_trial_inputs(&Provider::Ollama, "", "mistral").is_none());
    }

    #[test]
    fn managed_client_uses_bounded_timeouts() {
        // Regression guard for the previous `Client::new()`, which configured no timeout at all
        // and let a stalled provider leave the UI waiting on a request that never resolved.
        assert!(CONNECT_TIMEOUT > Duration::ZERO);
        assert!(REQUEST_TIMEOUT > CONNECT_TIMEOUT);
        let _ = crate::network::Clients::default()
            .for_service(&crate::AppConfig::default())
            .unwrap();
    }

    #[tokio::test]
    async fn silent_provider_fails_instead_of_hanging() {
        let server = MockServer::start().await;
        // The provider accepts the request and then goes quiet for far longer than the client's
        // read budget. Previously this left the request in flight indefinitely.
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(3))
                    .set_body_string(sse_body("late")),
            )
            .mount(&server)
            .await;

        let started = std::time::Instant::now();
        let (sink, result) = run_request_with_client(
            &server.uri(),
            &Provider::DeepSeek,
            "sk-stall",
            RetryConfig {
                max_retries: 0,
                base_retry_ms: 1,
                ..RetryConfig::default()
            },
            Client::builder()
                .timeout(Duration::from_millis(250))
                .build()
                .expect("test client builds"),
        )
        .await;
        let elapsed = started.elapsed();

        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("a silent provider must fail rather than hang"),
        };
        assert!(
            elapsed < Duration::from_secs(2),
            "the configured read budget must cut the request short, took {elapsed:?}"
        );
        assert!(
            error.contains("timed out") || error.contains("timeout"),
            "a read-budget failure must be readable, got: {error}"
        );
        assert!(
            sink.events
                .iter()
                .any(|event| matches!(event, CapturedEvent::Error(_))),
            "the frontend must be told the request failed"
        );
    }

    #[tokio::test]
    async fn retries_share_one_translation_deadline() {
        let server = MockServer::start().await;
        let response_delay = Duration::from_millis(400);
        Mock::given(method("POST"))
            .respond_with(SequenceResponder::new(vec![
                ResponseTemplate::new(503)
                    .set_delay(response_delay)
                    .set_body_string("temporary"),
                ResponseTemplate::new(200)
                    .set_delay(response_delay)
                    .set_body_string(sse_body("late")),
            ]))
            .mount(&server)
            .await;

        let retry_config = RetryConfig {
            base_retry_ms: 1,
            total_timeout: Duration::from_millis(600),
            ..RetryConfig::default()
        };
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let (sink, result) = tokio::time::timeout(
            Duration::from_secs(2),
            run_request_with_client(&server.uri(), &Provider::Ollama, "", retry_config, client),
        )
        .await
        .expect("the full translation budget must expire before the individual HTTP attempt");

        // Each response fits on its own, but the retry must use the first attempt's deadline.
        let message = "Provider request timed out after 600ms".to_string();
        assert!(matches!(result, Err(error) if error == message));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        assert_eq!(
            sink.events,
            vec![CapturedEvent::Retry(1), CapturedEvent::Error(message)]
        );
    }

    #[test]
    fn editor_ipc_accepts_credential_references_and_rejects_raw_keys() {
        let mut data = serde_json::json!({
            "text": "sample", "sourceLang": "auto", "targetLang": "Chinese",
            "credentialRef": "opaque", "model": "demo", "requestId": 1, "profileId": "default",
            "apiBaseUrl": "https://example.invalid/v1", "provider": "compatible"
        });
        let request = EditorRequest::parse(&tauri::ipc::InvokeBody::Json(data.clone())).unwrap();
        assert_eq!(request.credential_ref, "opaque");
        data["apiKey"] = "synthetic-secret".into();
        let error = EditorRequest::parse(&tauri::ipc::InvokeBody::Json(data))
            .err()
            .unwrap();
        assert_eq!(error, "无效的翻译请求");
    }

    #[test]
    fn credential_assignments_are_ineligible_for_automatic_send_and_history() {
        let mut config = AppConfig::default();
        config.desktop.limit = 500;
        for sample in [
            "Header: ghp_synthetic",
            "export KEY=ghp_synthetic",
            "export KEY = 'ghp_synthetic'",
            "run --key=\"ghp_synthetic\"",
            "run --key=`ghp_synthetic`",
            "set KEY=eyJabcde=.abcdefgh=.ijklmnop",
        ] {
            let block = crate::aura_guard::detect_sensitive_clipboard(sample);
            assert_eq!(
                (automatic_allowed(&config, sample), block.is_none()),
                (false, false)
            );
            let reason = block.unwrap().reason;
            assert!(!reason.contains("synthetic") && !reason.contains("eyJ"));
        }
        let plain = "export COLOR='forest green'";
        assert!(automatic_allowed(&config, plain));
        assert!(crate::aura_guard::detect_sensitive_clipboard(plain).is_none());
    }

    #[test]
    fn automatic_limits_and_binding_are_rechecked() {
        let mut c = AppConfig::default();
        c.desktop.limit = 6;
        assert!(automatic_allowed(&c, "你好"));
        assert!(!automatic_allowed(&c, "1234567"));
        c.desktop.limit = 100;
        assert!(!automatic_allowed(&c, "password=synthetic"));
        c.desktop.paused_until = u64::MAX;
        assert!(!automatic_allowed(&c, "hello"));
        assert!(
            check_binding(&c, &c.provider, "https://changed.invalid", &c.model, false).is_err()
        );
        assert!(check_binding(&c, &c.provider, &c.api_base_url, "other-model", true).is_err());
    }

    #[tokio::test]
    async fn language_pair_override_cannot_send_the_same_language_to_a_valid_profile() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("ok")))
            .mount(&server)
            .await;
        let config = AppConfig::default();
        let url = server.uri();
        let mut request = test_request(&url, &Provider::Compatible, "");
        request.config = Some(&config);
        request.source_lang = "Chinese";
        let (_tx, rx) = oneshot::channel();
        let result = translate_stream_with_sink(
            &mut TestSink::default(),
            &Client::new(),
            rx,
            request,
            42,
            RetryConfig::default(),
        )
        .await;
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn language_pair_is_checked_before_sending_a_request() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("ok")))
            .mount(&server)
            .await;
        let mut c = AppConfig {
            provider: Provider::Compatible,
            api_base_url: server.uri(),
            model: "local".into(),
            source_lang: "Chinese".into(),
            ..Default::default()
        };
        c.desktop.local_only = true;
        let client = crate::network::Clients::default().for_service(&c).unwrap();
        assert!(check_binding(&c, &c.provider, &c.api_base_url, &c.model, true).is_err());
        let result = translate_setup_sample(&client, &c).await;
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
        assert!(!result.ok);
        assert!(result.message.contains("原文语言"));
        for (source, second) in [("English", ""), ("auto", ""), ("auto", "English")] {
            c.source_lang = source.into();
            c.recipe.second = second.into();
            assert!(check_binding(&c, &c.provider, &c.api_base_url, &c.model, true).is_ok());
            assert!(translate_setup_sample(&client, &c).await.ok);
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn compatible_json_sample_sends_no_user_prompt_and_rejects_truncation() {
        let server = MockServer::start().await;
        let mut c = AppConfig {
            provider: Provider::Compatible,
            api_base_url: server.uri(),
            model: "local".into(),
            ..Default::default()
        };
        c.recipe.prompt = "private-prompt".into();
        c.recipe.terms = "private=private".into();
        c.recipe.stream = "json".into();
        c.desktop.local_only = true;
        let client = crate::network::Clients::default().for_service(&c).unwrap();
        for reason in ["stop", "length"] {
            let _guard=Mock::given(method("POST")).and(path("/chat/completions"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"choices":[{"message":{"content":"你好"},"finish_reason":reason}]})))
                .expect(1).mount_as_scoped(&server).await;
            let result = translate_setup_sample(&client, &c).await;
            assert_eq!(result.ok, reason == "stop");
            if result.ok {
                assert_eq!(result.translated_text.as_deref(), Some("你好"));
            }
        }
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        for req in requests {
            let body = req.body_json::<serde_json::Value>().unwrap();
            assert_eq!(body["stream"], false);
            assert_eq!(body["messages"][1]["content"], TRIAL_SAMPLE_TEXT);
            assert!(!body.to_string().contains("private"));
        }
    }

    #[tokio::test]
    async fn json_without_content_type_is_accepted_when_streaming_requested() {
        let server = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"choices":[{"message":{"content":"完整"}}],"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}"#))
            .expect(1).mount(&server).await;
        let mut sink = TestSink::default();
        let result = run_request(
            &mut sink,
            &server.uri(),
            &Provider::Compatible,
            "",
            RetryConfig::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.translated_text, "完整");
        assert_eq!(result.usage.unwrap().total_tokens, 3);
    }

    #[test]
    fn dictionary_only_for_words_and_glossary_is_preserved() {
        let mut c = AppConfig::default();
        c.desktop.dictionary = true;
        c.recipe.terms = "robust = 稳健".into();
        let mut req = test_request("http://localhost", &Provider::Compatible, "");
        req.config = Some(&c);
        assert!(prompt(&req).contains("IPA"));
        req.text = "A robust translation";
        assert!(!prompt(&req).contains("IPA"));
        assert!(prompt(&req).contains("robust = 稳健"));
        assert!(prompt(&req).contains("Preserve code"));
    }

    #[tokio::test]
    async fn dictionary_requests_distinguish_homographs_by_source_language() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse_body("释义")))
            .mount(&server)
            .await;
        let mut config = AppConfig::default();
        config.desktop.local_only = true;
        config.desktop.dictionary = true;
        let client = crate::network::Clients::default()
            .for_service(&config)
            .unwrap();
        let url = server.uri();
        let sources = ["German", "English", "auto"];
        for source in sources {
            let mut request = test_request(&url, &Provider::Compatible, "");
            request.config = Some(&config);
            request.text = "Gift";
            request.source_lang = source;
            let (_tx, rx) = oneshot::channel();
            let result = translate_stream_with_sink(
                &mut TestSink::default(),
                &client,
                rx,
                request,
                42,
                RetryConfig::default(),
            )
            .await
            .unwrap();
            assert_eq!(result.translated_text, "释义");
        }

        let requests = server.received_requests().await.unwrap();
        let bodies: Vec<_> = requests
            .iter()
            .map(|request| request.body_json::<serde_json::Value>().unwrap())
            .collect();
        assert_eq!(bodies.len(), sources.len());
        assert_ne!(bodies[0]["messages"], bodies[1]["messages"]);
        for (body, source) in bodies.iter().zip(sources) {
            let system = body["messages"][0]["content"].as_str().unwrap();
            assert_eq!(body["messages"][1]["content"], "Gift");
            assert!(system.contains("IPA") && system.contains("Chinese"));
            if source == "auto" {
                assert!(system.to_lowercase().contains("detect"));
            } else {
                assert!(system.contains(source), "{system}");
                assert!(!system.to_lowercase().contains("detect"));
            }
        }
    }

    #[tokio::test]
    async fn compatible_multiline_sse_and_partial_usage() {
        let server = MockServer::start().await;
        let response = concat!(
            "data: {\"choices\":[\r\n",
            "data: {\"delta\":{\"content\":\"译文\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"finish_reason\":\"stop\"}],\"usage\":{\"total_tokens\":4}}\n\n"
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(response))
            .expect(1)
            .mount(&server)
            .await;
        let result = run_request(
            &mut TestSink::default(),
            &server.uri(),
            &Provider::Compatible,
            "",
            RetryConfig::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.translated_text, "译文");
        assert!(result.usage.is_none());
    }

    #[tokio::test]
    async fn mcp_cancel_during_handshake_never_lists_or_calls_tools() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .expect(1)
            .mount(&server)
            .await;
        let mut c = AppConfig {
            provider: Provider::Mcp,
            api_base_url: server.uri(),
            ..Default::default()
        };
        c.recipe.approved = c.api_base_url.clone();
        let mut request = test_request(&c.api_base_url, &Provider::Mcp, "");
        request.config = Some(&c);
        let mut sink = TestSink::default();
        let (tx, rx) = oneshot::channel();
        let client = crate::network::Clients::default().for_service(&c).unwrap();
        let cancel = async {
            while server.received_requests().await.unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tx.send(()).unwrap();
        };
        let result = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(
                translate_stream_with_sink(
                    &mut sink,
                    &client,
                    rx,
                    request,
                    1,
                    RetryConfig::default()
                ),
                cancel
            )
            .0
        })
        .await
        .unwrap()
        .unwrap();
        assert!(result.cancelled);
        assert_eq!(sink.events, vec![CapturedEvent::Done]);
    }
}
