//! Profile mutations are serialized by a single owner. Only the editable
//! fields, service labels and application summaries cross into Rune.
use super::{PROFILES, archive, preferences, rules};
use aura_runtime::{
    ConfigState, ProfilesState,
    config::{ApiKeyStorage, AppConfig, Provider},
    desktop,
    diagnostics::Code,
    profiles::{TranslationProfile, TranslationProfilesStore, next_profile_id},
    scope::SettingsVersion,
};
use std::sync::{Arc, RwLock};

pub(super) const INVALID_NAME: &str = "方案名称须为 1 至 64 个字符，不能包含控制字符。";
pub(super) const INVALID_PROMPT: &str = "提示词最多 32,000 个字符，不能包含空字符。";
pub(super) const INVALID_TERMS: &str = "术语库最多 32,000 个字符，不能包含空字符。";
pub(super) const TERM_FORMAT: &str = "请按「原词 = 译词」逐行填写术语。";
pub(super) const TERM_CONFLICT: &str = "同一术语有多个译法，请保留一个。";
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
    pub terms: String,
}
impl Fields {
    pub fn blank() -> Self {
        Self {
            name: String::new(),
            from: "auto".into(),
            to: "Chinese".into(),
            second: String::new(),
            prompt: String::new(),
            terms: String::new(),
        }
    }
    fn read(p: &TranslationProfile) -> Self {
        Self {
            name: p.name.clone(),
            from: p.source_lang.clone(),
            to: p.target_lang.clone(),
            second: p.recipe.second.clone(),
            prompt: p.recipe.prompt.clone(),
            terms: p.recipe.terms.clone(),
        }
    }
    fn write(self, p: &mut TranslationProfile) {
        p.name = self.name.trim().into();
        p.source_lang = self.from;
        p.target_lang = self.to;
        p.recipe.second = self.second;
        p.recipe.prompt = self.prompt;
        p.recipe.terms = self.terms;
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

// Match translation-core's glossaryIssue for new edits. Older free-form notes
// are preserved verbatim on unrelated edits and when duplicating a profile.
pub(super) fn term_issue(terms: &str) -> Option<(usize, &'static str)> {
    if terms.contains('\0') || terms.chars().count() > 32_000 {
        return Some((0, INVALID_TERMS));
    }
    let mut seen = std::collections::HashMap::new();
    for (i, line) in terms.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=').or_else(|| line.split_once('→')) else {
            return Some((i + 1, TERM_FORMAT));
        };
        let (key, value) = (key.trim().to_lowercase(), value.trim());
        if key.is_empty() || value.is_empty() {
            return Some((i + 1, TERM_FORMAT));
        }
        if seen.insert(key, value).is_some_and(|old| old != value) {
            return Some((i + 1, TERM_CONFLICT));
        }
    }
    None
}

pub(super) struct Entry {
    #[cfg(feature = "standalone")]
    pub connection: Option<super::connection::Config>,
    pub id: String,
    pub fields: Fields,
    pub service: String,
    pub bound: bool,
    pub blocked: bool,
    pub changes_service: bool,
    pub local: bool,
}
pub(super) struct Snapshot {
    pub entries: Vec<Entry>,
    pub rules: rules::Summary,
    pub active: usize,
    pub selected: usize,
    pub warning: Option<&'static str>,
    pub managed: bool,
    pub settings: preferences::Settings,
    pub history: Option<archive::View>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Existing,
    New,
    Duplicate,
}
pub(super) enum Change {
    Shortcut(preferences::Field, String),
    #[cfg(feature = "standalone")]
    Connection(Box<super::connection::Submission>),
    Save {
        base: String,
        origin: Origin,
        fields: Fields,
    },
    Activate(String),
    Delete(String),
    Apps(rules::Request),
    History(archive::Action),
    Setting(preferences::Field, usize),
}
pub(super) type Outcome = Result<Snapshot, &'static str>;

pub(crate) struct Book {
    config: ConfigState,
    profiles: ProfilesState,
    version: Option<SettingsVersion>,
    revision: u64,
    catalog: rules::Catalog,
    archive: Option<archive::Archive>,
}
pub(super) fn service_label(provider: &Provider, model: &str) -> String {
    #[cfg(feature = "dsh-companion")]
    if *provider == Provider::Host && model == aura_runtime::host::PROFILE.model {
        return "DeepSeek Harness · DeepSeek Flash".into();
    }
    let name = match provider {
        Provider::DeepSeek => "DeepSeek",
        Provider::OpenRouter => "OpenRouter",
        Provider::Compatible => "OpenAI Compatible",
        Provider::Ollama => "Ollama",
        Provider::Mcp => "MCP",
        #[cfg(feature = "dsh-companion")]
        Provider::Host => "DeepSeek Harness",
    };
    if model.is_empty()
        || model.len() > 128
        || model.chars().any(char::is_control)
        || model.contains(['?', '#', '@', '\\'])
        || model.contains("://")
        || model.starts_with("stdio:")
    {
        name.into()
    } else {
        format!("{name} · {model}")
    }
}

// Editing or choosing a profile never starts translation. The companion has a
// single fixed route, which can be configured before granting account access.
fn prepare(profile: &TranslationProfile, config: &mut AppConfig) -> Result<(), &'static str> {
    #[cfg(feature = "dsh-companion")]
    if aura_runtime::scope::host_managed() {
        profile.apply_to_config(config);
        return aura_runtime::host::validate(config).map_err(|_| ROUTE);
    }
    desktop::validate_model(&config.desktop, &profile.model).map_err(|_| ROUTE)?;
    aura_runtime::prepare_profile_activation(profile, config).map_err(|_| ROUTE)?;
    desktop::validate_service(config).map_err(|_| ROUTE)
}
impl Book {
    pub(crate) fn values(&self) -> (AppConfig, TranslationProfilesStore, Option<SettingsVersion>) {
        (
            self.config.read().unwrap().clone(),
            self.profiles.read().unwrap().clone(),
            self.version,
        )
    }
    fn new(
        mut config: AppConfig,
        profiles: TranslationProfilesStore,
        version: Option<SettingsVersion>,
    ) -> Self {
        let catalog = if version.is_some() {
            rules::Catalog::saved(&config.desktop)
        } else {
            rules::Catalog::examples(&mut config.desktop)
        };
        Self {
            catalog,
            archive: None,
            config: Arc::new(RwLock::new(config)),
            profiles: Arc::new(RwLock::new(profiles)),
            version,
            revision: 0,
        }
    }
    pub(super) fn examples(english: bool) -> Self {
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
        let archive = archive::Archive::examples(&store);
        let mut book = Self::new(config, store, None);
        book.archive = Some(archive);
        book
    }
    pub fn management() -> Result<Self, Code> {
        let mut book = Self::open()?;
        book.archive = Some(archive::Archive::default());
        Ok(book)
    }
    pub fn forget_history(&mut self) {
        if self.version.is_some() && self.archive.is_some() {
            self.archive = Some(archive::Archive::default());
        }
    }
    // The caller claims the native instance lock and binds the scope before
    // opening storage. Never initialize over a broken or orphaned profile file.
    pub fn open() -> Result<Self, Code> {
        let mut version = SettingsVersion::capture().map_err(|_| Code::Storage)?;
        let (mut store, errors) = TranslationProfilesStore::load_with_issues();
        if !version.current() || (!version.initialized() && !store.profiles.is_empty()) {
            return Err(Code::SettingsConflict);
        }
        if !errors.is_empty() {
            return Err(Code::Profiles);
        }
        let (config, issues) = AppConfig::load_with_issues();
        if !issues.is_empty() {
            return Err(Code::Config);
        }
        if !version.initialized() {
            version = SettingsVersion::capture().map_err(|_| Code::Storage)?;
            let (fresh, issues) = TranslationProfilesStore::load_with_issues();
            if !issues.is_empty() || fresh != store {
                return Err(Code::SettingsConflict);
            }
        }
        if !version.current() {
            return Err(Code::SettingsConflict);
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
            .ok_or(Code::SettingsConflict)?;
        // A partial two-file commit must not turn an unrelated rename into
        // a route change or overwrite the only copy of a profile setting.
        if active
            != TranslationProfile::from_config(&config.active_profile_id, &active.name, &config)
        {
            return Err(Code::SettingsConflict);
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
    pub(super) fn snapshot(&self) -> Snapshot {
        let config = self.config.read().unwrap();
        let store = self.profiles.read().unwrap();
        let active = store
            .profiles
            .iter()
            .position(|p| p.id == store.active_profile_id)
            .expect("validated active profile");
        let local = desktop::Preferences {
            local_only: true,
            ..Default::default()
        };
        let entries = store
            .profiles
            .iter()
            .map(|p| Entry {
                #[cfg(feature = "standalone")]
                connection: (p.id == config.active_profile_id
                    && self.archive.is_some()
                    && self.version.is_some())
                .then(|| super::connection::Config::read(&config)),
                id: p.id.clone(),
                fields: Fields::read(p),
                service: if self.version.is_none() {
                    "DeepSeek Harness · DeepSeek Flash".into()
                } else {
                    service_label(&p.provider, &p.model)
                },
                bound: config.desktop.rules.values().any(|r| r.profile == p.id),
                local: desktop::validate(&local, &p.provider, &p.api_base_url).is_ok()
                    && desktop::validate_model(&local, &p.model).is_ok(),
                changes_service: config.provider != p.provider
                    || config.model != p.model
                    || config.api_base_url != p.api_base_url
                    || p.provider == Provider::Mcp && config.active_profile_id != p.id,
                blocked: self.version.is_some()
                    && !aura_runtime::scope::host_managed()
                    && (desktop::validate(&config.desktop, &p.provider, &p.api_base_url).is_err()
                        || desktop::validate_model(&config.desktop, &p.model).is_err()),
            })
            .collect();
        Snapshot {
            entries,
            settings: preferences::Settings::read(&config),
            managed: self.version.is_some() && self.archive.is_some(),
            history: None,
            rules: self
                .catalog
                .summary(&config.desktop, config.aura_mode_enabled),
            active,
            selected: active,
            warning: None,
        }
    }
    pub(super) fn check_revision(&self) -> Result<(), &'static str> {
        if let Some(version) = self.version
            && (!version.current() || self.matching_revision() != Some(version))
        {
            return Err(CHANGED);
        }
        Ok(())
    }
    fn advance_revision(&mut self) -> Option<&'static str> {
        // Persistent service snapshots only need the credential reference.
        // Requests hydrate a fresh key after checking the destination.
        {
            let mut config = self.config.write().unwrap();
            if config.api_key_storage == ApiKeyStorage::System {
                config.api_key = String::new();
            }
        }
        if let Some(version) = self.matching_revision() {
            self.version = Some(version);
            None
        } else {
            Some(CHANGED)
        }
    }
    fn apps(&mut self, request: rules::Request) -> Outcome {
        use rules::{Edit, Request};
        self.check_revision()?;
        let mut prefs = self.config.read().unwrap().desktop.clone();
        let mut added = None;
        let mut warning = None;
        match request {
            Request::Refresh if self.version.is_some() => {
                self.catalog
                    .refresh(&prefs, crate::shared::win32::visible_apps());
            }
            Request::Add(path) if self.version.is_some() => {
                added = Some(self.catalog.add(&prefs, path)?);
            }
            Request::Apply(edit) => {
                {
                    let profiles = self.profiles.read().unwrap();
                    self.catalog.update(&mut prefs, edit, &profiles)?;
                    if let Edit::Profile(_, Some(i)) = edit {
                        let profile = &profiles.profiles[i];
                        Fields::read(profile).validate()?;
                        desktop::validate_terms(&profile.recipe)
                            .map_err(|_| "请检查术语库中的空白项或冲突译法")?;
                        if self.version.is_some() {
                            let mut candidate = self.config.read().unwrap().clone();
                            prepare(profile, &mut candidate)?;
                        }
                    }
                }
                if self.version.is_some() {
                    self.check_revision()?;
                    // A rule edit only writes config.json. It cannot activate a
                    // profile, rewrite the profile store, or stage credentials.
                    let saved = aura_runtime::persist_global_config_change(
                        &self.config,
                        &mut self.revision,
                        |c| c.desktop = prefs,
                    )
                    .map_err(|_| FAILED)?;
                    self.catalog.rebuild(&saved.desktop);
                    warning = self.advance_revision();
                } else {
                    self.config.write().unwrap().desktop = prefs;
                }
            }
            _ => return Err(rules::INVALID),
        }
        let mut snapshot = self.snapshot();
        snapshot.rules.added = added;
        snapshot.warning = warning;
        Ok(snapshot)
    }
    fn setting(
        &mut self,
        field: preferences::Field,
        index: usize,
        custom: Option<String>,
    ) -> Outcome {
        if self.archive.is_none() || self.version.is_none() {
            return Err(CHANGED);
        }
        self.check_revision()?;
        #[cfg(feature = "standalone-package")]
        if field == preferences::Field::Login {
            if !preferences::login_available() || index > 1 || custom.is_some() {
                return Err(FAILED);
            }
            aura_runtime::autostart::set(index == 1)
                .map_err(|_| "无法访问开机启动设置。请检查系统权限或同名启动项。")?;
            return Ok(self.snapshot());
        }
        let mut updated = self.config.read().unwrap().clone();
        if let Some(key) = custom {
            if crate::triggers::chord(&key).is_none() {
                return Err(FAILED);
            }
            let slot = match field {
                preferences::Field::Shortcut => &mut updated.hotkey,
                preferences::Field::InputKey => &mut updated.desktop.manual_hotkey,
                _ => return Err(FAILED),
            };
            *slot = key;
        } else {
            field.apply(index, &mut updated)?;
        }
        if matches!(
            field,
            preferences::Field::Shortcut | preferences::Field::InputKey
        ) && let Some(key) = crate::triggers::chord(&updated.hotkey)
            && Some(key) == crate::triggers::chord(&updated.desktop.manual_hotkey)
        {
            return Err("快捷键冲突，请选择其他组合。");
        }
        self.check_revision()?;
        // Never compact history as a side effect of a preference write.
        aura_runtime::persist_global_config_change(&self.config, &mut self.revision, |current| {
            *current = updated
        })
        .map_err(|_| "无法保存设置，已保留原值。")?;
        if matches!(
            field,
            preferences::Field::Scope | preferences::Field::Keep | preferences::Field::Days
        ) {
            self.forget_history();
        }
        let warning = self.advance_revision();
        let mut snapshot = self.snapshot();
        snapshot.warning = warning;
        Ok(snapshot)
    }
    fn history(&mut self, action: archive::Action) -> Outcome {
        self.check_revision()?;
        let history = self.archive.as_mut().ok_or(archive::UNAVAILABLE)?.apply(
            action,
            &self.config.read().unwrap(),
            &self.profiles.read().unwrap(),
        )?;
        let mut snapshot = self.snapshot();
        snapshot.history = Some(history);
        Ok(snapshot)
    }
    pub(super) fn replay(
        &self,
        index: usize,
        confirmed: bool,
    ) -> Result<crate::editor::Entry, &'static str> {
        self.check_revision()?;
        self.archive.as_ref().ok_or(archive::UNAVAILABLE)?.replay(
            index,
            confirmed,
            &self.config.read().unwrap(),
        )
    }
    pub(super) fn apply(&mut self, change: Change) -> Outcome {
        let id = match change {
            #[cfg(feature = "standalone")]
            Change::Connection(submission) => return self.save_connection(*submission),
            Change::Apps(request) => return self.apps(request),
            Change::Setting(field, index) => return self.setting(field, index, None),
            Change::Shortcut(field, key) => return self.setting(field, 0, Some(key)),
            Change::History(action) => return self.history(action),
            Change::Save { ref base, .. }
            | Change::Activate(ref base)
            | Change::Delete(ref base) => base,
        };
        let current = self.config.read().unwrap().clone();
        let mut config = current.clone();
        let mut next = self.profiles.read().unwrap().snapshot();
        let mut selected = next
            .profiles
            .iter()
            .position(|p| &p.id == id)
            .ok_or(MISSING)?;
        let deleting = matches!(change, Change::Delete(_));
        match change {
            #[cfg(feature = "standalone")]
            Change::Connection(_) => unreachable!(),
            Change::Apps(_) | Change::History(_) | Change::Setting(..) | Change::Shortcut(..) => {
                unreachable!()
            }
            Change::Save { origin, fields, .. } => {
                let create = origin != Origin::Existing;
                fields.validate()?;
                if (origin == Origin::New || fields.terms != next.profiles[selected].recipe.terms)
                    && let Some((_, issue)) = term_issue(&fields.terms)
                {
                    return Err(issue);
                }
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
                        p.recipe.preset.clone_from(&base.recipe.preset);
                        p.recipe.stream.clone_from(&base.recipe.stream);
                        p.recipe.timeout = base.recipe.timeout;
                    }
                    p.api_base_url = if base.provider == Provider::Mcp {
                        base.provider.default_base_url().into()
                    } else {
                        if self.version.is_some() && !aura_runtime::scope::host_managed() {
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
                desktop::validate_terms(&next.profiles[selected].recipe)
                    .map_err(|_| "请检查术语库中的空白项或冲突译法")?;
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
            self.check_revision()?;
            if current.active_profile_id != next.active_profile_id {
                prepare(&active, &mut config)?;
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
            warning = self.advance_revision().or(warning);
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

    #[cfg(feature = "standalone")]
    fn save_connection(&mut self, submission: super::connection::Submission) -> Outcome {
        if self.archive.is_none() || self.version.is_none() {
            return Err(CHANGED);
        }
        self.check_revision()?;
        let migration_only = submission.migration_only;
        let (mut config, old) = submission.prepare(
            self.config.read().unwrap().clone(),
            super::connection::Action::Save(super::Next::Stay),
        )?;
        self.check_revision()?;
        let result = if migration_only {
            // Keep setup, execution approval, model lists and privacy policy
            // exactly as loaded. No network access or new consent is required.
            aura_runtime::persist_profile_config(
                &self.config,
                &self.profiles,
                Some(&old),
                &mut config,
                &mut self.revision,
                None,
            )
        } else {
            aura_runtime::persist_service(
                &self.config,
                &self.profiles,
                &old,
                &mut config,
                &mut self.revision,
            )
        };
        let warning = self.advance_revision();
        let note = result.map_err(|_| warning.unwrap_or(FAILED))?;
        let mut data = self.snapshot();
        data.warning = warning.or(note);
        Ok(data)
    }
}
