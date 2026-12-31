//! Shared presentation rules. Only UI labels and known system wrappers go
//! through this catalog. Inserted values are never interpreted as templates.
use std::collections::HashMap;

pub const ENGLISH: &str = include_str!("../../../../ui/lib/locales/en.json");

pub struct Catalog(HashMap<String, String>);

impl Catalog {
    pub fn load(extra: Option<&str>) -> Self {
        let mut entries: HashMap<String, String> =
            serde_json::from_str(ENGLISH).unwrap_or_default();
        if let Some(extra) = extra {
            let extra: HashMap<String, String> = serde_json::from_str(extra).unwrap_or_default();
            entries.extend(extra);
        }
        Self(entries)
    }

    pub fn text<'a>(&'a self, language: &str, label: &'a str) -> &'a str {
        if language == "en" {
            self.0.get(label).map(String::as_str).unwrap_or(label)
        } else {
            label
        }
    }

    pub fn tr(&self, language: &str, label: &str, values: &[&str]) -> String {
        let mut rest = self.text(language, label);
        if values.is_empty() {
            return rest.to_owned();
        }
        let mut result = String::with_capacity(rest.len());
        while let Some((before, tail)) = rest.split_once('{') {
            result.push_str(before);
            let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
            let arg = tail[..digits]
                .parse::<usize>()
                .ok()
                .and_then(|idx| values.get(idx));
            if let (Some(arg), Some(after)) = (arg, tail[digits..].strip_prefix('}')) {
                result.push_str(arg);
                rest = after;
            } else {
                result.push('{');
                rest = tail;
            }
        }
        result.push_str(rest);
        result
    }

    pub fn system_message(&self, language: &str, body: &str) -> String {
        if language != "en" || self.0.contains_key(body) {
            return self.tr(language, body, &[]);
        }
        let label = |s: &str| self.tr(language, s, &[]);
        let single_line =
            |s: &str| !s.is_empty() && !s.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
        if let Some((service, model)) = body
            .strip_suffix('。')
            .and_then(|s| s.split_once(" 的服务商测试成功，使用模型 "))
        {
            if matches!(
                service,
                "DeepSeek" | "OpenRouter" | "Ollama" | "MCP" | "兼容服务"
            ) && single_line(model)
            {
                return self.tr(
                    language,
                    "{0} 的服务商测试成功，使用模型 {1}。",
                    &[self.text(language, service), model],
                );
            }
        }
        for (prefix, template) in [
            (
                "服务商暂时无法处理请求（HTTP ",
                "服务商暂时无法处理请求（HTTP {0}）。请稍后重试。",
            ),
            (
                "服务商拒绝了请求（HTTP ",
                "服务商拒绝了请求（HTTP {0}）。请检查服务设置后重试。",
            ),
        ] {
            if let Some((code, _)) = body.strip_prefix(prefix).and_then(|s| s.split_once("）。"))
            {
                if code.len() == 3 && code.bytes().all(|c| c.is_ascii_digit()) {
                    return self.tr(language, template, &[code]);
                }
            }
        }
        if let Some((kind, detail)) = body.split_once(" · ") {
            if matches!(
                kind,
                "MCP 握手失败" | "MCP 工具发现失败" | "MCP 工具调用失败"
            ) && single_line(detail)
            {
                return format!("{} · {}", label(kind), label(detail));
            }
        }
        for suffix in ["可打开翻译窗口手动输入。", "请先配置翻译服务。"] {
            if let Some(reason) = body.strip_suffix(suffix) {
                return format!("{} {}", label(reason), label(suffix));
            }
        }
        body.into()
    }
}

use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog::load(None))
}
pub fn text<'a>(language: &str, label: &'a str) -> &'a str {
    if language != "en" {
        return label;
    }
    catalog().text(language, label)
}

pub fn message(language: &str, body: &str) -> String {
    let localize = |s: &str| text(language, s).to_string();
    if language != "en" {
        return body.into();
    }
    if let Some(reason) = body.strip_prefix("请修改翻译方案。") {
        return format!("{} {}", localize("请修改翻译方案。"), localize(reason));
    }
    if let Some(n) = body
        .strip_prefix("Aura 正在后台重试上一次请求（第 ")
        .and_then(|s| s.strip_suffix(" 次）。"))
        .and_then(|s| s.parse::<u8>().ok())
    {
        return format!("Retrying the last request in the background (attempt {n}).");
    }
    catalog().system_message(language, body)
}
