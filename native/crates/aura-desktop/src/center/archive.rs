//! Only the storage worker sees raw history records. No endpoint, process
//! command, credential, error detail or replay authority is projected to Rune.
use super::{PROFILES, store};
use aura_runtime::{
    StartupLoadIssues,
    config::AppConfig,
    history::{TranslationHistoryStatus, TranslationHistoryStore},
    profiles::{DEFAULT_PROFILE_ID, TranslationProfilesStore},
    recovery::{Pending, Target},
};

pub(super) const STALE: &str = "记录或配置已变更，请取消后重试。";
pub(super) const UNAVAILABLE: &str = "无法加载近期翻译记录。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Open,
    AfterReplay(usize),
    Leave,
    Copy(usize),
    Delete(usize),
    Clear,
    Repair,
}

pub(super) struct Record {
    pub source: String,
    pub result: String,
    pub from: String,
    pub to: String,
    pub profile: Option<String>,
    pub service: String,
    pub success: bool,
    pub created: u64,
    pub reroute: bool,
}
fn reroute(entry: &crate::editor::Entry, c: &AppConfig) -> bool {
    entry.provider != c.provider
        || entry.model != c.model
        || entry.replay_endpoint() != c.provider.canonical_base_url(&c.api_base_url)
        || aura_runtime::history::verify_stdio_binding(c, entry.stdio_binding.as_deref()).is_err()
}

#[derive(Default)]
pub(super) struct View {
    pub records: Vec<Record>,
    pub failed: bool,
    pub repairable: bool,
    pub backup: Option<String>,
    pub previous: Option<usize>,
}

#[derive(Default)]
pub(super) struct Archive {
    examples: bool,
    store: Option<TranslationHistoryStore>,
    ids: Vec<String>,
    pending: Pending,
}
impl Archive {
    pub fn replay(
        &self,
        index: usize,
        confirmed: bool,
        config: &AppConfig,
    ) -> Result<crate::editor::Entry, &'static str> {
        let id = self
            .ids
            .get(index)
            .filter(|v| !v.trim().is_empty())
            .ok_or(STALE)?;
        let entry = self
            .store
            .as_ref()
            .and_then(|h| h.for_replay(id))
            .ok_or(STALE)?;
        if self.examples || (reroute(&entry, config) && !confirmed) {
            return Err(STALE);
        }
        Ok(entry)
    }
    pub fn examples(profiles: &TranslationProfilesStore) -> Self {
        let mut h = TranslationHistoryStore::in_memory();
        for (example, profile) in PROFILES.iter().zip(&profiles.profiles).rev() {
            let mut cfg = AppConfig::default();
            profile.apply_to_config(&mut cfg);
            h.record_success(
                example.original,
                example.result,
                example.from,
                example.to,
                &cfg,
                None,
            )
            .expect("in-memory history");
        }
        Self {
            examples: true,
            store: Some(h),
            ..Default::default()
        }
    }
    fn open(&mut self) {
        if self.examples {
            return;
        }
        let (store, issues) = TranslationHistoryStore::load_with_issues();
        self.pending = Pending::startup(&StartupLoadIssues {
            history: issues,
            ..Default::default()
        });
        self.store = Some(store);
        self.ids.clear();
    }
    pub fn apply(
        &mut self,
        action: Action,
        config: &AppConfig,
        profiles: &TranslationProfilesStore,
    ) -> Result<View, &'static str> {
        if action == Action::Leave {
            if !self.examples {
                *self = Self::default();
            }
            return Ok(View::default());
        }
        let previous = if let Action::AfterReplay(i) = action {
            self.ids.get(i).cloned()
        } else {
            None
        };
        if matches!(action, Action::Open | Action::AfterReplay(_)) {
            self.open();
        }
        let h = self.store.as_mut().ok_or(STALE)?;
        let mut view = View::default();
        if action == Action::Repair {
            if self.examples {
                return Err(STALE);
            }
            let backup = self
                .pending
                .repair(
                    Target::History,
                    &mut config.clone(),
                    &mut profiles.clone(),
                    h,
                )
                .map_err(|err| {
                    if err == "recovery_changed" {
                        STALE
                    } else {
                        "未能修复文件。请检查数据目录的写入权限和可用空间后重试。"
                    }
                })?;
            view.backup = Some(backup);
        }
        if h.review(&config.desktop).is_err() {
            view.failed = true;
            view.repairable = self.pending.files().contains(&Target::History);
            return Ok(view);
        }
        let id = |i: usize| {
            self.ids
                .get(i)
                .filter(|v| !v.trim().is_empty())
                .map(String::as_str)
                .ok_or(STALE)
        };
        match action {
            Action::Delete(_) | Action::Clear => {
                let selected = if let Action::Delete(i) = action {
                    Some(id(i)?)
                } else {
                    None
                };
                h.remove_reviewed(selected).map_err(|e| {
                    if e == STALE {
                        STALE
                    } else {
                        "无法更新历史记录。"
                    }
                })?;
            }
            Action::Copy(i) => {
                let entry = h.for_replay(id(i)?).ok_or(STALE)?;
                if self.examples
                    || entry.status != TranslationHistoryStatus::Success
                    || entry.translated_text.is_empty()
                {
                    return Err("没有可复制的历史译文");
                }
                rune::clipboard::clipboard_write_formats(
                    rune::ClipboardOffer::new().text(entry.translated_text),
                )
                .map_err(|_| "复制失败")?;
                // Do not reindex it as other records age out during the check.
                return Ok(view);
            }
            Action::Open | Action::AfterReplay(_) | Action::Leave | Action::Repair => {}
        }
        self.ids.clear();
        for entry in h.list() {
            if previous.as_ref() == Some(&entry.id) {
                view.previous = Some(self.ids.len());
            }
            let reroute = reroute(&entry, config);
            self.ids.push(entry.id);
            let profile_id = entry.profile_id.as_deref().unwrap_or(DEFAULT_PROFILE_ID);
            let profile = profiles
                .profiles
                .iter()
                .find(|p| p.id == profile_id)
                .map(|p| p.name.clone());
            let success = entry.status == TranslationHistoryStatus::Success;
            view.records.push(Record {
                reroute,
                source: entry.source_text,
                result: if success {
                    entry.translated_text
                } else {
                    String::new()
                },
                from: entry.source_lang,
                to: entry.target_lang,
                profile,
                created: entry.created_at_ms,
                success,
                service: if self.examples {
                    "DeepSeek Flash".into()
                } else {
                    store::service_label(&entry.provider, &entry.model)
                },
            });
        }
        Ok(view)
    }
}
