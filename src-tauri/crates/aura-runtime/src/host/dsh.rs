//! The DSH route is fixed at compile time. No endpoint, account or model comes from the pipe.
pub const JSON: &str = include_str!("../../../../../plugins/dsh-aura-translation/adapter.json");
pub const DATA_FOLDER: &str = "aura-translation-dsh";
pub const SECRET_ACCOUNT: &str = "provider:dsh";
pub const PROBE_OK: &str = "账号可使用 DeepSeek Flash，未发送翻译请求。";
pub const ROUTE_ERROR: &str = "插件版仅支持 Harness 账号的 DeepSeek Flash 模型。";
pub const OFFLINE: &str = "请在 DeepSeek Harness 中重新启用 Aura 插件。";

pub fn message(code: &str) -> &'static str {
    match code {
        "account" => "请在 DeepSeek Harness 登录账号，并确认账号服务可用。",
        "model" => "当前 Harness 账号没有可用的 DeepSeek Flash 模型。",
        "timeout" => "Harness 翻译超时，请稍后重试。",
        "response" => "Harness 未返回完整译文，请重试。",
        _ => "Harness 翻译失败，请检查登录状态、账号余额和网络。",
    }
}
