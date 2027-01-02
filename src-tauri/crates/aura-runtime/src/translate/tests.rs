use super::response::{finish_failure_message, parse_sse_line, SseLine, StreamUpdate};
use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex as StdMutex};

use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use wiremock::{
    matchers::{header, method, path},
    Mock, MockServer, Request, Respond, ResponseTemplate,
};
#[cfg(windows)]
mod active_bench;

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
    pub http_status: Option<u16>,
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
        before_send: None,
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
                idempotent: true,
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
#[cfg(any(feature = "standalone", feature = "dsh"))]
async fn tool_and_host_transports_honor_the_final_send_guard() {
    // Neither transport goes through the chat-completions retry loop.
    #[cfg(feature = "dsh")]
    crate::scope::isolated_host();
    #[cfg(feature = "dsh")]
    let config = AppConfig::default();
    #[cfg(feature = "standalone")]
    let server = MockServer::start().await;
    #[cfg(feature = "standalone")]
    let config = AppConfig {
        provider: Provider::Mcp,
        api_base_url: server.uri(),
        model: "fixture".into(),
        ..AppConfig::default()
    };
    let mut request = test_request(&config.api_base_url, &config.provider, "");
    request.config = Some(&config);
    request.before_send = Some(&|| false);
    let (_cancel, rx) = oneshot::channel();
    let mut sink = TestSink::default();
    let result = translate_stream_with_sink(
        &mut sink,
        &Client::new(),
        rx,
        request,
        42,
        RetryConfig::default(),
    )
    .await;
    assert_eq!(result.err().as_deref(), Some(ABANDONED_TRANSLATION));
    assert!(matches!(sink.events.as_slice(), [CapturedEvent::Error(_)]));
    #[cfg(feature = "standalone")]
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
#[cfg(feature = "standalone")]
async fn mcp_rechecks_the_send_guard_after_tool_discovery() {
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicBool, Ordering};

    let server = MockServer::start().await;
    let allowed = Arc::new(AtomicBool::new(true));
    let revoke = allowed.clone();
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let msg = request.body_json::<Value>().unwrap();
            let result = match msg["method"].as_str().unwrap() {
                "initialize" => json!({
                    "protocolVersion": msg["params"]["protocolVersion"], "capabilities": {"tools": {}}
                }),
                "notifications/initialized" => return ResponseTemplate::new(202),
                "tools/list" => {
                    // Revoke synchronously before returning the list. There is no
                    // race between a test timer and transmission of the source.
                    revoke.store(false, Ordering::Release);
                    json!({"tools":[{"name":"translate","inputSchema":{
                        "type":"object","properties":{"text":{"type":"string"}}
                    }}]})
                }
                _ => json!({"structuredContent":{"translation":"unexpected"}}),
            };
            ResponseTemplate::new(200)
                .set_body_json(json!({"jsonrpc":"2.0", "id":msg["id"], "result":result}))
        })
        .mount(&server)
        .await;
    let mut config = AppConfig {
        provider: Provider::Mcp,
        api_base_url: server.uri(),
        model: "translate".into(),
        ..Default::default()
    };
    config.recipe.approved = config.api_base_url.clone();
    let check = || allowed.load(Ordering::Acquire);
    let mut request = test_request(&config.api_base_url, &config.provider, "");
    request.config = Some(&config);
    request.before_send = Some(&check);
    let mut sink = TestSink::default();
    let (_cancel, rx) = oneshot::channel();
    let result = translate_stream_with_sink(
        &mut sink,
        &Client::builder().no_proxy().build().unwrap(),
        rx,
        request,
        42,
        RetryConfig::default(),
    )
    .await;
    assert!(!check());
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
    assert_eq!(result.err().as_deref(), Some(ABANDONED_TRANSLATION));
    assert!(matches!(sink.events.as_slice(), [CapturedEvent::Error(_)]));
}

#[tokio::test]
async fn revoked_route_cannot_reach_a_second_attempt() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    let allowed = std::sync::atomic::AtomicBool::new(true);
    let guard = || allowed.swap(false, std::sync::atomic::Ordering::AcqRel);
    let url = server.uri();
    let mut q = test_request(&url, &Provider::Compatible, "");
    q.before_send = Some(&guard);
    let mut sink = TestSink::default();
    let (_cancel, rx) = oneshot::channel();
    let result = translate_stream_with_sink(
        &mut sink,
        &Client::new(),
        rx,
        q,
        42,
        RetryConfig {
            idempotent: true,
            base_retry_ms: 1,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(result.err().as_deref(), Some(ABANDONED_TRANSLATION));
    assert!(matches!(
        sink.events.as_slice(),
        [CapturedEvent::Retry(1), CapturedEvent::Error(_)]
    ));
}

#[tokio::test]
async fn ambiguous_server_error_does_not_replay_a_paid_post() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    let mut sink = TestSink::default();
    assert!(run_request(
        &mut sink,
        &server.uri(),
        &Provider::Compatible,
        "",
        RetryConfig::default()
    )
    .await
    .is_err());
    assert!(matches!(sink.events.as_slice(), [CapturedEvent::Error(_)]));
}

#[tokio::test]
async fn revocation_cancels_a_silent_service() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .expect(1)
        .mount(&server)
        .await;
    let config = AppConfig {
        provider: Provider::Compatible,
        api_base_url: server.uri(),
        model: "test".into(),
        ..Default::default()
    };
    let runtime = crate::Runtime::isolated().unwrap();
    let registry = crate::request::CancellationRegistry::default();
    let (_reg, signal) = registry.register(9).unwrap();
    let live = Arc::new(AtomicBool::new(true));
    let guard = live.clone();
    let (tx, rx) = oneshot::channel();
    runtime
        .submit(
            signal,
            Intent {
                config,
                text: "test".into(),
                source_lang: "auto".into(),
                target_lang: "Chinese".into(),
                automatic: true,
            },
            TestSink::default(),
            move || guard.load(Ordering::Acquire),
            move |r| {
                let _ = tx.send(r);
            },
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while server.received_requests().await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        live.store(false, Ordering::Release);
        assert_eq!(
            rx.await.unwrap().err().as_deref(),
            Some(ABANDONED_TRANSLATION)
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn changing_a_persisted_profile_revokes_a_silent_stream_without_a_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = AppConfig {
        provider: Provider::Compatible,
        api_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        model: "local".into(),
        ..Default::default()
    };
    config.save().unwrap();
    let version = crate::scope::SettingsVersion::capture().unwrap();
    let runtime = crate::Runtime::isolated().unwrap();
    let registry = crate::request::CancellationRegistry::default();
    let (_registration, signal) = registry.register(42).unwrap();
    let (finish, result) = oneshot::channel();
    runtime
        .submit(
            signal,
            Intent {
                config,
                text: "fixture".into(),
                source_lang: "auto".into(),
                target_lang: "Chinese".into(),
                automatic: true,
            },
            TestSink::default(),
            move || version.current(),
            move |result| {
                let _ = finish.send(result);
            },
        )
        .unwrap();
    let _silent = tokio::time::timeout(
        Duration::from_secs(3),
        accept_translation_request(&listener),
    )
    .await
    .unwrap();
    std::fs::write(crate::profiles::profiles_path(), b"{}").unwrap();
    // Allow scheduler jitter but fail if the 50 ms watchdog moves to 500 ms.
    let outcome = tokio::time::timeout(Duration::from_millis(400), result)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outcome.err().as_deref(), Some(ABANDONED_TRANSLATION));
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
            idempotent: true,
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
    // A cancelled POST may still reach the listener after the client drops.
    // Never return this listener to the shared pool for the next test.
    let server = MockServer::builder().start().await;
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
            idempotent: true,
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
    let partial =
        "data: {\"choices\":[{\"delta\":{\"content\":\"部分译文\"},\"finish_reason\":null}]}\n\n";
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
    // This test counts every POST. A dedicated listener cannot receive a
    // delayed request from a previous test that leased the same pooled port.
    let server = MockServer::builder().start().await;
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
        idempotent: true,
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
    assert!(check_binding(&c, &c.provider, "https://changed.invalid", &c.model, false).is_err());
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
#[cfg(feature = "standalone")]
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
            translate_stream_with_sink(&mut sink, &client, rx, request, 1, RetryConfig::default()),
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
