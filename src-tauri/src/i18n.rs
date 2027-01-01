//! Native UI and WebViews share one message catalog. Serialization, routing
//! decisions, prompts, model IDs and user-supplied labels are never localized.
use aura_runtime::i18n::Catalog;
use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        #[cfg(feature = "guest-trial")]
        let extra = Some(include_str!("../../ui/lib/locales/guest.en.json"));
        #[cfg(not(feature = "guest-trial"))]
        let extra = None;
        Catalog::load(extra)
    })
}

pub(crate) fn text<'a>(language: &str, label: &'a str) -> &'a str {
    if language != "en" {
        return label;
    }
    catalog().text(language, label)
}

pub(crate) fn message(language: &str, body: &str) -> String {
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

#[test]
fn native_messages_only_translate_known_labels() {
    let notice = "当前窗口以管理员权限运行，Aura 无法直接读取选区。可打开翻译窗口手动输入。";
    assert!(message("en", notice).contains("administrator"));
    assert!(message("en", notice).ends_with("translation window."));
    assert_eq!(message("zh-CN", notice), notice);
    assert_eq!(text("unknown", "设置"), "设置");
    assert_eq!(text("en", "非界面文字"), "非界面文字");
}
