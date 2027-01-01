//! An explicit editor for the active standalone profile. Stored credentials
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
}
impl List {
    pub fn anchor(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Model => "models",
            Self::Proxy => "proxy",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Provider => "服务商",
            Self::Model => "模型",
            Self::Proxy => "网络代理",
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
    args: String,
    env: String,
    model: String,
    models: Vec<String>,
    proxy: ProxySettings,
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
            kind,
            address,
            args: if kind == 5 {
                c.recipe.args.join("\n")
            } else {
                String::new()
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
    pub(super) migration_only: bool,
}
impl Submission {
    pub fn prepare(
        self,
        mut old: AppConfig,
        action: Action,
    ) -> Result<(AppConfig, AppConfig), &'static str> {
        let v = self.values;
        if aura_runtime::scope::host_managed()
            || old.active_profile_id != v.profile
            || v.kind >= PROVIDERS.len()
        {
            return Err(store::CHANGED);
        }
        let base = Config::read(&old);
        let same = base.same_target(&v);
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
        if !self.confirmed
            && (!same
                || !self.key.is_empty()
                || self.remove
                || (base.legacy() && matches!(action, Action::Save(_)))
                || v.proxy != base.proxy
                || v.kind >= 4)
        {
            return Err("请确认服务地址和授权。");
        }
        v.proxy
            .validate()
            .map_err(|_| "请填写有效的 HTTP、HTTPS 或 SOCKS5 地址，不含账号、密码和路径。")?;
        let mut next = old.clone();
        next.provider = provider(v.kind);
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
            if v.args.contains('\0') || v.args.len() > 32000 {
                return Err("请检查 MCP 启动参数。");
            }
            // Preserve exact argument boundaries on an unrelated save (an
            // existing argument can contain a newline or be an empty string).
            next.recipe.args = if same {
                old.recipe.args.clone()
            } else {
                v.args.lines().map(str::to_owned).collect()
            };
            next.recipe.env_name = v.env;
        }
        if self.key.chars().any(char::is_control) {
            return Err("API Key 包含无效字符，无法发送。");
        }
        let repair = secrets::credential_pending(&old).map_err(|_| CREDENTIAL)?;
        if repair != v.repair_key {
            return Err(store::CHANGED);
        }
        if repair {
            // Never hydrate a blocked account or allow a probe, trial, implicit
            // reuse, or a change of destination to serve as a repair.
            if !matches!(action, Action::Save(_))
                || !self.confirmed
                || !same
                || next.api_base_url != old.api_base_url
                || self.remove != self.key.trim().is_empty()
            {
                return Err(REPAIR);
            }
            old.api_key.clear();
        } else {
            secrets::hydrate_api_key(&mut old).map_err(|_| CREDENTIAL)?;
        }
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
        if repair {
            desktop::validate_service_binding(&next)
        } else {
            desktop::validate_service(&next)
        }
        .map_err(|_| "请确认服务地址和授权。")?;
        Ok((next, old))
    }
}

pub(super) struct Form {
    base: Config,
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
    pub(super) pending: Option<RegisteredTranslation>,
    sample: Option<String>,
}
impl Form {
    fn new(base: Config) -> Self {
        let (proxy, url) = match &base.proxy {
            ProxySettings::System => (0, ""),
            ProxySettings::Direct => (1, ""),
            ProxySettings::Custom { url } => (2, url.as_str()),
        };
        Self {
            kind: base.kind,
            address: TextEdit::new(&base.address),
            args: TextEdit::new(&base.args),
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
            && self.args.text == self.base.args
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
    fn values(&self) -> Config {
        Config {
            profile: self.base.profile.clone(),
            repair_key: self.base.repair_key,
            storage: self.base.storage.clone(),
            kind: self.kind,
            address: self.address.text.trim().into(),
            args: self.args.text.clone(),
            env: self.env.text.trim().into(),
            model: self.model.text.trim().into(),
            models: self.models.clone(),
            proxy: self.proxy_settings(),
        }
    }
    pub fn dirty(&self) -> bool {
        self.remove
            || !self.key.text.is_empty()
            || !self.same_target()
            || self.model.text.trim() != self.base.model
            || self.proxy_settings() != self.base.proxy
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
        }
    }
    pub fn options(&self, s: &Center, list: List) -> Vec<String> {
        match list {
            List::Provider => PROVIDERS.map(String::from).to_vec(),
            List::Model => self.models.clone(),
            List::Proxy => PROXIES.map(|p| s.tr(p).into()).to_vec(),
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
            List::Proxy if index < PROXIES.len() => self.proxy = index,
            _ => {}
        }
    }
}
impl Center {
    pub(super) fn open_connection(&mut self, tx: &mut Tx) {
        if !self.managed
            || self.settings.host
            || self.page != Page::Overview
            || self.saving.is_some()
        {
            return;
        }
        if let Some(base) = self.entries[self.state.active].connection.clone() {
            self.connection = Some(Box::new(Form::new(base)));
            self.notice = None;
            tx.focus("provider", tx.focus_visible());
            tx.instant();
        }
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
        if !confirmed
            && (f.kind >= 4
                || f.remove
                || !f.same_target()
                || f.proxy_settings() != f.base.proxy
                || (f.base.legacy() && matches!(action, Action::Save(_)))
                || action == Action::Sample
                || !f.key.text.is_empty())
        {
            return self.dialog(Dialog::Connection(action), tx);
        }
        self.layer = None;
        self.notice = None;
        let submission = Submission {
            values: f.values(),
            key: f.key.text.clone(),
            remove: f.remove,
            confirmed,
            migration_only: matches!(action, Action::Save(_)) && f.migration_only(),
        };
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
