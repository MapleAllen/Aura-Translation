//! An explicit editor for a saved standalone profile. Stored credentials
//! never enter the UI. Only a new key or an explicit removal crosses back.
use super::{controls::*, style::*, *};
use aura_runtime::{
    ConnectionResult,
    config::{ApiKeyStorage, AppConfig, Provider},
    desktop::{self, StdioApproval},
    network::ProxySettings,
    request::RegisteredTranslation,
    secrets,
};
use rune::{Align, Color, El, col, el, row, text_input};

#[cfg(test)]
mod tests;
mod view;
pub(super) use view::{body, confirm};

const PROVIDERS: [&str; 6] = [
    "DeepSeek",
    "OpenRouter",
    "Ollama",
    "OpenAI Compatible",
    "MCP · HTTP",
    "MCP · stdio",
];
const PROXIES: [&str; 3] = ["跟随系统", "不使用代理", "自定义代理"];
const STREAMS: [&str; 3] = ["", "sse", "json"];
const STREAM_LABELS: [&str; 3] = ["自动选择", "流式 (SSE)", "非流式 (JSON)"];
const TIMEOUTS: [u64; 4] = [0, 45, 90, 180];
const INVALID: &str = "请检查服务地址，勿包含密钥、查询或片段";
const CREDENTIAL: &str = "无法访问系统凭据库。请检查权限后重试。";
const REPAIR: &str = "上次密钥保存未完成。请在原服务重新填写或移除密钥并保存。";
const MIGRATE: &str = "保存后，旧版明文密钥将移至 Windows 凭据管理器，并从配置和方案中移除。";
const CHANGED_KEY: &str = "服务或环境变量名已更改，请为新目标配置不同的凭据。";
const MISSING_KEY: &str = "尚未配置 API Key。请为当前服务商保存密钥。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Provider,
    Model,
    Proxy,
    Stream,
    Timeout,
}
impl List {
    pub fn anchor(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Model => "models",
            Self::Proxy => "proxy",
            Self::Stream => "stream",
            Self::Timeout => "timeout",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Provider => "服务商",
            Self::Model => "模型",
            Self::Proxy => "网络代理",
            Self::Stream => "输出方式",
            Self::Timeout => "请求超时",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Save(Next),
    Discover,
    Sample,
}

fn provider(index: usize) -> Provider {
    match index {
        0 => Provider::DeepSeek,
        1 => Provider::OpenRouter,
        2 => Provider::Ollama,
        3 => Provider::Compatible,
        _ => Provider::Mcp,
    }
}
fn safe_model(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.chars().any(char::is_control)
        && !name.contains(['?', '#', '@', '\\'])
        && !name.contains("://")
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Config {
    profile: String,
    repair_key: bool,
    storage: ApiKeyStorage,
    kind: usize,
    address: String,
    args: Vec<String>,
    env: String,
    model: String,
    models: Vec<String>,
    proxy: ProxySettings,
    stream: String,
    timeout: u64,
}
impl Config {
    pub fn read(c: &AppConfig) -> Self {
        let kind = match c.provider {
            Provider::DeepSeek => 0,
            Provider::OpenRouter => 1,
            Provider::Ollama => 2,
            Provider::Compatible => 3,
            Provider::Mcp if c.api_base_url.starts_with("stdio:") => 5,
            Provider::Mcp => 4,
        };
        let syntax = desktop::Preferences {
            local_only: false,
            ..Default::default()
        };
        let address = if desktop::validate(&syntax, &c.provider, &c.api_base_url).is_ok() {
            c.api_base_url
                .strip_prefix("stdio:")
                .unwrap_or(&c.api_base_url)
                .to_owned()
        } else {
            String::new()
        };
        Self {
            profile: c.active_profile_id.clone(),
            repair_key: secrets::credential_warning(c).is_some(),
            storage: c.api_key_storage.clone(),
            stream: c.recipe.stream.clone(),
            timeout: c.recipe.timeout,
            kind,
            address,
            args: if kind == 5 {
                c.recipe.args.clone()
            } else {
                Vec::new()
            },
            env: if kind == 5 {
                c.recipe.env_name.clone()
            } else {
                String::new()
            },
            model: if safe_model(&c.model) {
                c.model.clone()
            } else {
                String::new()
            },
            models: c
                .available_models
                .iter()
                .filter(|s| safe_model(s))
                .take(512)
                .cloned()
                .collect(),
            proxy: if c.desktop.proxy.validate().is_ok() {
                c.desktop.proxy.clone()
            } else {
                ProxySettings::System
            },
        }
    }
    fn same_target(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.address == other.address
            && self.args == other.args
            && self.env == other.env
    }
    pub fn legacy(&self) -> bool {
        self.kind != 2 && self.storage == ApiKeyStorage::LegacyPlaintext
    }
}
pub(super) struct Submission {
    values: Config,
    key: String,
    remove: bool,
    confirmed: bool,
    pub(super) inactive: bool,
    migration_only: bool,
}
impl Submission {
    pub(super) fn profile(&self) -> &str {
        &self.values.profile
    }

    pub(super) fn storage_only(&self) -> bool {
        self.migration_only || self.values.repair_key
    }

    fn needs_confirmation(&self, base: &Config, action: Action) -> bool {
        action == Action::Sample
            || self.values.kind >= 4
            || !base.same_target(&self.values)
            || !self.key.is_empty()
            || self.remove
            || self.values.proxy != base.proxy
            || ((base.legacy() || self.inactive) && matches!(action, Action::Save(_)))
    }

    pub fn prepare(
        self,
        mut old: AppConfig,
        action: Action,
    ) -> Result<(AppConfig, AppConfig), &'static str> {
        if aura_runtime::scope::host_managed()
            || old.active_profile_id != self.values.profile
            || self.values.kind >= PROVIDERS.len()
        {
            return Err(store::CHANGED);
        }
        let base = Config::read(&old);
        if !self.confirmed && self.needs_confirmation(&base, action) {
            return Err("请确认服务地址和授权。");
        }
        let v = self.values;
        let repair = secrets::credential_pending(&old).map_err(|_| CREDENTIAL)?;
        if repair != v.repair_key {
            return Err(store::CHANGED);
        }
        if self.key.chars().any(char::is_control) {
            return Err("API Key 包含无效字符，无法发送。");
        }
        if repair {
            // Repair only the original account. No probe, key hydration, setup
            // completion, proxy edit or MCP approval is part of this consent.
            if !matches!(action, Action::Save(_))
                || !self.confirmed
                || self.migration_only
                || v != base
                || v.address.is_empty()
                || self.remove != self.key.trim().is_empty()
            {
                return Err(REPAIR);
            }
            if v.kind == 5 && !self.remove && v.env.is_empty() {
                return Err("请检查环境变量名和凭据。");
            }
            old.api_key.clear();
            let mut next = old.clone();
            next.api_key = self.key.trim().to_owned();
            return Ok((next, old));
        }
        let same = base.same_target(&v);
        if self.inactive && v.proxy != old.desktop.proxy {
            return Err(store::CHANGED);
        }
        // The migration dialog authorizes storage only. A stale or modified
        // form cannot fall through into setup or MCP command approval.
        if self.migration_only {
            if !matches!(action, Action::Save(_))
                || !self.confirmed
                || !base.legacy()
                || self.remove
                || !self.key.is_empty()
                || v.address.is_empty()
                || v != base
            {
                return Err(store::CHANGED);
            }
            let mut next = old.clone();
            next.api_key_storage = ApiKeyStorage::System;
            return Ok((next, old));
        }
        v.proxy
            .validate()
            .map_err(|_| "请填写有效的 HTTP、HTTPS 或 SOCKS5 地址，不含账号、密码和路径。")?;
        let mut next = old.clone();
        next.provider = provider(v.kind);
        // Unknown values from an older build survive unrelated edits. The
        // form can only introduce modes and timeouts supported by the runtime.
        if v.stream != base.stream && (v.kind >= 4 || !STREAMS.contains(&v.stream.as_str()))
            || v.timeout != base.timeout && !TIMEOUTS.contains(&v.timeout)
        {
            return Err(store::CHANGED);
        }
        next.recipe.stream = v.stream;
        next.recipe.timeout = v.timeout;
        let stdio = v.kind == 5;
        if !stdio && v.address.starts_with("stdio:") || v.address.chars().any(char::is_control) {
            return Err(INVALID);
        }
        next.api_base_url = if stdio {
            format!("stdio:{}", v.address.trim())
        } else {
            next.provider.canonical_base_url(&v.address).into()
        };
        desktop::validate(
            &desktop::Preferences {
                local_only: false,
                ..Default::default()
            },
            &next.provider,
            &next.api_base_url,
        )
        .map_err(|_| INVALID)?;
        desktop::validate(&next.desktop, &next.provider, &next.api_base_url)
            .map_err(|_| "仅在本机翻译已阻止此服务")?;
        next.model = v.model.trim().into();
        if action != Action::Discover && !safe_model(&next.model) {
            return Err(if v.kind >= 4 {
                "请选择翻译工具。"
            } else {
                "请填写模型 ID。"
            });
        }
        desktop::validate_model(&next.desktop, &next.model)
            .map_err(|_| "仅在本机翻译已阻止云端模型")?;
        next.desktop.proxy = v.proxy;
        next.available_models = v.models;
        if !same {
            next.recipe.preset.clear();
        }
        next.recipe.args.clear();
        next.recipe.env_name.clear();
        next.recipe.approved.clear();
        next.recipe.stdio_approval = None;
        if stdio {
            if v.env.starts_with(|ch: char| ch.is_ascii_digit())
                || !v.env.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err("环境变量名无效");
            }
            if v.args.iter().any(|arg| arg.contains('\0')) || v.args.join("\n").len() > 32000 {
                return Err("请检查 MCP 启动参数。");
            }
            next.recipe.args = v.args;
            next.recipe.env_name = v.env;
        }
        secrets::hydrate_api_key(&mut old).map_err(|_| CREDENTIAL)?;
        // Preserve the user's explicit fallback for an unrelated edit. New or
        // replaced keys always go through the system credential transaction.
        let retain_key = self.key.trim().is_empty() && same && !self.remove;
        next.api_key_storage =
            if retain_key && old.api_key_storage == ApiKeyStorage::PlaintextFallback {
                ApiKeyStorage::PlaintextFallback
            } else {
                ApiKeyStorage::System
            };
        next.api_key = if !next.provider.supports_key() || self.remove {
            String::new()
        } else if retain_key {
            old.api_key.clone()
        } else {
            self.key.trim().to_owned()
        };
        if !same && !next.api_key.is_empty() && next.api_key == old.api_key {
            return Err(CHANGED_KEY);
        }
        if next.provider.requires_api_key() && next.api_key.is_empty() && !self.remove {
            return Err(MISSING_KEY);
        }
        if next.provider == Provider::Mcp {
            next.recipe.approved.clone_from(&next.api_base_url);
            if stdio {
                if !next.api_key.is_empty() && next.recipe.env_name.is_empty() {
                    return Err("请检查环境变量名和凭据。");
                }
                next.recipe.stdio_approval = Some(StdioApproval::confirmed(&next));
            }
        }
        secrets::check_destination(&next, &old).map_err(|_| CHANGED_KEY)?;
        desktop::validate_service(&next).map_err(|_| "请确认服务地址和授权。")?;
        Ok((next, old))
    }
}

pub(super) struct Form {
    base: Config,
    inactive: bool,
    kind: usize,
    address: TextEdit,
    args: TextEdit,
    env: TextEdit,
    key: TextEdit,
    remove: bool,
    model: TextEdit,
    models: Vec<String>,
    proxy: usize,
    url: TextEdit,
    stream: String,
    timeout: u64,
    pub(super) pending: Option<RegisteredTranslation>,
    sample: Option<String>,
}
impl Form {
    fn new(base: Config, inactive: bool) -> Self {
        let (proxy, url) = match &base.proxy {
            ProxySettings::System => (0, ""),
            ProxySettings::Direct => (1, ""),
            ProxySettings::Custom { url } => (2, url.as_str()),
        };
        Self {
            inactive,
            stream: base.stream.clone(),
            timeout: base.timeout,
            kind: base.kind,
            address: TextEdit::new(&base.address),
            args: TextEdit::new(base.args.join("\n")),
            env: TextEdit::new(&base.env),
            model: TextEdit::new(&base.model),
            models: base.models.clone(),
            proxy,
            url: TextEdit::new(url),
            key: TextEdit::default().secure(),
            remove: false,
            pending: None,
            sample: None,
            base,
        }
    }
    fn same_target(&self) -> bool {
        self.kind == self.base.kind
            && self.address.text.trim() == self.base.address
            && self.args.text == self.base.args.join("\n")
            && self.env.text.trim() == self.base.env
    }
    fn proxy_settings(&self) -> ProxySettings {
        match self.proxy {
            1 => ProxySettings::Direct,
            2 => ProxySettings::Custom {
                url: self.url.text.trim().into(),
            },
            _ => ProxySettings::System,
        }
    }
    fn arguments(&self) -> Vec<String> {
        // Legacy profiles may contain an empty argument or a newline inside
        // an argument. Confirm exactly the boundaries that will be executed.
        if self.args.text == self.base.args.join("\n") {
            self.base.args.clone()
        } else {
            self.args.text.lines().map(str::to_owned).collect()
        }
    }
    fn values(&self) -> Config {
        if self.base.repair_key {
            return self.base.clone();
        }
        Config {
            profile: self.base.profile.clone(),
            repair_key: self.base.repair_key,
            storage: self.base.storage.clone(),
            kind: self.kind,
            address: self.address.text.trim().into(),
            args: self.arguments(),
            env: self.env.text.trim().into(),
            model: self.model.text.trim().into(),
            models: self.models.clone(),
            proxy: self.proxy_settings(),
            stream: self.stream.clone(),
            timeout: self.timeout,
        }
    }
    pub fn dirty(&self) -> bool {
        if self.base.repair_key {
            return self.remove || !self.key.text.is_empty();
        }
        self.remove
            || !self.key.text.is_empty()
            || !self.same_target()
            || self.model.text.trim() != self.base.model
            || self.proxy_settings() != self.base.proxy
            || self.stream != self.base.stream
            || self.timeout != self.base.timeout
    }
    fn migrates_key(&self) -> bool {
        self.base.legacy() && self.same_target() && self.key.text.trim().is_empty() && !self.remove
    }
    fn migration_only(&self) -> bool {
        self.migrates_key() && self.key.text.is_empty() && self.values() == self.base
    }
    pub fn composing(&self) -> bool {
        [&self.address, &self.model, &self.args, &self.env, &self.url]
            .iter()
            .any(|v| v.is_composing())
    }
    pub fn selected(&self, list: List) -> Option<usize> {
        match list {
            List::Provider => Some(self.kind),
            List::Model => self.models.iter().position(|m| m == &self.model.text),
            List::Proxy => Some(self.proxy),
            List::Stream => STREAMS.iter().position(|mode| *mode == self.stream),
            List::Timeout => TIMEOUTS.iter().position(|&timeout| timeout == self.timeout),
        }
    }
    pub fn options(&self, s: &Center, list: List) -> Vec<String> {
        match list {
            List::Provider => PROVIDERS.map(String::from).to_vec(),
            List::Model => self.models.clone(),
            List::Proxy => PROXIES.map(|p| s.tr(p).into()).to_vec(),
            List::Stream => STREAM_LABELS.map(|label| s.tr(label).into()).to_vec(),
            List::Timeout => TIMEOUTS
                .map(|n| {
                    if n == 0 {
                        s.tr("默认").to_owned()
                    } else {
                        format!("{n}{}", s.tr("秒"))
                    }
                })
                .to_vec(),
        }
    }
    fn change_target(&mut self) {
        self.key = TextEdit::default().secure();
        self.remove = false;
        self.models.clear();
        self.sample = None;
    }
    pub fn choose(&mut self, list: List, index: usize) {
        if self.selected(list) == Some(index) {
            return;
        }
        self.sample = None;
        match list {
            List::Provider if index < PROVIDERS.len() => {
                self.change_target();
                self.kind = index;
                if index >= 4 {
                    self.stream.clone_from(&self.base.stream);
                }
                let p = provider(index);
                self.address = TextEdit::new(if index == 5 { "" } else { p.default_base_url() });
                self.models = p.default_models();
                self.model = TextEdit::new(self.models.first().map_or("", String::as_str));
                self.args = TextEdit::default();
                self.env = TextEdit::default();
            }
            List::Model if index < self.models.len() => {
                self.model = TextEdit::new(&self.models[index])
            }
            List::Proxy if !self.inactive && index < PROXIES.len() => self.proxy = index,
            List::Stream if self.kind < 4 && index < STREAMS.len() => {
                self.stream = STREAMS[index].into()
            }
            List::Timeout if index < TIMEOUTS.len() => self.timeout = TIMEOUTS[index],
            _ => {}
        }
    }
}
impl Center {
    fn service_entry(&self) -> &store::Entry {
        &self.entries[if self.page == Page::Profiles {
            self.browsing
        } else {
            self.state.active
        }]
    }

    pub(super) fn open_connection(&mut self, tx: &mut Tx) {
        if !self.managed
            || self.settings.host
            || !matches!(self.page, Page::Overview | Page::Profiles)
            || self.connection.is_some()
            || self.dirty()
            || self.composing()
            || self.layer.is_some()
            || self.saving.is_some()
        {
            return;
        }
        let entry = self.service_entry();
        if let Some(base) = entry.connection.clone() {
            self.show_service(base, false, tx);
        } else if let Source::Live(send) = &self.source {
            // Fetch an inactive profile only when requested. Listing profiles
            // never reads every credential marker or exposes all MCP arguments.
            if send
                .send(Message::inspect_service(entry.id.clone()))
                .is_ok()
            {
                self.saving = Some(Next::InspectService(self.browsing));
            } else {
                self.notice = Some((store::FAILED, true));
            }
        }
    }
    pub(super) fn inspected_service(&mut self, result: Result<Config, &'static str>, tx: &mut Tx) {
        if self.saving != Some(Next::InspectService(self.browsing)) {
            return;
        }
        self.saving = None;
        if self.page != Page::Profiles {
            return;
        }
        match result {
            Ok(base)
                if self.service_entry().id == base.profile
                    && self.browsing != self.state.active
                    && !self.dirty() =>
            {
                self.show_service(base, true, tx);
            }
            Ok(_) => self.notice = Some((store::CHANGED, true)),
            Err(message) => self.notice = Some((message, true)),
        }
    }
    fn show_service(&mut self, base: Config, inactive: bool, tx: &mut Tx) {
        let focus = if base.repair_key {
            "api-key"
        } else {
            "provider"
        };
        self.connection = Some(Box::new(Form::new(base, inactive)));
        self.notice = None;
        tx.focus(focus, tx.focus_visible());
        tx.instant();
    }
    pub(super) fn connection_action(&mut self, action: Action, tx: &mut Tx) {
        if self.composing() || self.saving.is_some() {
            return;
        }
        let Some(f) = &self.connection else {
            return;
        };
        if f.pending.is_some() {
            return;
        }
        let confirmed = self.layer == Some(Layer::Dialog(Dialog::Connection(action)));
        let submission = Submission {
            values: f.values(),
            key: f.key.text.clone(),
            remove: f.remove,
            confirmed,
            inactive: f.inactive,
            migration_only: matches!(action, Action::Save(_)) && f.migration_only(),
        };
        if !confirmed && submission.needs_confirmation(&f.base, action) {
            return self.dialog(Dialog::Connection(action), tx);
        }
        self.layer = None;
        self.notice = None;
        if let Action::Save(next) = action {
            return self.submit(store::Change::Connection(Box::new(submission)), next, tx);
        }
        let Source::Live(send) = &self.source else {
            return;
        };
        self.request += 1;
        let Ok((guard, signal)) = self.registry.register(self.request) else {
            return;
        };
        if send
            .send(Message::check(
                submission,
                action == Action::Sample,
                signal,
                self.request,
            ))
            .is_err()
        {
            self.notice = Some((store::FAILED, true));
            return;
        }
        let f = self.connection.as_mut().unwrap();
        f.pending = Some(guard);
        f.sample = None;
        tx.focus("cancel-check", false);
    }
    pub(super) fn checked(&mut self, id: u64, result: Result<ConnectionResult, &'static str>) {
        let Some(f) = &mut self.connection else {
            return;
        };
        if f.pending.take_if(|r| r.request_id == id).is_none() {
            return;
        }
        self.notice = Some(match result {
            Ok(ConnectionResult::Models(list)) => {
                f.models = list
                    .into_iter()
                    .filter(|s| safe_model(s))
                    .take(512)
                    .collect();
                if f.model.text.is_empty()
                    && let Some(first) = f.models.first()
                {
                    f.model = TextEdit::new(first);
                }
                if f.models.is_empty() {
                    ("获取模型失败，可手动填写。", true)
                } else {
                    ("连接成功，请选择模型或工具。", false)
                }
            }
            Ok(ConnectionResult::Sample(text)) => {
                f.sample = Some(text.chars().take(512).collect());
                ("试译成功。", false)
            }
            Err(message) => (message, true),
        });
    }
}
