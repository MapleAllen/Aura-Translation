use super::*;
use std::collections::BTreeMap;
#[cfg(windows)]
pub(crate) mod windows_apps;
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rule {
    pub enabled: Option<bool>,
    pub trigger: String,
    pub profile: String,
    pub name: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Preferences {
    pub version: u8,
    pub language: String,
    pub mode: String,
    pub selection: String,
    pub modifier: String,
    pub delay: u64,
    pub font: u8,
    pub opacity: u8,
    pub face: String,
    pub dictionary: bool,
    pub local_only: bool,
    pub proxy: crate::network::ProxySettings,
    pub history: String,
    pub days: u64,
    pub keep: usize,
    pub limit: usize,
    pub default_on: bool,
    pub rules: BTreeMap<String, Rule>,
    pub theme: String,
    pub reduced: bool,
    pub hide_on_close: bool,
    pub check_updates: bool,
    pub paused_until: u64,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            language: "zh-CN".into(),
            mode: "aura".into(),
            selection: "off".into(),
            modifier: "Alt".into(),
            delay: 300,
            font: 17,
            opacity: 96,
            face: "system".into(),
            dictionary: false,
            local_only: false,
            proxy: Default::default(),
            history: "manual".into(),
            days: 0,
            keep: 50,
            limit: 2000,
            default_on: true,
            rules: Default::default(),
            theme: "system".into(),
            reduced: false,
            hide_on_close: true,
            check_updates: false,
            paused_until: 0,
        }
    }
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Preferences {
    pub fn legacy(copy: bool) -> Self {
        Self {
            mode: if copy { "aura" } else { "normal" }.into(),
            history: "all".into(),
            ..Self::default()
        }
    }
    pub fn paused(&self) -> bool {
        self.paused_until > now()
    }
    pub fn allows(&self, id: &str) -> bool {
        !self.paused() && self.app_enabled(id)
    }
    pub fn rule_id<'a>(&self, id: &'a str) -> std::borrow::Cow<'a, str> {
        #[cfg(windows)]
        return windows_apps::rule_id(&self.rules, id);
        #[cfg(not(windows))]
        std::borrow::Cow::Borrowed(id)
    }
    pub fn rule(&self, id: &str) -> Option<&Rule> {
        self.rules.get(self.rule_id(id).as_ref())
    }
    pub fn app_enabled(&self, id: &str) -> bool {
        !id.is_empty()
            && id != "self"
            && self
                .rule(id)
                .and_then(|r| r.enabled)
                .unwrap_or(self.default_on)
    }
    pub fn trigger(&self, id: &str) -> &str {
        // An application may refine an explicitly enabled selection trigger. A missing,
        // disabled or unrecognised global setting never grants permission to read.
        let enabled = |trigger: &str| matches!(trigger, "instant" | "icon" | "modifier");
        if !enabled(&self.selection) || !self.allows(id) {
            return "off";
        }
        match self.rule(id).map(|r| r.trigger.as_str()) {
            None | Some("") => &self.selection,
            Some(trigger) if enabled(trigger) => trigger,
            _ => "off",
        }
    }
    pub fn records(&self, automatic: bool) -> bool {
        self.history == "all" || (!automatic && self.history == "manual")
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Recipe {
    pub preset: String,
    pub prompt: String,
    pub terms: String,
    pub second: String,
    pub stream: String,
    pub timeout: u64,
    pub args: Vec<String>,
    pub env_name: String,
    pub approved: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdio_approval: Option<StdioApproval>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct StdioApproval {
    command: String,
    args: Vec<String>,
    env_name: String,
    use_api_key: bool,
}

impl StdioApproval {
    pub fn matches(&self, config: &AppConfig) -> bool {
        let has_key = !config.api_key.trim().is_empty();
        self.command == config.api_base_url
            && self.args == config.recipe.args
            && self.env_name == config.recipe.env_name
            && self.use_api_key == has_key
    }
}

pub fn local(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        Some(url::Host::Domain("localhost")) => true,
        _ => false,
    }
}
pub fn validate(prefs: &Preferences, provider: &Provider, base: &str) -> Result<(), String> {
    #[cfg(feature = "dsh-companion")]
    if crate::dsh::attached() || provider == &Provider::Dsh {
        if prefs.local_only {
            return Err("仅在本机翻译已阻止此服务".into());
        }
        return if crate::dsh::attached()
            && provider == &Provider::Dsh
            && base == crate::dsh::ENDPOINT
        {
            Ok(())
        } else {
            Err("插件版仅支持 Harness 账号的 DeepSeek Flash 模型。".into())
        };
    }
    if provider == &Provider::Mcp && base.starts_with("stdio:") {
        if prefs.local_only {
            return Err("仅在本机翻译已阻止未经核实的工具".into());
        }
        if base[6..].trim().is_empty() || base.chars().any(char::is_control) {
            return Err("请填写 MCP 启动命令".into());
        }
        return Ok(());
    }
    let url = url::Url::parse(base).map_err(|_| "服务地址无效")?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || url.password().is_some()
        || !url.username().is_empty()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("请检查服务地址，勿包含密钥、查询或片段".into());
    }
    if prefs.local_only
        && (!local(&url) || !matches!(provider, Provider::Compatible | Provider::Ollama))
    {
        return Err("仅在本机翻译已阻止此服务".into());
    }
    Ok(())
}
pub fn timeout(r: &Recipe) -> u64 {
    match r.timeout {
        45 | 90 | 180 => r.timeout,
        _ => 45,
    }
}
pub fn choose_language<'a>(text: &str, target: &'a str, recipe: &'a Recipe) -> &'a str {
    if recipe.second.is_empty() {
        return target;
    }
    let mut count = [0usize; 6];
    for c in text.chars() {
        match c as u32 {
            0x3400..=0x9fff | 0x20000..=0x2ffff => count[0] += 1,
            0x3041..=0x30fa => count[1] += 1,
            0xac00..=0xd7af => count[2] += 1,
            0x400..=0x4ff => count[3] += 1,
            0x600..=0x6ff if c.is_alphabetic() => count[4] += 1,
            _ if c.is_ascii_alphabetic() => count[5] += 1,
            _ => {}
        }
    }
    // Kana disambiguate Japanese sentences containing kanji. A single
    // foreign word should not outweigh a longer passage in another script.
    if count[1] > 0 && count[1] * 6 >= count[0] {
        count[1] += count[0];
        count[0] = 0;
    }
    count[0] *= 2;
    let mut lang = "";
    if let Some((i, n)) = count.iter().enumerate().max_by_key(|(_, n)| *n) {
        if *n > 0 && count.iter().filter(|v| *v == n).count() == 1 {
            lang = [
                "Chinese", "Japanese", "Korean", "Russian", "Arabic", "English",
            ][i];
        }
    }
    if lang == "English" {
        let lower = text.to_lowercase();
        let words: Vec<_> = lower.split(|c: char| !c.is_alphabetic()).collect();
        for (name, markers) in [
            (
                "French",
                ["bonjour", "merci", "vous", "avec", "une", "est", "dans"],
            ),
            (
                "Spanish",
                ["hola", "gracias", "usted", "buenos", "días", "una", "que"],
            ),
            (
                "German",
                ["hallo", "danke", "guten", "der", "das", "ist", "und"],
            ),
            (
                "Portuguese",
                ["olá", "obrigado", "obrigada", "não", "uma", "você", "são"],
            ),
        ] {
            if words.iter().any(|word| markers.contains(word)) {
                lang = name;
                break;
            }
        }
    }
    if lang == target {
        &recipe.second
    } else {
        target
    }
}

pub fn validate_language_pair(source: &str, target: &str) -> Result<(), String> {
    if source.trim().eq_ignore_ascii_case(target.trim()) {
        return Err("原文语言和首选语言必须不同。".into());
    }
    Ok(())
}

pub fn validate_profile_languages(config: &AppConfig) -> Result<(), String> {
    validate_language_pair(&config.source_lang, &config.target_lang)?;
    if !config.recipe.second.is_empty() {
        validate_language_pair(&config.recipe.second, &config.target_lang)
            .map_err(|_| "第二语言和首选语言必须不同。".to_owned())?;
    }
    Ok(())
}

pub fn validate_model(prefs: &Preferences, model: &str) -> Result<(), String> {
    let name = model.trim().to_ascii_lowercase();
    if prefs.local_only && (name.ends_with(":cloud") || name.ends_with("-cloud")) {
        return Err("仅在本机翻译已阻止云端模型".into());
    }
    Ok(())
}

pub fn validate_service(config: &AppConfig) -> Result<(), String> {
    validate(&config.desktop, &config.provider, &config.api_base_url)?;
    #[cfg(feature = "dsh-companion")]
    if config.provider == Provider::Dsh {
        return crate::dsh::validate(config);
    }
    if config.provider == Provider::Mcp
        && (config.recipe.approved != config.api_base_url
            || config
                .recipe
                .stdio_approval
                .as_ref()
                .is_some_and(|approval| !approval.matches(config)))
    {
        return Err("请在翻译服务中确认 MCP 服务器".into());
    }
    if config.api_key.is_empty() {
        if let Some(warning) = crate::secrets::credential_warning(config) {
            return Err(warning.into());
        }
    }
    Ok(())
}

pub fn validate_terms(recipe: &Recipe) -> Result<(), String> {
    let mut terms = BTreeMap::new();
    for line in recipe.terms.lines() {
        if let Some((key, value)) = line.split_once('=').or_else(|| line.split_once('→')) {
            let key = key.trim().to_lowercase();
            let value = value.trim();
            if key.is_empty()
                || value.is_empty()
                || terms.insert(key, value).is_some_and(|old| old != value)
            {
                return Err("请检查术语库中的空白项或冲突译法".into());
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn discover_models(app: AppHandle, config: AppConfig) -> Result<Vec<String>, String> {
    discover(config, &current_config(&app)).await
}

pub(crate) async fn discover(
    mut config: AppConfig,
    saved: &AppConfig,
) -> Result<Vec<String>, String> {
    config.desktop.local_only |= saved.desktop.local_only;
    crate::secrets::check_destination(&config, saved)?;
    validate_service(&config)?;
    #[cfg(feature = "dsh-companion")]
    if config.provider == Provider::Dsh {
        crate::dsh::probe().await?;
        return Ok(config.provider.default_models());
    }
    config.desktop.proxy.clone_from(&saved.desktop.proxy);
    let client = crate::network::Clients::default().for_service(&config)?;
    if config.provider == Provider::Mcp {
        return crate::mcp::discover(&client, &config).await;
    }
    let base = config.provider.canonical_base_url(&config.api_base_url);
    let mut req = client.get(format!("{base}/models"));
    if config.provider.supports_key() && !config.api_key.trim().is_empty() {
        req = req.bearer_auth(config.api_key.trim())
    }
    let mut response = req
        .send()
        .await
        .map_err(|e| crate::translate::describe_transport_error(&e, Some(&config)))?;
    if !response.status().is_success() {
        return Err(crate::readiness::provider_http_error_message(
            response.status(),
        ));
    }
    let mut bytes = Vec::new();
    while let Some(part) = response
        .chunk()
        .await
        .inspect_err(|e| crate::diagnostics::service_failure(e, None))
        .map_err(|_| "模型列表读取中断")?
    {
        if bytes.len() + part.len() > 2 * 1024 * 1024 {
            return Err("模型列表超限".into());
        }
        bytes.extend_from_slice(&part);
    }
    let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| "无法解析模型列表")?;
    let mut seen = std::collections::HashSet::new();
    let models: Vec<_> = json["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::trim))
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .map(str::to_owned)
        .collect();
    if models.is_empty() {
        return Err("未发现模型，可手动填写".into());
    }
    Ok(models)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_masks_access_without_changing_an_application_override() {
        let mut p = Preferences {
            paused_until: u64::MAX,
            ..Default::default()
        };
        assert!(p.app_enabled("editor"));
        assert!(!p.allows("editor"));
        assert!(!p.app_enabled(""));
        p.rules.insert(
            "reader".into(),
            Rule {
                enabled: Some(false),
                ..Default::default()
            },
        );
        p.paused_until = 0;
        assert!(!p.allows("reader"));
        assert!(p.allows("editor"));
    }
    #[test]
    fn overrides_can_only_refine_an_authorized_selection() {
        let mut prefs = Preferences::default();
        prefs.rules.insert(
            "reader".into(),
            Rule {
                enabled: Some(true),
                trigger: "instant".into(),
                ..Default::default()
            },
        );
        for selection in ["off", "", "unknown"] {
            prefs.selection = selection.into();
            assert_eq!(prefs.trigger("reader"), "off");
        }

        prefs.selection = "icon".into();
        assert_eq!(prefs.trigger("reader"), "instant");
        assert_eq!(prefs.trigger("other"), "icon");
        assert_eq!(prefs.trigger("self"), "off");
        prefs.default_on = false;
        assert_eq!(prefs.trigger("other"), "off");
        for (rule, expected) in [
            ("", "icon"),
            ("modifier", "modifier"),
            ("off", "off"),
            ("unknown", "off"),
        ] {
            prefs.rules.get_mut("reader").unwrap().trigger = rule.into();
            assert_eq!(prefs.trigger("reader"), expected);
        }
        prefs.rules.get_mut("reader").unwrap().trigger = "instant".into();
        prefs.paused_until = u64::MAX;
        assert_eq!(prefs.trigger("reader"), "off");
        prefs.paused_until = 0;
        assert_eq!(prefs.trigger("reader"), "instant");
        prefs.rules.get_mut("reader").unwrap().enabled = Some(false);
        assert_eq!(prefs.trigger("reader"), "off");
    }

    #[test]
    fn migration_and_bindings() {
        let c: AppConfig =
            serde_json::from_str(r#"{"aura_mode_enabled":true,"hotkey":"Alt+Q"}"#).unwrap();
        assert_eq!(c.desktop.selection, "off");
        assert_eq!(c.hotkey, "Alt+Q");
        assert!(c.desktop.records(true));
        let c: AppConfig =
            serde_json::from_str(&serde_json::to_string(&AppConfig::default()).unwrap()).unwrap();
        assert!(c.hotkey.is_empty());
        assert!(!c.desktop.records(true));
        assert!(c.desktop.records(false))
    }
    #[test]
    fn destination_policy() {
        let p = Preferences {
            local_only: true,
            ..Default::default()
        };
        for b in [
            "http://localhost.example/v1",
            "http://localhost@remote.test",
            "https://example.org",
            "http://[::2]",
            "file:///etc",
        ] {
            assert!(validate(&p, &Provider::Compatible, b).is_err())
        }
        for b in [
            "http://127.0.0.1:1234/v1",
            "http://localhost",
            "http://[::1]",
        ] {
            assert!(validate(&p, &Provider::Compatible, b).is_ok())
        }
        assert!(validate(&p, &Provider::Mcp, "http://localhost").is_err());
    }
    #[test]
    fn local_policy_blocks_cloud_routes() {
        let prefs = Preferences {
            local_only: true,
            ..Default::default()
        };
        assert!(validate_model(&prefs, "sample:cloud").is_err());
        assert!(validate_model(&prefs, "sample:1b-cloud").is_err());
        assert!(validate(&prefs, &Provider::DeepSeek, "http://localhost").is_err());
        assert!(validate(&prefs, &Provider::Mcp, "stdio:node").is_err());
        assert!(validate(&Preferences::default(), &Provider::Mcp, "stdio:node").is_ok());
    }

    #[test]
    fn language() {
        let r = Recipe {
            second: "English".into(),
            ..Default::default()
        };
        assert_eq!(choose_language("你好", "Chinese", &r), "English");
        assert_eq!(choose_language("早安", "Chinese", &r), "English");
        assert_eq!(choose_language("Good morning", "Chinese", &r), "Chinese");
        assert_eq!(choose_language("Bonjour", "Chinese", &r), "Chinese");
        assert_eq!(choose_language("今日は", "Chinese", &r), "Chinese");
    }

    #[test]
    fn mixed_language_and_term_conflicts() {
        let mut r = Recipe {
            second: "English".into(),
            ..Default::default()
        };
        assert_eq!(
            choose_language("这是一段有 API 的中文", "Chinese", &r),
            "English"
        );
        assert_eq!(choose_language("Hello 你", "Chinese", &r), "Chinese");
        r.second = "Chinese".into();
        assert_eq!(
            choose_language("Bonjour le monde", "English", &r),
            "English"
        );
        assert_eq!(choose_language("こんにちは", "English", &r), "English");
        assert_eq!(choose_language("hello", "English", &r), "Chinese");
        r.terms = "Tool = 工具\ntool → 器件".into();
        assert!(validate_terms(&r).is_err());
    }
    #[tokio::test]
    async fn discovery_bounds_models_and_does_not_follow_redirects() {
        use wiremock::{
            matchers::{header, method, path},
            Mock, MockServer, ResponseTemplate,
        };
        let server = MockServer::start().await;
        let mut c = AppConfig {
            provider: Provider::Compatible,
            api_base_url: format!("{}/v1/chat/completions", server.uri()),
            api_key: "synthetic".into(),
            ..Default::default()
        };
        c.desktop.local_only = true;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer synthetic"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"data":[{"id":"a"},{"id":"a"},{"id":" "},{"id":"b"}]}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(discover(c.clone(), &c).await.unwrap(), ["a", "b"]);
        c.api_base_url = server.uri();
        Mock::given(path("/models"))
            .respond_with(ResponseTemplate::new(307).insert_header("location", "/v1/models"))
            .expect(1)
            .mount(&server)
            .await;
        assert!(discover(c.clone(), &c).await.is_err());
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}
