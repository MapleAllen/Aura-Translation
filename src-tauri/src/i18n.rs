//! Native UI and WebViews share one message catalog. Serialization, routing
//! decisions, prompts, model IDs and user-supplied labels are never localized.
use std::collections::HashMap;
use std::sync::OnceLock;

pub(crate) fn text<'a>(language: &str, label: &'a str) -> &'a str {
    static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
    if language != "en" {
        return label;
    }
    let catalog = ENGLISH.get_or_init(|| {
        let catalog =
            serde_json::from_str(include_str!("../../ui/lib/locales/en.json")).unwrap_or_default();
        #[cfg(feature = "guest-trial")]
        let catalog = {
            let mut catalog: HashMap<String, String> = catalog;
            let guest: HashMap<String, String> =
                serde_json::from_str(include_str!("../../ui/lib/locales/guest.en.json"))
                    .unwrap_or_default();
            catalog.extend(guest);
            catalog
        };
        catalog
    });
    catalog.get(label).map(String::as_str).unwrap_or(label)
}

pub(crate) fn message(language: &str, body: &str) -> String {
    let localize = |s: &str| text(language, s).to_string();
    if language != "en" {
        return body.into();
    }
    for suffix in ["可打开翻译窗口手动输入。", "请先配置翻译服务。"] {
        if let Some(reason) = body.strip_suffix(suffix).filter(|s| !s.is_empty()) {
            return format!("{} {}", localize(reason), localize(suffix));
        }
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
    localize(body)
}

#[test]
fn native_messages_only_translate_known_labels() {
    let notice = "当前窗口以管理员权限运行，Aura 无法直接读取选区。可打开翻译窗口手动输入。";
    assert!(message("en", notice).contains("administrator"));
    assert!(message("en", notice).ends_with("translation window."));
    assert_eq!(message("zh-CN", notice), notice);
    assert_eq!(text("unknown", "设置"), "设置");
    assert_eq!(text("en", "非界面文字"), "非界面文字");
}
