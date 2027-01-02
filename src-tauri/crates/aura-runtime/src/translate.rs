//! Translation authorization, provider requests, retries and completion.
mod response;

use crate::{
    config::{AppConfig, Provider},
    history::TranslationUsage,
    readiness::provider_http_error_message,
};
use reqwest::{
    header::{HeaderName, HeaderValue},
    Client, Response, StatusCode,
};
use response::read_translation_stream;
use serde::Serialize;
use std::time::Duration;
use tokio::sync::oneshot;

pub(crate) const ABANDONED_TRANSLATION: &str = "本次翻译已被取消或替换。";

/// How long to wait for the TCP/TLS connection to a provider.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Default deadline for provider I/O, including the response body.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const EMPTY_TRANSLATION_ERROR: &str = "翻译服务未返回译文。请重试。";

#[derive(Clone, Serialize)]
pub struct TranslationErrorPayload {
    pub request_id: u64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
}

#[derive(Clone, Copy)]
struct RetryConfig {
    idempotent: bool,
    max_retries: u8,
    base_retry_ms: u64,
    total_timeout: Duration,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            idempotent: false,
            max_retries: 3,
            base_retry_ms: 200,
            total_timeout: REQUEST_TIMEOUT,
        }
    }
}

pub(crate) type SendGuard<'a> = Option<&'a (dyn Fn() -> bool + Sync)>;

struct TranslationRequest<'a> {
    before_send: SendGuard<'a>,
    config: Option<&'a AppConfig>,
    text: &'a str,
    source_lang: &'a str,
    target_lang: &'a str,
    api_key: &'a str,
    model: &'a str,
    api_base_url: &'a str,
    provider: &'a Provider,
}

pub struct StreamCompletion {
    pub translated_text: String,
    pub cancelled: bool,
    pub usage: Option<TranslationUsage>,
}

#[derive(Clone)]
pub struct Intent {
    pub config: AppConfig,
    pub text: String,
    pub source_lang: String,
    pub target_lang: String,
    pub automatic: bool,
}

impl crate::Runtime {
    /// A signal can only be obtained once from a live window's registry.
    pub fn submit(
        &self,
        signal: crate::request::CancelSignal,
        intent: Intent,
        mut sink: impl TranslationEventSink + Send + 'static,
        allowed: impl Fn() -> bool + Send + Sync + 'static,
        finish: impl FnOnce(Result<StreamCompletion, String>) + Send + 'static,
    ) -> Result<(), String> {
        let pool = self.clients.clone();
        self.enqueue(async move {
            let work = async {
                let c = &intent.config;
                if !allowed()
                    || intent.text.trim().is_empty()
                    || (intent.automatic && !automatic_allowed(c, &intent.text))
                {
                    return Err(ABANDONED_TRANSLATION.into());
                }
                check_binding(c, &c.provider, &c.api_base_url, &c.model, intent.automatic)?;
                crate::desktop::validate_model(&c.desktop, &c.model)?;
                if let Some(message) = validate_trial_inputs(&c.provider, &c.api_key, &c.model) {
                    return Err(message.to_owned());
                }
                let (client, route) = pool.routed(c)?;
                let before_send = || {
                    allowed()
                        && (!intent.automatic || automatic_allowed(c, &intent.text))
                        && crate::desktop::validate_service(c).is_ok()
                        && crate::network::Route::for_service(c).as_ref() == Ok(&route)
                };
                let request = TranslationRequest {
                    before_send: Some(&before_send),
                    config: Some(c),
                    text: &intent.text,
                    source_lang: &intent.source_lang,
                    target_lang: &intent.target_lang,
                    api_key: &c.api_key,
                    model: &c.model,
                    api_base_url: &c.api_base_url,
                    provider: &c.provider,
                };
                let stream = translate_stream_with_sink(
                    &mut sink,
                    &client,
                    signal.receiver,
                    request,
                    signal.request_id,
                    RetryConfig::default(),
                );
                tokio::pin!(stream);
                let mut guarded = std::future::poll_fn(|cx| {
                    if !allowed() {
                        return std::task::Poll::Ready(Err(ABANDONED_TRANSLATION.into()));
                    }
                    std::future::Future::poll(stream.as_mut(), cx)
                });
                // A silent provider still gets a 50 ms revocation check. The
                // next select re-arms the timer without an extra self-wake or
                // a burst of catch-up polls after suspension.
                let period = Duration::from_millis(50);
                let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let watch = route.watches_system(c);
                loop {
                    tokio::select! {
                        biased;
                        _ = tick.tick() => {
                            if watch && crate::network::Route::for_service(c).as_ref() != Ok(&route) {
                                return Err(ABANDONED_TRANSLATION.into());
                            }
                        }
                        result = &mut guarded => return result,
                    }
                }
            };
            finish(work.await);
        })
    }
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

pub trait TranslationEventSink {
    fn emit_chunk(&mut self, request_id: u64, content: String);
    fn emit_done(&mut self, request_id: u64);
    fn emit_error(&mut self, payload: TranslationErrorPayload);
    fn emit_retry(&mut self, request_id: u64, attempt: u8);
    fn emit_usage(&mut self, _request_id: u64, _usage: TranslationUsage) {}
    fn notify_background_success(&mut self) {}
    fn notify_background_error(&mut self, _message: &str) {}
    fn notify_background_retry(&mut self, _attempt: u8) {}
}
pub fn automatic_allowed(config: &AppConfig, text: &str) -> bool {
    !config.desktop.paused()
        && text.chars().count() <= config.desktop.limit
        && (!config.aura_guard_enabled
            || crate::aura_guard::detect_sensitive_clipboard(text).is_none())
}

pub fn check_binding(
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
    if (auto || provider == &Provider::Mcp || crate::scope::host_managed()) && model != config.model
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
    // Check before handing off to the host or starting an MCP subprocess.
    // MCP also checks each protocol message after asynchronous discovery.
    if (request.provider == &Provider::Mcp || crate::scope::host_managed())
        && request.before_send.is_some_and(|check| !check())
    {
        return Err(ABANDONED_TRANSLATION.to_owned().into());
    }
    #[cfg(feature = "dsh")]
    if request.provider == &Provider::Host {
        let config = request.config.ok_or_else(|| String::from("缺少翻译方案"))?;
        let stream = config.recipe.stream != "json";
        let (text, usage) =
            crate::host::translate(config, &prompt(&request), request.text, |part| {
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
    #[cfg(feature = "standalone")]
    if request.provider == &Provider::Mcp {
        let config = request.config.ok_or_else(|| String::from("缺少工具配置"))?;
        let session = crate::mcp::Session::open(client, config, request.before_send).await?;
        let msg = session
            .translate(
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
    if request.provider == &Provider::Mcp || crate::scope::host_managed() {
        return Err("服务路径不可用".to_string().into());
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
        if request.before_send.is_some_and(|check| !check()) {
            return Err(ABANDONED_TRANSLATION.to_owned().into());
        }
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
                if !retry_config.idempotent || !is_retryable_status(status) {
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

fn prompt(r: &TranslationRequest<'_>) -> String {
    let options = r.config.map(|c| aura_core::PromptOptions {
        dictionary: c.desktop.dictionary,
        instructions: &c.recipe.prompt,
        terms: &c.recipe.terms,
    });
    aura_core::prompt(r.source_lang, r.target_lang, r.text, options)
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

pub(crate) fn provider_headers(
    provider: &Provider,
    api_key: &str,
) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
    match provider {
        Provider::Compatible | Provider::Mcp if !api_key.trim().is_empty() => {
            Ok(vec![authorization_header(api_key)?])
        }
        Provider::Compatible | Provider::Mcp | Provider::Ollama => Ok(Vec::new()),
        #[cfg(feature = "dsh")]
        Provider::Host => Err(crate::host::ROUTE_ERROR.into()),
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
    err.is_connect()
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
pub fn validate_trial_inputs(
    provider: &Provider,
    api_key: &str,
    model: &str,
) -> Option<&'static str> {
    if model.trim().is_empty() {
        return Some("请先选择要使用的模型。");
    }
    if provider.requires_api_key() && api_key.trim().is_empty() {
        return Some("请先填入 API Key，或切换到本地 Ollama。");
    }
    None
}

/// Translate a real sample with the same provider settings as ordinary translation.
pub(crate) async fn translate_setup_sample(
    client: &Client,
    config: &AppConfig,
) -> TrialTranslationResult {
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
        before_send: None,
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
mod tests;
