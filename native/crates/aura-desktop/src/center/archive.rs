//! Only the storage worker sees raw history records. No endpoint, process
//! command, credential, error detail or replay authority is projected to Rune.
use super::{PROFILES, store};
use aura_runtime::{
    StartupLoadIssues,
    config::{AppConfig, Provider},
    desktop,
    history::{TranslationHistoryStatus, TranslationHistoryStore},
    profiles::{DEFAULT_PROFILE_ID, TranslationProfilesStore},
    recovery::{Pending, Target},
};

pub(super) const STALE: &str = "记录或配置已变更，请取消后重试。";
pub(super) const UNAVAILABLE: &str = "无法加载近期翻译记录。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Open,
    Leave,
    Copy(usize),
    Inspect(usize),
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
}

#[derive(Default)]
pub(super) struct View {
    pub records: Vec<Record>,
    pub failed: bool,
    pub repairable: bool,
    pub routes: Option<[bool; 2]>,
    pub backup: Option<String>,
}

#[derive(Default)]
pub(super) struct Archive {
    examples: bool,
    store: Option<TranslationHistoryStore>,
    ids: Vec<String>,
    pending: Pending,
}
impl Archive {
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
        if action == Action::Open {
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
            Action::Inspect(i) | Action::Copy(i) => {
                let entry = h.for_replay(id(i)?).ok_or(STALE)?;
                if matches!(action, Action::Copy(_)) {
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
                } else {
                    // This is a read-only check, never a grant. A sender must
                    // separately revalidate and authorize the actual request.
                    let permitted = |c: &AppConfig| {
                        desktop::validate_model(&c.desktop, &c.model).is_ok()
                            && desktop::validate(&c.desktop, &c.provider, &c.api_base_url).is_ok()
                            && (c.provider != Provider::Mcp
                                || (!c.api_base_url.starts_with("stdio:")
                                    && c.recipe.approved == c.api_base_url))
                    };
                    let mut original = config.clone();
                    let valid =
                        aura_runtime::resolve_history_profile(&mut original, &entry, profiles)
                            .is_ok()
                            && permitted(&original);
                    view.routes = Some([valid, permitted(config)]);
                }
                // Copy and inspection refer to the already displayed snapshot.
                // Do not reindex it as other records age out during the check.
                return Ok(view);
            }
            Action::Open | Action::Leave | Action::Repair => {}
        }
        self.ids.clear();
        for entry in h.list() {
            self.ids.push(entry.id);
            let profile_id = entry.profile_id.as_deref().unwrap_or(DEFAULT_PROFILE_ID);
            let profile = profiles
                .profiles
                .iter()
                .find(|p| p.id == profile_id)
                .map(|p| p.name.clone());
            let success = entry.status == TranslationHistoryStatus::Success;
            view.records.push(Record {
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
