//! Profile mutations are serialized by a single owner. Only the editable
//! fields and a provider label cross from the development store into Rune.
use super::PROFILES;
use aura_runtime::{
    ConfigState, ProfilesState,
    config::{ApiKeyStorage, AppConfig, Provider},
    desktop,
    profiles::{TranslationProfile, TranslationProfilesStore, next_profile_id},
    scope::SettingsVersion,
};
use std::sync::{Arc, RwLock};

pub(super) const INVALID_NAME: &str = "方案名称须为 1 至 64 个字符，不能包含控制字符。";
pub(super) const INVALID_PROMPT: &str = "提示词最多 32,000 个字符，不能包含空字符。";
pub(super) const DUPLICATE: &str = "已有同名方案，请更换名称。";
pub(super) const IN_USE: &str = "请先启用其他方案，再删除此方案。";
pub(super) const BOUND: &str = "请先更换应用绑定的翻译方案";
pub(super) const CHANGED: &str = "磁盘上的配置已变更。请复制需要保留的修改，重新打开方案管理。";
pub(super) const FAILED: &str = "保存失败，修改已保留。请检查目录权限后重试。";
const ROUTE: &str = "此方案的服务不符合当前授权或本机限制，无法启用。";
const MISSING: &str = "未找到翻译方案";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Fields {
    pub name: String,
    pub from: String,
    pub to: String,
    pub second: String,
    pub prompt: String,
}
impl Fields {
    pub fn blank() -> Self {
        Self {
            name: String::new(),
            from: "auto".into(),
            to: "Chinese".into(),
            second: String::new(),
            prompt: String::new(),
        }
    }
    fn read(p: &TranslationProfile) -> Self {
        Self {
            name: p.name.clone(),
            from: p.source_lang.clone(),
            to: p.target_lang.clone(),
            second: p.recipe.second.clone(),
            prompt: p.recipe.prompt.clone(),
        }
    }
    fn write(self, p: &mut TranslationProfile) {
        p.name = self.name.trim().into();
        p.source_lang = self.from;
        p.target_lang = self.to;
        p.recipe.second = self.second;
        p.recipe.prompt = self.prompt;
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        let n = self.name.trim().chars().count();
        if !(1..=64).contains(&n) || self.name.chars().any(char::is_control) {
            return Err(INVALID_NAME);
        }
        let valid = |code: &str| crate::i18n::LANGUAGES.iter().any(|(v, _)| *v == code);
        if !valid(&self.from)
            || !valid(&self.to)
            || self.to == "auto"
            || (!self.second.is_empty()
                && (self.from != "auto" || !valid(&self.second) || self.second == "auto"))
        {
            return Err("请重新选择有效的语言。");
        }
        desktop::validate_language_pair(&self.from, &self.to)
            .map_err(|_| "原文语言和首选语言必须不同。")?;
        if !self.second.is_empty() {
            desktop::validate_language_pair(&self.second, &self.to)
                .map_err(|_| "第二语言和首选语言必须不同。")?;
        }
        if self.prompt.contains('\0') || self.prompt.chars().count() > 32_000 {
            return Err(INVALID_PROMPT);
        }
        Ok(())
    }
}

pub(super) struct Entry {
    pub id: String,
    pub fields: Fields,
    pub service: String,
    pub bound: bool,
}
pub(super) struct Snapshot {
    pub entries: Vec<Entry>,
    pub active: usize,
    pub selected: usize,
    pub warning: Option<&'static str>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Existing,
    New,
    Duplicate,
}
pub(super) enum Change {
    Save {
        base: String,
        origin: Origin,
        fields: Fields,
    },
    Activate(String),
    Delete(String),
}
pub(super) type Outcome = Result<Snapshot, &'static str>;

pub(super) struct Book {
    config: ConfigState,
    profiles: ProfilesState,
    version: Option<SettingsVersion>,
    revision: u64,
}
impl Book {
    fn new(
        config: AppConfig,
        profiles: TranslationProfilesStore,
        version: Option<SettingsVersion>,
    ) -> Self {
        Self {
            config: Arc::new(RwLock::new(config)),
            profiles: Arc::new(RwLock::new(profiles)),
            version,
            revision: 0,
        }
    }
    pub fn examples(english: bool) -> Self {
        let config = AppConfig::default();
        let mut store = TranslationProfilesStore::default();
        for (i, example) in PROFILES.iter().enumerate() {
            let tr = |key| crate::i18n::text(if english { "en" } else { "zh-CN" }, key);
            let mut p =
                TranslationProfile::from_config(format!("example-{i}"), tr(example.name), &config);
            p.source_lang = example.from.into();
            p.target_lang = example.to.into();
            p.recipe.prompt = tr(example.instruction).into();
            store.profiles.push(p);
        }
        store.active_profile_id = store.profiles[0].id.clone();
        Self::new(config, store, None)
    }
    // The caller claims the native instance lock and binds NativeDev before
    // opening storage. Never initialize over a broken or orphaned profile file.
    pub fn open() -> Result<Self, String> {
        let mut version = SettingsVersion::capture()?;
        let (mut store, errors) = TranslationProfilesStore::load_with_issues();
        if !errors.is_empty()
            || !version.current()
            || (!version.initialized() && !store.profiles.is_empty())
        {
            return Err("Development profiles unavailable".into());
        }
        let (config, issues) = AppConfig::load_with_issues();
        if !issues.is_empty() {
            return Err("Development settings unavailable".into());
        }
        if !version.initialized() {
            version = SettingsVersion::capture()?;
            let (fresh, issues) = TranslationProfilesStore::load_with_issues();
            if !issues.is_empty() || fresh != store {
                return Err("Settings changed during startup".into());
            }
        }
        if !version.current() {
            return Err("Settings changed during startup".into());
        }
        if store.profiles.is_empty() {
            store.active_profile_id = config.active_profile_id.clone();
            store.profiles.push(TranslationProfile::from_config(
                &store.active_profile_id,
                "Aura",
                &config,
            ));
        }
        let active = store
            .find(&store.active_profile_id)
            .ok_or("Unknown active profile")?;
        // A partial two-file commit must not turn an unrelated rename into
        // a route change or overwrite the only copy of a profile setting.
        if active
            != TranslationProfile::from_config(&config.active_profile_id, &active.name, &config)
        {
            return Err("Development settings and active profile disagree".into());
        }
        Ok(Self::new(config, store, Some(version)))
    }
    // The shared transaction restores config.json by replacement on failure.
    // Accept its new timestamp only after comparing *both* persisted values.
    // Never initialize a missing directory while checking a failed transaction.
    fn matching_revision(&self) -> Option<SettingsVersion> {
        let version = SettingsVersion::capture().ok()?;
        if !version.initialized() {
            return None;
        }
        let other = Self::open().ok()?;
        if other.version != Some(version) || !version.current() {
            return None;
        }
        let mut expected = self.config.read().unwrap().clone();
        if expected.api_key_storage == ApiKeyStorage::System {
            expected.api_key.clear()
        }
        let same = expected == *other.config.read().unwrap()
            && *self.profiles.read().unwrap() == *other.profiles.read().unwrap();
        same.then_some(version)
    }
    pub fn snapshot(&self) -> Snapshot {
        let config = self.config.read().unwrap();
        let store = self.profiles.read().unwrap();
        let active = store
            .profiles
            .iter()
            .position(|p| p.id == store.active_profile_id)
            .expect("validated active profile");
        let entries = store
            .profiles
            .iter()
            .map(|p| Entry {
                id: p.id.clone(),
                fields: Fields::read(p),
                service: if self.version.is_none() {
                    "DeepSeek Harness · DeepSeek Flash".into()
                } else {
                    let name = match p.provider {
                        Provider::DeepSeek => "DeepSeek",
                        Provider::OpenRouter => "OpenRouter",
                        Provider::Compatible => "OpenAI Compatible",
                        Provider::Ollama => "Ollama",
                        Provider::Mcp => "MCP",
                        #[cfg(feature = "dsh-companion")]
                        Provider::Host => "DeepSeek Harness",
                    };
                    if p.model.is_empty() {
                        name.into()
                    } else {
                        format!("{name} · {}", p.model)
                    }
                },
                bound: config.desktop.rules.values().any(|r| r.profile == p.id),
            })
            .collect();
        Snapshot {
            entries,
            active,
            selected: active,
            warning: None,
        }
    }
    pub fn apply(&mut self, change: Change) -> Outcome {
        let current = self.config.read().unwrap().clone();
        let mut config = current.clone();
        let mut next = self.profiles.read().unwrap().snapshot();
        let id = match &change {
            Change::Save { base, .. } | Change::Activate(base) | Change::Delete(base) => base,
        };
        let mut selected = next
            .profiles
            .iter()
            .position(|p| &p.id == id)
            .ok_or(MISSING)?;
        let deleting = matches!(change, Change::Delete(_));
        match change {
            Change::Save { origin, fields, .. } => {
                let create = origin != Origin::Existing;
                fields.validate()?;
                let name = fields.name.trim().to_lowercase();
                if next
                    .profiles
                    .iter()
                    .enumerate()
                    .any(|(i, p)| (create || i != selected) && p.name.trim().to_lowercase() == name)
                {
                    return Err(DUPLICATE);
                }
                if create {
                    // Copy only presentation and routing defaults. In particular a
                    // new ID never inherits keys, subprocess arguments or approvals.
                    let base = &next.profiles[selected];
                    let mut p = TranslationProfile::from_config(
                        next_profile_id(),
                        "",
                        &AppConfig::default(),
                    );
                    if next
                        .profiles
                        .iter()
                        .any(|other| other.id.eq_ignore_ascii_case(&p.id))
                    {
                        return Err(FAILED);
                    }
                    p.provider = base.provider.clone();
                    p.model = base.model.clone();
                    p.available_models = base.available_models.clone();
                    if origin == Origin::Duplicate {
                        p.recipe.terms.clone_from(&base.recipe.terms);
                        p.recipe.preset.clone_from(&base.recipe.preset);
                        p.recipe.stream.clone_from(&base.recipe.stream);
                        p.recipe.timeout = base.recipe.timeout;
                    }
                    p.api_base_url = if base.provider == Provider::Mcp {
                        base.provider.default_base_url().into()
                    } else {
                        if self.version.is_some() {
                            desktop::validate(&config.desktop, &base.provider, &base.api_base_url)
                                .map_err(|_| ROUTE)?;
                        }
                        base.api_base_url.clone()
                    };
                    p.api_key_storage = ApiKeyStorage::System;
                    selected = next.profiles.len();
                    next.profiles.push(p);
                }
                fields.write(&mut next.profiles[selected]);
            }
            Change::Activate(id) => {
                let p = &next.profiles[selected];
                Fields::read(p).validate()?;
                desktop::validate_terms(&p.recipe)
                    .map_err(|_| "请检查术语库中的空白项或冲突译法")?;
                next.active_profile_id = id;
            }
            Change::Delete(id) => {
                if id == next.active_profile_id || next.profiles.len() <= 1 {
                    return Err(IN_USE);
                }
                next.delete(&id, &mut config).map_err(|_| BOUND)?;
                selected = next
                    .profiles
                    .iter()
                    .position(|p| p.id == next.active_profile_id)
                    .ok_or(MISSING)?;
            }
        }
        let active = next.find(&next.active_profile_id).ok_or(MISSING)?;
        let mut warning = None;
        if let Some(version) = self.version {
            if !version.current() || self.matching_revision() != Some(version) {
                return Err(CHANGED);
            }
            if current.active_profile_id != next.active_profile_id {
                desktop::validate_model(&config.desktop, &active.model).map_err(|_| ROUTE)?;
                aura_runtime::prepare_profile_activation(&active, &mut config)
                    .map_err(|_| ROUTE)?;
                desktop::validate_service(&config).map_err(|_| ROUTE)?;
            } else {
                active.apply_to_config(&mut config);
            }
            // A normal edit never manages credentials. A confirmed deletion
            // uses the existing key-removal transaction, preserving the active key.
            if deleting {
                aura_runtime::secrets::hydrate_api_key(&mut config).map_err(|_| FAILED)?;
            }
            if !version.current() {
                return Err(CHANGED);
            }
            match aura_runtime::persist_profile_config(
                &self.config,
                &self.profiles,
                deleting.then_some(&current),
                &mut config,
                &mut self.revision,
                Some(next),
            ) {
                Ok(note) => warning = note,
                Err(_) => {
                    if let Some(restored) = self.matching_revision() {
                        self.version = Some(restored)
                    } else if !version.current() {
                        return Err(CHANGED);
                    }
                    return Err(FAILED);
                }
            }
            if let Some(v) = self.matching_revision() {
                self.version = Some(v)
            } else {
                warning = Some(CHANGED)
            }
        } else {
            active.apply_to_config(&mut config);
            *self.profiles.write().unwrap() = next;
            *self.config.write().unwrap() = config;
        }
        let mut snapshot = self.snapshot();
        snapshot.selected = selected;
        snapshot.warning = warning;
        Ok(snapshot)
    }
}
