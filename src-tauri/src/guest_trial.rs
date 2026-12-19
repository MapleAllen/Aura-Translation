use crate::guest_endpoint::{parse_bundled_endpoint, parse_endpoint};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::time::Duration;
use tauri::State;
use url::Url;

const MAX_CHARACTERS: usize = 500;
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const LANGUAGES: &[&str] = &[
    "Chinese",
    "English",
    "Japanese",
    "Korean",
    "French",
    "German",
    "Spanish",
    "Russian",
    "Arabic",
    "Portuguese",
];

pub struct GuestTrial {
    endpoint: Option<Url>,
}

impl GuestTrial {
    pub fn from_environment() -> Self {
        let runtime_override = std::env::var("AURA_GUEST_TRIAL_URL_OVERRIDE").ok();
        Self::new(select_endpoint(
            option_env!("AURA_GUEST_TRIAL_URL"),
            runtime_override.as_deref(),
        ))
    }

    fn new(endpoint: Option<Url>) -> Self {
        Self { endpoint }
    }

    pub fn status(&self) -> GuestTrialStatus {
        GuestTrialStatus {
            available: self.endpoint.is_some(),
            max_characters: MAX_CHARACTERS,
        }
    }

    async fn translate(
        &self,
        text: &str,
        source_lang: &str,
        target_lang: &str,
        proxy: &crate::network::ProxySettings,
    ) -> Result<GuestTrialTranslation, GuestTrialError> {
        let endpoint = self
            .endpoint
            .as_ref()
            .ok_or_else(GuestTrialError::unavailable)?;
        let request = validate_request(text, source_lang, target_lang)?;
        let route = crate::network::Route::resolve(proxy, is_loopback(endpoint))
            .inspect_err(|_| crate::diagnostics::record(crate::diagnostics::Code::NetworkProxy))
            .map_err(|_| GuestTrialError::unavailable())?;
        let client = route
            .apply(Client::builder())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(25))
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .inspect_err(|e| crate::diagnostics::service_failure(e, None))
            .map_err(|_| GuestTrialError::unavailable())?;

        let mut response = client
            .post(endpoint.clone())
            .json(&request)
            .send()
            .await
            .map_err(|error| {
                crate::diagnostics::record(crate::diagnostics::transport_code(
                    &error,
                    Some(&route),
                    crate::diagnostics::Code::Network,
                ));
                if error.is_timeout() {
                    GuestTrialError::timeout()
                } else {
                    GuestTrialError::new("network", "无法连接游客试译服务，请检查网络后再试。")
                }
            })?;
        let status = response.status();
        crate::diagnostics::http_status(status);
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=86_400).contains(value));

        if !status.is_success() {
            let gateway_error = match status {
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                    read_response(&mut response)
                        .await
                        .ok()
                        .and_then(|body| serde_json::from_slice::<GatewayError>(&body).ok())
                }
                _ => None,
            };
            return Err(map_gateway_error(
                status,
                gateway_error.as_ref().map(|error| error.code.as_str()),
                retry_after,
            ));
        }

        let body = read_response(&mut response).await?;
        let translation: GuestTrialTranslation =
            serde_json::from_slice(&body).map_err(|_| GuestTrialError::upstream())?;
        if translation.translated_text.trim().is_empty() {
            return Err(GuestTrialError::upstream());
        }
        Ok(translation)
    }
}

fn is_loopback(endpoint: &Url) -> bool {
    endpoint.host_str().is_some_and(|host| {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
    })
}

fn select_endpoint(bundled: Option<&str>, runtime_override: Option<&str>) -> Option<Url> {
    bundled.and_then(parse_bundled_endpoint).or_else(|| {
        runtime_override
            .and_then(parse_endpoint)
            .filter(|endpoint| {
                matches!(endpoint.scheme(), "http" | "https") && is_loopback(endpoint)
            })
    })
}

#[derive(Clone, Serialize)]
pub struct GuestTrialStatus {
    pub available: bool,
    pub max_characters: usize,
}

#[derive(Serialize)]
struct GuestTrialRequest<'a> {
    text: &'a str,
    source_lang: &'a str,
    target_lang: &'a str,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GuestTrialTranslation {
    pub translated_text: String,
}

#[derive(Deserialize)]
struct GatewayError {
    code: String,
}

#[derive(Debug, Serialize)]
pub struct GuestTrialError {
    code: &'static str,
    message: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

impl GuestTrialError {
    fn new(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            retry_after_seconds: None,
        }
    }

    fn unavailable() -> Self {
        Self::new(
            "unavailable",
            "游客试译暂时不可用，可在设置中配置自己的翻译服务。",
        )
    }

    fn invalid_input() -> Self {
        Self::new("invalid_input", "请输入要翻译的文字，并选择受支持的语种。")
    }

    fn too_long() -> Self {
        Self::new("too_long", "内容超过游客试译的字数上限，请缩短后再试。")
    }

    fn timeout() -> Self {
        Self::new("timeout", "游客试译响应超时，请稍后重试。")
    }

    fn upstream() -> Self {
        Self::new("upstream", "游客试译服务响应异常，请稍后重试。")
    }

    fn with_retry_after(mut self, retry_after_seconds: Option<u64>) -> Self {
        self.retry_after_seconds = retry_after_seconds;
        self
    }
}

fn validate_request<'a>(
    text: &'a str,
    source_lang: &'a str,
    target_lang: &'a str,
) -> Result<GuestTrialRequest<'a>, GuestTrialError> {
    let text = text.trim();
    if text.is_empty()
        || (source_lang != "auto" && !LANGUAGES.contains(&source_lang))
        || !LANGUAGES.contains(&target_lang)
    {
        return Err(GuestTrialError::invalid_input());
    }
    if text.chars().take(MAX_CHARACTERS + 1).count() > MAX_CHARACTERS {
        return Err(GuestTrialError::too_long());
    }
    Ok(GuestTrialRequest {
        text,
        source_lang,
        target_lang,
    })
}

async fn read_response(response: &mut reqwest::Response) -> Result<Vec<u8>, GuestTrialError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        crate::diagnostics::service_failure(&error, None);
        if error.is_timeout() {
            GuestTrialError::timeout()
        } else {
            GuestTrialError::upstream()
        }
    })? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(GuestTrialError::upstream());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn map_gateway_error(
    status: StatusCode,
    code: Option<&str>,
    retry_after: Option<u64>,
) -> GuestTrialError {
    match (status, code) {
        (StatusCode::BAD_REQUEST, _) => GuestTrialError::invalid_input(),
        (StatusCode::PAYLOAD_TOO_LARGE, _) => GuestTrialError::too_long(),
        (StatusCode::TOO_MANY_REQUESTS, Some("daily_limit")) => {
            GuestTrialError::new("budget_exhausted", "今天的游客试译额度已用完，请稍后再来。")
                .with_retry_after(retry_after)
        }
        (StatusCode::TOO_MANY_REQUESTS, _) => {
            GuestTrialError::new("rate_limited", "请求过于频繁，请稍后再试。")
                .with_retry_after(retry_after)
        }
        (StatusCode::SERVICE_UNAVAILABLE, Some("service_busy")) => {
            GuestTrialError::new("busy", "游客试译服务正忙，请稍后再试。")
                .with_retry_after(retry_after)
        }
        (StatusCode::SERVICE_UNAVAILABLE, _) => GuestTrialError::unavailable(),
        (StatusCode::GATEWAY_TIMEOUT, _) => GuestTrialError::timeout(),
        _ => GuestTrialError::upstream(),
    }
}

#[tauri::command]
pub fn get_guest_trial_status(
    app: tauri::AppHandle,
    trial: State<'_, GuestTrial>,
) -> GuestTrialStatus {
    let mut status = trial.status();
    status.available &= !crate::current_config(&app).desktop.local_only;
    status
}

#[tauri::command]
pub async fn guest_trial_translate(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    trial: State<'_, GuestTrial>,
    text: String,
    source_lang: String,
    target_lang: String,
) -> Result<GuestTrialTranslation, GuestTrialError> {
    let prefs = crate::current_config(&app).desktop;
    if window.label() != crate::TRANSLATION_WINDOW_LABEL || prefs.local_only {
        return Err(GuestTrialError::unavailable());
    }
    trial
        .translate(&text, &source_lang, &target_lang, &prefs.proxy)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest_endpoint::TRIAL_PATH;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn requires_a_bundled_https_endpoint_or_literal_loopback_override() {
        let release = "https://gateway.example/v1/trial";
        let local = "http://127.0.0.1:8765/v1/trial";
        assert_eq!(
            select_endpoint(Some(release), Some(local))
                .unwrap()
                .as_str(),
            release
        );
        assert_eq!(select_endpoint(None, Some(local)).unwrap().as_str(), local);
        assert!(select_endpoint(None, Some("http://[::1]:8765/v1/trial")).is_some());
        assert!(select_endpoint(None, Some(release)).is_none());
        for invalid in [
            "http://gateway.example/v1/trial",
            "https://secret@gateway.example/v1/trial",
            "https://@gateway.example/v1/trial",
            "https://gateway.example/v1/trial?key=abc",
            "https://gateway.example/v1/trial#debug",
            "https://gateway.example",
            "https:gateway.example/v1/trial",
            "https:///gateway.example/v1/trial",
            "https://gateway.example/other/../v1/trial",
            "https://gateway.exa\tmple/v1/trial",
        ] {
            assert!(parse_bundled_endpoint(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn limits_trimmed_input_by_unicode_scalar_count() {
        let text = format!(" {} ", "🙂".repeat(MAX_CHARACTERS));
        assert!(validate_request(&text, "auto", "Chinese").is_ok());
        assert!(matches!(
            validate_request(&format!("{text}好"), "auto", "Chinese"),
            Err(GuestTrialError {
                code: "too_long",
                ..
            })
        ));
        assert!(matches!(
            validate_request("Hello", "English", "auto"),
            Err(GuestTrialError {
                code: "invalid_input",
                ..
            })
        ));
    }

    #[tokio::test]
    async fn only_posts_the_translation_input_and_reads_the_result() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TRIAL_PATH))
            .and(body_json(
                json!({"text":"Hello!","source_lang":"auto","target_lang":"Chinese"}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"translated_text":"你好！"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let url = format!("{}{TRIAL_PATH}", server.uri());
        let trial = GuestTrial::new(select_endpoint(None, Some(&url)));

        assert!(trial.status().available);
        assert_eq!(
            trial
                .translate(" Hello! ", "auto", "Chinese", &Default::default())
                .await
                .unwrap()
                .translated_text,
            "你好！"
        );
        let requests = server.received_requests().await.unwrap();
        assert!(!requests[0].headers.contains_key("authorization"));
    }

    #[tokio::test]
    async fn daily_limit_uses_a_stable_code_and_retry_hint() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TRIAL_PATH))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("Retry-After", "17")
                    .set_body_json(json!({"code":"daily_limit","message":"gateway detail"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let url = format!("{}{TRIAL_PATH}", server.uri());
        let trial = GuestTrial::new(select_endpoint(None, Some(&url)));

        let error = trial
            .translate("Hello", "auto", "Chinese", &Default::default())
            .await
            .unwrap_err();
        assert_eq!(error.code, "budget_exhausted");
        assert_eq!(error.retry_after_seconds, Some(17));
        assert_ne!(error.message, "gateway detail");
    }

    #[tokio::test]
    async fn does_not_resend_text_on_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TRIAL_PATH))
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("location", format!("{}/redirected", server.uri())),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/redirected"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let url = format!("{}{TRIAL_PATH}", server.uri());
        let trial = GuestTrial::new(select_endpoint(None, Some(&url)));

        let error = trial
            .translate("Hello", "auto", "Chinese", &Default::default())
            .await
            .unwrap_err();
        assert_eq!(error.code, "upstream");
    }
}
