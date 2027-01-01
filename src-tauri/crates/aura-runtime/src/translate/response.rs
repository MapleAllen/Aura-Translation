//! Bounded JSON and SSE decoding, including partial frames and final usage.
use super::{
    first_token_timeout, has_translation_text, StreamCompletion, StreamFailure,
    TranslationEventSink, TranslationUsage, EMPTY_TRANSLATION_ERROR,
};
use futures_util::StreamExt;
use reqwest::Response;
use serde::Deserialize;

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

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SseLine {
    Ignore,
    Done,
    Update(StreamUpdate),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct StreamUpdate {
    pub(super) contents: Vec<String>,
    pub(super) usage: Option<TranslationUsage>,
    pub(super) stopped: bool,
    pub(super) finish_failure: Option<&'static str>,
}

pub(super) async fn read_translation_stream<S: TranslationEventSink>(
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

pub(super) fn parse_sse_line(line: &str) -> Result<SseLine, String> {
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

pub(super) fn finish_failure_message(reason: &str) -> Option<&'static str> {
    match reason {
        "length" => Some("服务商达到了输出长度上限，译文未完成。请缩短原文后重试。"),
        "content_filter" => Some("服务商的内容检查中断了翻译。请检查原文后重试。"),
        "tool_calls" => Some("服务商返回了工具调用，未生成完整译文。请切换模型后重试。"),
        "error" | "aborted" | "insufficient_system_resource" => Some(INTERRUPTED_TRANSLATION_ERROR),
        _ => None,
    }
}
