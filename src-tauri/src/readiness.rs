use crate::config::{AppConfig, Provider};
use reqwest::{
    header::{HeaderName, HeaderValue},
    Client, Response, StatusCode,
};
use serde::Serialize;
use serde_json::Value;

const MAX_PROBE_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStatusLevel {
    Ready,
    NeedsSetup,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct RuntimeChecklistItem {
    pub code: String,
    pub label: String,
    pub ok: bool,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct RuntimeStatus {
    pub level: RuntimeStatusLevel,
    pub summary: String,
    pub can_translate_now: bool,
    pub checklist: Vec<RuntimeChecklistItem>,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct ProviderProbeResult {
    pub ok: bool,
    pub message: String,
}

pub fn is_translation_ready(config: &AppConfig) -> bool {
    has_base_url(config) && has_model(config) && has_required_api_key(config)
}

pub fn should_prompt_for_setup(config: &AppConfig) -> bool {
    !is_translation_ready(config)
}

pub fn build_runtime_status(config: &AppConfig) -> RuntimeStatus {
    let checklist = vec![
        RuntimeChecklistItem {
            code: "provider".to_string(),
            label: format!("服务商：{}", provider_label(&config.provider)),
            ok: true,
        },
        RuntimeChecklistItem {
            code: "base_url".to_string(),
            label: "API 地址已配置".to_string(),
            ok: has_base_url(config),
        },
        RuntimeChecklistItem {
            code: "model".to_string(),
            label: "默认模型已选择".to_string(),
            ok: has_model(config),
        },
        RuntimeChecklistItem {
            code: "api_key".to_string(),
            label: if requires_api_key(&config.provider) {
                "API Key 已保存".to_string()
            } else {
                "Ollama 不需要 API Key".to_string()
            },
            ok: has_required_api_key(config),
        },
    ];

    if is_translation_ready(config) {
        RuntimeStatus {
            level: RuntimeStatusLevel::Ready,
            summary: format!(
                "Aura 已准备好使用 {} 和模型 {} 翻译。",
                provider_label(&config.provider),
                config.model
            ),
            can_translate_now: true,
            checklist,
        }
    } else {
        RuntimeStatus {
            level: RuntimeStatusLevel::NeedsSetup,
            summary: missing_setup_message(config),
            can_translate_now: false,
            checklist,
        }
    }
}

pub async fn probe_provider(client: &Client, config: &AppConfig) -> ProviderProbeResult {
    if !has_base_url(config) {
        return ProviderProbeResult {
            ok: false,
            message: "测试服务商前，请先填写 API 地址。".to_string(),
        };
    }

    if !has_model(config) {
        return ProviderProbeResult {
            ok: false,
            message: "测试服务商前，请先选择默认模型。".to_string(),
        };
    }

    if !has_required_api_key(config) {
        return ProviderProbeResult {
            ok: false,
            message: "请先保存 API Key；如果想使用本地服务商，可以切换到 Ollama。"
                .to_string(),
        };
    }

    let headers = match provider_headers(&config.provider, &config.api_key) {
        Ok(headers) => headers,
        Err(message) => {
            return ProviderProbeResult { ok: false, message };
        }
    };

    let body = serde_json::json!({
        "model": config.model,
        "messages": [
            { "role": "system", "content": "Reply with OK only." },
            { "role": "user", "content": "ping" }
        ],
        "temperature": 0,
        "stream": false,
        "max_tokens": 4
    });

    let mut request = client
        .post(config.provider.chat_completions_url(&config.api_base_url))
        .header("Content-Type", "application/json");
    for (name, value) in headers {
        request = request.header(name, value);
    }

    let response = match request.json(&body).send().await {
        Ok(response) => response,
        Err(err) => {
            return ProviderProbeResult {
                ok: false,
                message: format!(
                    "无法连接服务商，请检查网络连接和 API 地址。（{}）",
                    err
                ),
            };
        }
    };

    if response.status().is_success() {
        return match has_probe_completion(response).await {
            Ok(true) => ProviderProbeResult {
                ok: true,
                message: format!(
                    "{} 的服务商测试成功，使用模型 {}。",
                    provider_label(&config.provider),
                    config.model
                ),
            },
            Ok(false) => ProviderProbeResult {
                ok: false,
                message: "服务商未返回有效的对话结果。请检查 API 地址后重试。".to_string(),
            },
            Err(error) => ProviderProbeResult {
                ok: false,
                message: if error.is_timeout() {
                    "读取服务商响应超时。请稍后重试。".to_string()
                } else {
                    "无法读取服务商响应。请检查网络连接后重试。".to_string()
                },
            },
        };
    }

    ProviderProbeResult {
        ok: false,
        message: provider_http_error_message(response.status()),
    }
}

pub(super) fn provider_http_error_message(status: StatusCode) -> String {
    match status {
        StatusCode::UNAUTHORIZED => "认证失败。请检查当前服务商的 API Key。".to_owned(),
        StatusCode::FORBIDDEN => "服务商拒绝了本次请求。请检查账号权限和模型访问权限。".to_owned(),
        StatusCode::NOT_FOUND => "找不到翻译接口或模型。请检查 API 地址和模型 ID。".to_owned(),
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            "服务商无法处理本次请求。请检查模型 ID 和输入限制。".to_owned()
        }
        StatusCode::TOO_MANY_REQUESTS => "服务商触发了限流。请稍等后重试。".to_owned(),
        _ if status.is_server_error() => {
            format!("服务商暂时无法处理请求（HTTP {}）。请稍后重试。", status.as_u16())
        }
        _ => format!(
            "服务商拒绝了请求（HTTP {}）。请检查服务设置后重试。",
            status.as_u16()
        ),
    }
}

async fn has_probe_completion(mut response: Response) -> Result<bool, reqwest::Error> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PROBE_RESPONSE_BYTES as u64)
    {
        return Ok(false);
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > MAX_PROBE_RESPONSE_BYTES - bytes.len() {
            return Ok(false);
        }
        bytes.extend_from_slice(&chunk);
    }

    let Ok(body) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(false);
    };
    // This is a non-streaming connection check with a tiny token budget. A valid
    // message may have no text, especially when a reasoning model uses up the budget.
    Ok(body.get("error").is_none_or(Value::is_null)
        && body
            .get("choices")
            .and_then(Value::as_array)
            .is_some_and(|choices| {
                choices
                    .iter()
                    .any(|choice| choice.get("message").is_some_and(Value::is_object))
            }))
}

fn requires_api_key(provider: &Provider) -> bool {
    !matches!(provider, Provider::Ollama)
}

fn has_required_api_key(config: &AppConfig) -> bool {
    !requires_api_key(&config.provider) || !config.api_key.trim().is_empty()
}

fn has_model(config: &AppConfig) -> bool {
    !config.model.trim().is_empty()
}

fn has_base_url(config: &AppConfig) -> bool {
    !config.api_base_url.trim().is_empty()
}

fn missing_setup_message(config: &AppConfig) -> String {
    if !has_required_api_key(config) {
        return "请保存 API Key；如果想使用本地服务商，可以切换到 Ollama。".to_string();
    }

    if !has_model(config) {
        return "开始翻译前，请先选择默认模型。".to_string();
    }

    if !has_base_url(config) {
        return "请填写 API 地址，让 Aura 知道请求发送到哪里。".to_string();
    }

    "开始翻译前，请完成下面缺失的配置项。".to_string()
}

fn provider_label(provider: &Provider) -> &'static str {
    match provider {
        Provider::DeepSeek => "DeepSeek",
        Provider::OpenRouter => "OpenRouter",
        Provider::Ollama => "Ollama",
    }
}

fn provider_headers(
    provider: &Provider,
    api_key: &str,
) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
    match provider {
        Provider::Ollama => Ok(Vec::new()),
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
    let value = HeaderValue::from_str(&format!("Bearer {}", api_key))
        .map_err(|err| format!("API Key 请求头无效：{}", err))?;
    Ok((HeaderName::from_static("authorization"), value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ApiKeyStorage;
    use crate::hotkey;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use wiremock::{
        matchers::{method, path},
        Mock, MockServer, ResponseTemplate,
    };

    fn deepseek_config() -> AppConfig {
        AppConfig {
            api_key: "sk-test".to_string(),
            api_key_storage: ApiKeyStorage::System,
            active_profile_id: "default".to_string(),
            model: "deepseek-chat".to_string(),
            source_lang: "auto".to_string(),
            target_lang: "Chinese".to_string(),
            hotkey: hotkey::default_hotkey().to_string(),
            aura_mode_enabled: false,
            aura_guard_enabled: true,
            window_pinned: false,
            provider: Provider::DeepSeek,
            api_base_url: "https://api.deepseek.com".to_string(),
            available_models: vec!["deepseek-chat".to_string()],
            settings_window_placement: None,
            pinned_translation_placement: None,
            setup_completed: true,
            notifications_enabled: true,
        }
    }

    #[test]
    fn ready_status_requires_no_extra_action() {
        let status = build_runtime_status(&deepseek_config());
        assert_eq!(status.level, RuntimeStatusLevel::Ready);
        assert!(status.can_translate_now);
        assert!(status.checklist.iter().all(|item| item.ok));
    }

    #[test]
    fn missing_api_key_requires_setup() {
        let mut config = deepseek_config();
        config.api_key.clear();

        let status = build_runtime_status(&config);
        assert_eq!(status.level, RuntimeStatusLevel::NeedsSetup);
        assert!(!status.can_translate_now);
        assert!(should_prompt_for_setup(&config));
        assert_eq!(
            status
                .checklist
                .iter()
                .find(|item| item.code == "api_key")
                .unwrap()
                .ok,
            false
        );
    }

    #[test]
    fn ollama_is_ready_without_api_key() {
        let mut config = deepseek_config();
        config.provider = Provider::Ollama;
        config.api_key.clear();
        config.api_base_url = "http://localhost:11434".to_string();
        config.model = "qwen2.5".to_string();

        let status = build_runtime_status(&config);
        assert_eq!(status.level, RuntimeStatusLevel::Ready);
        assert!(status.can_translate_now);
    }

    #[tokio::test]
    async fn provider_probe_shows_the_status_without_the_raw_error_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/proxy/v2/chat/completions"))
            .respond_with(ResponseTemplate::new(500).set_body_string("错误".repeat(90)))
            .mount(&server)
            .await;

        let mut config = deepseek_config();
        config.api_base_url = format!("{}/proxy/v2/", server.uri());

        let result = probe_provider(&Client::new(), &config).await;

        assert!(!result.ok);
        assert!(result.message.contains("HTTP 500"));
        assert!(!result.message.contains("错误错误"));
    }

    #[tokio::test]
    async fn provider_probe_reports_authentication_without_waiting_for_the_error_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = deepseek_config();
        config.api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut socket = accept_probe_request(listener).await;
            socket
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 40\r\n\r\n")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let client = Client::builder().no_proxy().build().unwrap();

        let result =
            tokio::time::timeout(Duration::from_secs(1), probe_provider(&client, &config)).await;

        server.abort();
        let result = result.expect("a completed status line should classify the error");
        assert!(!result.ok);
        assert_eq!(result.message, "认证失败。请检查当前服务商的 API Key。");
    }

    #[tokio::test]
    async fn provider_probe_rejects_success_status_without_chat_completion() {
        let server = MockServer::start().await;
        let client = Client::new();
        let mut config = deepseek_config();
        let responses = [
            ("html", 200, "text/html", "<html>Sign in</html>"),
            ("empty", 204, "text/plain", ""),
            ("text", 200, "text/plain", "proxy health OK"),
            ("bad-json", 200, "application/json", "{"),
            (
                "empty-choices",
                200,
                "application/json",
                r#"{"choices":[]}"#,
            ),
            (
                "wrong-shape",
                200,
                "application/json",
                r#"{"choices":[{"message":"OK"}]}"#,
            ),
            (
                "error",
                200,
                "application/json",
                r#"{"error":{"message":"unknown model"}}"#,
            ),
            (
                "completion-with-error",
                200,
                "application/json",
                r#"{"error":{"message":"unknown model"},"choices":[{"message":{"content":"OK"}}]}"#,
            ),
        ];
        for (name, status, mime, body) in responses {
            Mock::given(method("POST"))
                .and(path(format!("/{name}/chat/completions")))
                .respond_with(ResponseTemplate::new(status).set_body_raw(body.as_bytes(), mime))
                .mount(&server)
                .await;
            config.api_base_url = format!("{}/{name}", server.uri());

            let result = probe_provider(&client, &config).await;

            assert!(!result.ok, "unexpected probe success for {name}");
            assert!(result.message.contains("请检查 API 地址"));
        }
    }

    #[tokio::test]
    async fn provider_probe_accepts_chat_message_without_fixed_text_or_content_type() {
        let server = MockServer::start().await;
        let client = Client::new();
        let mut config = deepseek_config();
        let responses = [
            (
                "plain-mime",
                "text/plain",
                r#"{"choices":[{"message":{"content":"Connected"}}]}"#,
            ),
            (
                "reasoning",
                "application/json",
                r#"{"error":null,"choices":[{"message":{"role":"assistant","content":null,"reasoning_content":"Thinking"},"finish_reason":"length"}]}"#,
            ),
        ];
        for (name, mime, body) in responses {
            Mock::given(method("POST"))
                .and(path(format!("/{name}/chat/completions")))
                .respond_with(ResponseTemplate::new(200).set_body_raw(body.as_bytes(), mime))
                .mount(&server)
                .await;
            config.api_base_url = format!("{}/{name}", server.uri());

            let result = probe_provider(&client, &config).await;

            assert!(result.ok, "{name}: {}", result.message);
        }
    }

    #[tokio::test]
    async fn provider_probe_rejects_an_oversized_chunked_completion() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = deepseek_config();
        config.api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut socket = accept_probe_request(listener).await;
            let mut response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            let completion = br#"{"choices":[{"message":{"content":"OK"}}]}"#;
            let whitespace = vec![b' '; MAX_PROBE_RESPONSE_BYTES / 2];
            // The JSON stays valid if read to EOF. Only the accumulated size should reject it.
            for chunk in [
                completion.as_slice(),
                whitespace.as_slice(),
                whitespace.as_slice(),
            ] {
                response.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
                response.extend_from_slice(chunk);
                response.extend_from_slice(b"\r\n");
            }
            response.extend_from_slice(b"0\r\n\r\n");
            let _ = socket.write_all(&response).await;
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();

        let result = probe_provider(&client, &config).await;

        assert!(!result.ok);
        assert!(result.message.contains("请检查 API 地址"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn provider_probe_applies_the_client_deadline_to_the_response_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = deepseek_config();
        config.api_base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut socket = accept_probe_request(listener).await;
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n\r\n{")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(500))
            .build()
            .unwrap();

        let result = probe_provider(&client, &config).await;

        server.abort();
        assert!(!result.ok);
        assert!(
            result.message.contains("读取服务商响应超时"),
            "{}",
            result.message
        );
    }

    async fn accept_probe_request(listener: TcpListener) -> BufReader<TcpStream> {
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
}
