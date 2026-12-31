//! Windows profile migration. This is an allowlist, never a serialized settings
//! snapshot. A backup cannot specify an endpoint, a local path or a credential.
use super::*;
use crate::desktop::{Recipe, Rule};
use crate::profiles::{TranslationProfile, TranslationProfilesStore};
use crate::selection::Application;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

mod dialog;
#[cfg(test)]
mod tests;

const FORMAT: &str = "aura-translation/profiles-v1";
const MAX_BYTES: usize = 2 * 1024 * 1024;
const INVALID: &str = "备份格式、内容或大小不符合要求。请使用 Aura 导出的 JSON 文件。";
const SENSITIVE: &str = "方案内容可能含有凭据。请检查名称、模型、提示词和术语后重试。";
const UNAVAILABLE: &str = "请从仪表盘进行数据迁移。";
const CONFLICT: &str = "settings_conflict";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    format: String,
    profiles: Vec<PortableProfile>,
    rules: Vec<PortableRule>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableProfile {
    name: String,
    provider: Provider,
    model: String,
    source_lang: String,
    target_lang: String,
    second: String,
    prompt: String,
    terms: String,
    stream: String,
    timeout: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableRule {
    executable: String,
    enabled: Option<bool>,
    trigger: String,
    profile: Option<usize>,
}

fn executable(id: &str) -> Option<String> {
    let name = id.rsplit(['/', '\\']).next()?.to_lowercase();
    (name.len() > 4
        && name.len() <= 260
        && name.ends_with(".exe")
        && !name.contains([':', '"', '?', '*', '<', '>', '|'])
        && !name.chars().any(char::is_control))
    .then_some(name)
}

fn check_text(s: &str, limit: usize, multiline: bool, keys: &[&str]) -> Result<(), String> {
    if s.len() > limit
        || s.chars().any(|c| {
            (c.is_control() && !(multiline && matches!(c, '\t' | '\n' | '\r')))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(INVALID.into());
    }
    // Model IDs often resemble opaque keys; keep the known-prefix and keyword
    // checks, and only apply the entropy heuristic to free-form text.
    let content = if multiline {
        s.to_owned()
    } else {
        format!("value {s}")
    };
    if keys.iter().any(|key| !key.is_empty() && s.contains(key))
        || aura_guard::detect_sensitive_clipboard(&content).is_some()
    {
        return Err(SENSITIVE.into());
    }
    Ok(())
}

impl Backup {
    fn export(c: &AppConfig, store: &TranslationProfilesStore) -> Result<Self, String> {
        let profiles = store
            .profiles
            .iter()
            .map(|p| PortableProfile {
                name: p.name.clone(),
                provider: p.provider.clone(),
                model: p.model.clone(),
                source_lang: p.source_lang.clone(),
                target_lang: p.target_lang.clone(),
                second: p.recipe.second.clone(),
                prompt: p.recipe.prompt.clone(),
                terms: p.recipe.terms.clone(),
                stream: p.recipe.stream.clone(),
                timeout: p.recipe.timeout,
            })
            .collect();
        let rules = c
            .desktop
            .rules
            .iter()
            .filter_map(|(id, rule)| {
                let profile = if rule.profile.is_empty() {
                    None
                } else {
                    Some(store.profiles.iter().position(|p| p.id == rule.profile)?)
                };
                Some(PortableRule {
                    executable: executable(id)?,
                    enabled: rule.enabled,
                    trigger: rule.trigger.clone(),
                    profile,
                })
            })
            .collect();
        let backup = Self {
            format: FORMAT.into(),
            profiles,
            rules,
        };
        let mut keys = vec![c.api_key.as_str()];
        keys.extend(
            store
                .profiles
                .iter()
                .map(|p| p.api_key.as_str())
                .filter(|v| !v.is_empty()),
        );
        backup.validate(&keys)?;
        if serde_json::to_vec_pretty(&backup)
            .map_err(|_| INVALID)?
            .len()
            > MAX_BYTES
        {
            return Err(INVALID.into());
        }
        Ok(backup)
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err(INVALID.into());
        }
        let data: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        data.validate(&[])?;
        Ok(data)
    }

    fn read(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|_| INVALID)?;
        let info = file.metadata().map_err(|_| INVALID)?;
        if !info.is_file() || info.len() > MAX_BYTES as u64 {
            return Err(INVALID.into());
        }
        let mut data = Vec::with_capacity(info.len() as usize);
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| INVALID)?;
        Self::parse(&data)
    }

    fn validate(&self, keys: &[&str]) -> Result<(), String> {
        if self.format != FORMAT
            || !(1..=100).contains(&self.profiles.len())
            || self.rules.len() > 2000
        {
            return Err(INVALID.into());
        }
        for p in &self.profiles {
            if p.name.trim().is_empty()
                || p.source_lang.trim().is_empty()
                || p.target_lang.trim().is_empty()
                || !matches!(p.timeout, 0 | 45 | 90 | 180)
                || !matches!(p.stream.as_str(), "" | "json" | "sse")
            {
                return Err(INVALID.into());
            }
            for (s, max) in [
                (&p.name, 512),
                (&p.model, 1024),
                (&p.second, 128),
                (&p.source_lang, 128),
                (&p.target_lang, 128),
            ] {
                check_text(s, max, false, keys)?;
            }
            check_text(&p.prompt, 32_768, true, keys)?;
            check_text(&p.terms, 512 * 1024, true, keys)?;
            desktop::validate_language_pair(&p.source_lang, &p.target_lang)?;
            if !p.second.is_empty() {
                desktop::validate_language_pair(&p.second, &p.target_lang)?;
            }
            desktop::validate_terms(&Recipe {
                terms: p.terms.clone(),
                ..Default::default()
            })?;
        }
        for r in &self.rules {
            if executable(&r.executable).as_ref() != Some(&r.executable)
                || r.profile.is_some_and(|n| n >= self.profiles.len())
                || !matches!(
                    r.trigger.as_str(),
                    "" | "off" | "instant" | "modifier" | "icon"
                )
            {
                return Err(INVALID.into());
            }
            check_text(&r.executable, 260, false, keys)?;
        }
        Ok(())
    }
}

impl PortableProfile {
    fn into_profile(self) -> TranslationProfile {
        // The endpoint is always chosen locally. No stdio command or MCP
        // approval may be inferred from a tool name or from the source machine.
        let (provider, model) = (self.provider, self.model);
        // The companion preview explicitly discloses the account route.
        #[cfg(aura_host)]
        let (provider, model) = if crate::capabilities::host_managed() {
            (Provider::Host, crate::host::PROFILE.model.to_owned())
        } else {
            (provider, model)
        };
        let base = provider.default_base_url().to_owned();
        let available_models = if model.is_empty() {
            vec![]
        } else {
            vec![model.clone()]
        };
        TranslationProfile {
            id: format!("imported-{}", profiles::next_profile_id()),
            name: self.name,
            provider,
            model,
            source_lang: self.source_lang,
            target_lang: self.target_lang,
            api_key: String::new(),
            api_key_storage: config::ApiKeyStorage::System,
            api_base_url: base,
            available_models,
            recipe: Recipe {
                second: self.second,
                prompt: self.prompt,
                terms: self.terms,
                stream: self.stream,
                timeout: self.timeout,
                ..Default::default()
            },
        }
    }
}

/// A user may select a freshly imported MCP template to configure it. It is
/// deliberately unapproved and validate_service still rejects all requests.
pub(crate) fn unconfigured_mcp(c: &AppConfig) -> bool {
    c.active_profile_id.starts_with("imported-profile-")
        && c.provider == Provider::Mcp
        && c.api_base_url == Provider::Mcp.default_base_url()
        && c.api_key.is_empty()
        && c.recipe.approved.is_empty()
        && c.recipe.stdio_approval.is_none()
        && c.recipe.env_name.is_empty()
        && c.recipe.args.is_empty()
}

#[derive(Default)]
pub(crate) struct Pending(std::sync::Mutex<Option<Plan>>);

struct Plan {
    ticket: u64,
    revision: u64,
    created: Instant,
    profiles: Vec<TranslationProfile>,
    rules: BTreeMap<String, Rule>,
    skipped: usize,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    ticket: u64,
    profiles: usize,
    rules: usize,
    skipped: usize,
}

impl Plan {
    fn prepare(
        data: Backup,
        prefs: &desktop::Preferences,
        apps: &[Application],
        revision: u64,
    ) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let profiles: Vec<_> = data
            .profiles
            .into_iter()
            .map(PortableProfile::into_profile)
            .collect();
        let mut rules = BTreeMap::new();
        let mut unique = HashSet::new();
        let duplicate: HashSet<_> = data
            .rules
            .iter()
            .filter_map(|r| {
                (!unique.insert(r.executable.as_str())).then_some(r.executable.as_str())
            })
            .collect();
        let mut local = BTreeMap::new();
        for app in apps {
            if let Some(name) = executable(&app.id) {
                local
                    .entry(name)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(app));
            }
        }
        for rule in &data.rules {
            if duplicate.contains(rule.executable.as_str()) {
                continue;
            }
            let Some(Some(app)) = local.get(&rule.executable) else {
                continue;
            };
            if prefs.rule(&app.id).is_some() {
                continue;
            }
            rules.insert(
                prefs.rule_id(&app.id).into_owned(),
                Rule {
                    name: app.name.clone(),
                    enabled: Some(false),
                    trigger: rule.trigger.clone(),
                    profile: rule
                        .profile
                        .map(|i| profiles[i].id.clone())
                        .unwrap_or_default(),
                },
            );
        }
        Self {
            ticket: NEXT.fetch_add(1, Ordering::Relaxed),
            revision,
            created: Instant::now(),
            profiles,
            skipped: data.rules.len() - rules.len(),
            rules,
        }
    }

    fn preview(&self) -> Preview {
        Preview {
            ticket: self.ticket,
            profiles: self.profiles.len(),
            rules: self.rules.len(),
            skipped: self.skipped,
        }
    }

    fn apply(
        self,
        state: &ConfigState,
        profiles: &ProfilesState,
        revision: &mut u64,
    ) -> Result<AppConfig, String> {
        if *revision != self.revision || self.created.elapsed().as_secs() >= 300 {
            return Err(CONFLICT.into());
        }
        let mut next = state.read().unwrap().clone();
        let mut store = profiles.read().unwrap().snapshot();
        if self
            .profiles
            .iter()
            .any(|p| store.profiles.iter().any(|old| old.id == p.id))
            || self.rules.keys().any(|id| next.desktop.rule(id).is_some())
        {
            return Err(CONFLICT.into());
        }
        store.profiles.extend(self.profiles);
        next.desktop.rules.extend(self.rules);
        // None skips credential mutation. Use the usual two-file commit and
        // rollback with the active profile unchanged.
        persist_profile_config(state, profiles, None, &mut next, revision, Some(store))?;
        Ok(next)
    }
}

fn check_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == SETTINGS_WINDOW_LABEL {
        Ok(())
    } else {
        Err(UNAVAILABLE.into())
    }
}

fn check_path(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("json"))
        || path
            .file_name()
            .is_none_or(|v| v.to_string_lossy().contains(':'))
    {
        return Err(INVALID.into());
    }
    let parent = path
        .parent()
        .ok_or(INVALID)?
        .canonicalize()
        .map_err(|_| INVALID)?;
    if config::settings_dir()
        .canonicalize()
        .is_ok_and(|root| parent.starts_with(root))
    {
        return Err("请选择 Aura 数据目录以外的位置。".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_backup(
    app: AppHandle,
    window: WebviewWindow,
    expected_revision: u64,
) -> Result<bool, String> {
    check_window(&window)?;
    let backup = {
        let mutations = app.state::<SettingsMutationState>();
        let revision = mutations.0.lock().await;
        if *revision != expected_revision {
            return Err(CONFLICT.into());
        }
        let store = app.state::<ProfilesState>().read().unwrap().snapshot();
        Backup::export(&current_config(&app), &store)?
    };
    let Some(path) = dialog::choose(&window, true).await? else {
        return Ok(false);
    };
    tauri::async_runtime::spawn_blocking(move || {
        check_path(&path)?;
        let bytes = serde_json::to_vec_pretty(&backup).map_err(|_| INVALID)?;
        config::write_backup(&path, &bytes).map_err(|_| "无法写入备份文件。".to_owned())?;
        Ok(true)
    })
    .await
    .map_err(|_| INVALID)?
}

#[tauri::command]
pub(crate) async fn preview_backup(
    app: AppHandle,
    window: WebviewWindow,
    expected_revision: u64,
) -> Result<Option<Preview>, String> {
    check_window(&window)?;
    let Some(path) = dialog::choose(&window, false).await? else {
        return Ok(None);
    };
    let backup = tauri::async_runtime::spawn_blocking(move || {
        check_path(&path)?;
        Backup::read(&path)
    })
    .await
    .map_err(|_| INVALID)??;
    let apps = if backup.rules.is_empty() {
        vec![]
    } else {
        selection::applications(app.clone()).await
    };
    let mutations = app.state::<SettingsMutationState>();
    let revision = mutations.0.lock().await;
    if *revision != expected_revision {
        return Err(CONFLICT.into());
    }
    let plan = Plan::prepare(backup, &current_config(&app).desktop, &apps, *revision);
    let preview = plan.preview();
    *app.state::<Pending>().0.lock().unwrap() = Some(plan);
    Ok(Some(preview))
}

#[tauri::command]
pub(crate) async fn commit_backup(
    app: AppHandle,
    window: WebviewWindow,
    ticket: u64,
) -> Result<(), String> {
    check_window(&window)?;
    let mutations = app.state::<SettingsMutationState>();
    let mut revision = mutations.0.lock().await;
    let plan = app
        .state::<Pending>()
        .0
        .lock()
        .unwrap()
        .take_if(|p| p.ticket == ticket)
        .ok_or(CONFLICT)?;
    let updated = plan.apply(
        &app.state::<ConfigState>(),
        &app.state::<ProfilesState>(),
        &mut revision,
    )?;
    publish_config_update(&app, &updated);
    Ok(())
}

#[tauri::command]
pub(crate) fn cancel_backup(
    window: WebviewWindow,
    pending: State<'_, Pending>,
    ticket: u64,
) -> Result<(), String> {
    check_window(&window)?;
    pending.0.lock().unwrap().take_if(|p| p.ticket == ticket);
    Ok(())
}
