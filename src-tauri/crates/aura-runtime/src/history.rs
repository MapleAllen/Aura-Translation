use crate::config::{read_json, write_json, AppConfig, Provider};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY_ENTRIES: usize = 50;
pub const WRITE_WARNING: &str = "翻译已完成，但本次历史未保存。请先复制译文。";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranslationHistoryStatus {
    Success,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationHistoryEntry {
    pub id: String,
    pub source_text: String,
    pub translated_text: String,
    pub error_message: Option<String>,
    pub source_lang: String,
    pub target_lang: String,
    pub provider: Provider,
    pub model: String,
    #[serde(default)]
    pub api_base_url: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdio_binding: Option<String>,
    #[serde(default)]
    pub usage: Option<TranslationUsage>,
    pub status: TranslationHistoryStatus,
    pub created_at_ms: u64,
}

impl TranslationHistoryEntry {
    pub fn replay_endpoint(&self) -> &str {
        if self.api_base_url.trim().is_empty() {
            self.provider.default_base_url()
        } else {
            self.provider.canonical_base_url(&self.api_base_url)
        }
    }
}

pub fn stdio_binding(config: &AppConfig) -> Option<String> {
    if config.provider != Provider::Mcp || !config.api_base_url.starts_with("stdio:") {
        return None;
    }
    let binding = serde_json::to_vec(&(
        &config.api_base_url,
        &config.model,
        &config.recipe.args,
        &config.recipe.env_name,
    ))
    .expect("string tuples serialize to JSON");
    Some(format!("v1:{:x}", Sha256::digest(binding)))
}

pub fn verify_stdio_binding(config: &AppConfig, expected: Option<&str>) -> Result<(), String> {
    if expected != stdio_binding(config).as_deref() {
        return Err("无法核实原程序，请检查启动参数后选择当前方案重译".into());
    }
    Ok(())
}

pub struct TranslationHistoryStore {
    entries: Vec<TranslationHistoryEntry>,
    path: Option<PathBuf>,
    keep: usize,
    days: u64,
    recording: bool,
    load_error: Option<String>,
}

impl TranslationHistoryStore {
    /// For explicit development trials. Retention and replay checks are the
    /// same, but there is no backing file to read or write.
    pub fn in_memory() -> Self {
        Self {
            entries: vec![],
            path: None,
            keep: MAX_HISTORY_ENTRIES,
            days: 0,
            recording: true,
            load_error: None,
        }
    }
    pub fn load_with_issues() -> (Self, Vec<String>) {
        Self::load_from_path(history_path())
    }

    fn load_from_path(path: PathBuf) -> (Self, Vec<String>) {
        let (entries, load_error) = match read_json(&path) {
            Ok(Some(entries)) => (entries, None),
            Ok(None) => (vec![], None),
            Err(error) => (vec![], Some(error)),
        };
        let issues = load_error.iter().cloned().collect();
        (
            Self {
                entries,
                path: Some(path),
                keep: MAX_HISTORY_ENTRIES,
                days: 0,
                recording: true,
                load_error,
            },
            issues,
        )
    }

    pub(crate) fn recovered(&mut self, p: &crate::desktop::Preferences) -> Result<(), String> {
        self.entries.clear();
        self.load_error = None;
        self.set_policy(p).map(|_| ())
    }

    pub fn set_policy(&mut self, p: &crate::desktop::Preferences) -> Result<bool, String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        // Incognito stops new records. Hidden retention controls must not
        // implicitly delete existing history, including after a restart.
        if !p.records(false) {
            self.recording = false;
            self.keep = usize::MAX;
            self.days = 0;
            return Ok(false);
        }
        let keep = p.keep.clamp(1, 100);
        let retained = self.retained(keep, p.days).collect::<Vec<_>>();
        let pruned = retained.len() != self.entries.len();
        if pruned {
            self.save_entries(&retained)?;
            self.entries = retained.into_iter().cloned().collect();
        }
        self.keep = keep;
        self.days = p.days;
        self.recording = true;
        Ok(pruned)
    }

    fn retained(&self, keep: usize, days: u64) -> impl Iterator<Item = &TranslationHistoryEntry> {
        let cutoff = if days == 0 {
            0
        } else {
            current_timestamp_ms().saturating_sub(days.saturating_mul(86_400_000))
        };
        self.entries
            .iter()
            .filter(move |e| e.created_at_ms >= cutoff)
            .take(keep)
    }

    pub fn list(&self) -> Vec<TranslationHistoryEntry> {
        self.retained(self.keep, self.days)
            .map(|entry| TranslationHistoryEntry {
                api_base_url: entry.replay_endpoint().to_owned(),
                ..entry.clone()
            })
            .collect()
    }

    /// Build a read-only management view. Unlike set_policy, opening a page
    /// must never compact the backing file. A new view is loaded for each visit.
    pub fn review(&mut self, prefs: &crate::desktop::Preferences) -> Result<(), String> {
        if self.load_error.is_some() {
            return Err("无法加载近期翻译记录。".into());
        }
        self.recording = prefs.records(false);
        (self.keep, self.days) = if self.recording {
            (prefs.keep.clamp(1, 100), prefs.days)
        } else {
            (usize::MAX, 0)
        };
        Ok(())
    }

    /// Delete exactly the reviewed record, or the complete reviewed file on
    /// explicit confirmation. Retention-hidden rows survive a single deletion.
    /// Recheck the entire file, including other entries, before every replace.
    pub fn remove_reviewed(&mut self, id: Option<&str>) -> Result<(), String> {
        const STALE: &str = "记录或配置已变更，请取消后重试。";
        if self.load_error.is_some() {
            return Err(STALE.into());
        }
        if let Some(id) = id {
            if id.trim().is_empty()
                || self.entries.iter().filter(|e| e.id == id).count() != 1
                || self.for_replay(id).is_none()
            {
                return Err(STALE.into());
            }
        }
        let remaining: Vec<_> = self
            .entries
            .iter()
            .filter(|e| id.is_some_and(|id| e.id != id))
            .collect();
        if let Some(path) = &self.path {
            let mut changed = false;
            crate::config::write_json_checked(path, &remaining, || {
                if read_json::<Vec<TranslationHistoryEntry>>(path)
                    .ok()
                    .flatten()
                    .as_ref()
                    != Some(&self.entries)
                {
                    changed = true;
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                Ok(())
            })
            .map_err(|_| {
                if changed {
                    STALE
                } else {
                    "无法更新历史记录。"
                }
            })?;
        }
        self.entries.retain(|e| id.is_some_and(|id| e.id != id));
        Ok(())
    }

    pub fn record_success(
        &mut self,
        source_text: &str,
        translated_text: &str,
        source_lang: &str,
        target_lang: &str,
        config: &AppConfig,
        usage: Option<TranslationUsage>,
    ) -> Result<(), &'static str> {
        self.insert_entry(TranslationHistoryEntry {
            id: next_history_id(),
            source_text: source_text.to_string(),
            translated_text: translated_text.to_string(),
            error_message: None,
            source_lang: source_lang.to_string(),
            target_lang: target_lang.to_string(),
            provider: config.provider.clone(),
            model: config.model.clone(),
            api_base_url: config
                .provider
                .canonical_base_url(&config.api_base_url)
                .to_owned(),
            profile_id: Some(config.active_profile_id.clone()),
            stdio_binding: stdio_binding(config),
            usage,
            status: TranslationHistoryStatus::Success,
            created_at_ms: current_timestamp_ms(),
        })
        .map_err(|_| WRITE_WARNING)
    }

    pub fn find(&self, entry_id: &str) -> Option<TranslationHistoryEntry> {
        self.retained(self.keep, self.days)
            .find(|entry| entry.id == entry_id)
            .cloned()
    }

    /// A history preview can stay open while the backing file is removed or
    /// replaced. Do not authorize a send from a stale or ambiguous record.
    pub fn for_replay(&self, id: &str) -> Option<TranslationHistoryEntry> {
        let mut matching = self.retained(self.keep, self.days).filter(|e| e.id == id);
        let entry = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        if let Some(path) = &self.path {
            let entries = read_json::<Vec<TranslationHistoryEntry>>(path).ok()??;
            let mut saved = entries.iter().filter(|e| e.id == id);
            if saved.next() != Some(entry) || saved.next().is_some() {
                return None;
            }
        }
        Some(entry.clone())
    }

    pub fn translation_for_copy(&self, entry_id: &str) -> Result<String, String> {
        self.retained(self.keep, self.days)
            .find(|e| e.id == entry_id && !e.translated_text.is_empty())
            .map(|e| e.translated_text.clone())
            .ok_or_else(|| "没有可复制的历史译文".into())
    }

    pub fn delete(&mut self, entry_id: &str) -> Result<Vec<TranslationHistoryEntry>, String> {
        let remaining = self
            .retained(self.keep, self.days)
            .filter(|entry| entry.id != entry_id)
            .collect::<Vec<_>>();
        self.save_entries(&remaining)?;
        self.entries = remaining.into_iter().cloned().collect();
        Ok(self.list())
    }

    pub fn clear(&mut self) -> Result<Vec<TranslationHistoryEntry>, String> {
        self.save_entries(&[])?;
        self.entries.clear();
        Ok(Vec::new())
    }

    fn insert_entry(&mut self, entry: TranslationHistoryEntry) -> Result<(), String> {
        if !self.recording {
            return Ok(());
        }
        let entries = std::iter::once(&entry)
            .chain(self.retained(self.keep - 1, self.days))
            .collect::<Vec<_>>();
        self.save_entries(&entries)?;
        self.entries = entries.into_iter().cloned().collect();
        Ok(())
    }

    fn save_entries(&self, entries: &[&TranslationHistoryEntry]) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        // A file can also become unreadable after startup. Leave it intact
        // for the explicit backup and recovery flow on the next launch.
        let Some(path) = &self.path else {
            return Ok(());
        };
        read_json::<Vec<TranslationHistoryEntry>>(path)?;
        write_json(path, &entries)
    }
}

pub(crate) fn history_path() -> PathBuf {
    crate::config::settings_dir().join("history.json")
}

fn current_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn next_history_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("history-{}-{}", current_timestamp_ms(), sequence)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct HistoryFixture {
        path: PathBuf,
    }

    impl HistoryFixture {
        fn new() -> Self {
            let directory = crate::config::settings_dir().join(format!(
                "aura-history-test-{}-{}",
                std::process::id(),
                next_history_id()
            ));
            fs::create_dir(&directory).expect("create isolated history directory");
            Self {
                path: directory.join("history.json"),
            }
        }

        fn load(&self) -> TranslationHistoryStore {
            let (store, issues) = TranslationHistoryStore::load_from_path(self.path.clone());
            assert!(issues.is_empty(), "{issues:?}");
            store
        }
    }

    impl Drop for HistoryFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.path.parent().unwrap());
        }
    }

    fn record_sample(
        store: &mut TranslationHistoryStore,
        index: usize,
    ) -> Result<(), &'static str> {
        store.record_success(
            &format!("source {index}"),
            &format!("translated {index}"),
            "auto",
            "Chinese",
            &AppConfig::default(),
            None,
        )
    }

    fn stdio_config() -> crate::config::AppConfig {
        let mut config = crate::config::AppConfig {
            provider: Provider::Mcp,
            api_base_url: "stdio:node".into(),
            model: "translate".into(),
            api_key_storage: crate::config::ApiKeyStorage::PlaintextFallback,
            api_key: "synthetic-private-value".into(),
            ..Default::default()
        };
        config.recipe.approved = config.api_base_url.clone();
        config.recipe.args = vec!["a.js".into(), "--private=synthetic".into()];
        config.recipe.env_name = "FIXTURE_CREDENTIAL".into();
        config
    }

    #[test]
    fn reviewing_does_not_prune_and_deleting_one_preserves_hidden_rows() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        record_sample(&mut store, 2).unwrap();
        let before = fs::read(&fixture.path).unwrap();
        let mut prefs = crate::desktop::Preferences {
            keep: 1,
            ..Default::default()
        };
        store.review(&prefs).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        let id = store.list()[0].id.clone();
        store.remove_reviewed(Some(&id)).unwrap();
        assert_eq!(fixture.load().list()[0].source_text, "source 1");
        prefs.history = "none".into();
        store.review(&prefs).unwrap();
        assert_eq!(store.list().len(), 1);
        store.remove_reviewed(None).unwrap();
        assert!(fixture.load().list().is_empty());
    }

    #[test]
    fn reviewed_deletion_never_erases_an_unseen_write_or_an_ambiguous_id() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        let entry = store.list().pop().unwrap();
        let mut other = fixture.load();
        record_sample(&mut other, 2).unwrap();
        let before = fs::read(&fixture.path).unwrap();
        assert!(store.remove_reviewed(Some(&entry.id)).is_err());
        assert!(store.remove_reviewed(None).is_err());
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        write_json(&fixture.path, &[&entry, &entry]).unwrap();
        assert!(fixture.load().remove_reviewed(Some(&entry.id)).is_err());
        assert_eq!(fixture.load().list().len(), 2);
        fs::remove_file(&fixture.path).unwrap();
        assert!(store.remove_reviewed(None).is_err());
        assert!(!fixture.path.exists());
    }

    #[test]
    fn replay_refuses_removed_replaced_and_duplicate_records() {
        let fixture = HistoryFixture::new();
        let mut h = fixture.load();
        record_sample(&mut h, 1).unwrap();
        let entry = h.list().pop().unwrap();
        assert_eq!(h.for_replay(&entry.id).as_ref(), Some(&entry));
        let mut other = entry.clone();
        other.source_text.push('!');
        write_json(&fixture.path, &vec![other]).unwrap();
        assert!(h.for_replay(&entry.id).is_none());
        write_json(&fixture.path, &vec![entry.clone(), entry.clone()]).unwrap();
        assert!(h.for_replay(&entry.id).is_none());
        fs::remove_file(&fixture.path).unwrap();
        assert!(h.for_replay(&entry.id).is_none());
    }

    #[test]
    fn memory_history_replays_only_retained_records_and_never_writes_a_file() {
        let mut h = TranslationHistoryStore::in_memory();
        let prefs = crate::desktop::Preferences {
            keep: 2,
            ..Default::default()
        };
        h.set_policy(&prefs).unwrap();
        for n in 0..3 {
            record_sample(&mut h, n).unwrap();
        }
        assert_eq!(h.list().len(), 2);
        let id = h.list()[0].id.clone();
        assert_eq!(h.for_replay(&id).unwrap().source_text, "source 2");
        assert_eq!(h.delete(&id).unwrap().len(), 1);
        assert!(h.for_replay(&id).is_none());
        assert!(h.clear().unwrap().is_empty());
        assert!(!history_path().exists());
    }

    fn original_replay(
        entry: &TranslationHistoryEntry,
        config: &crate::config::AppConfig,
    ) -> Result<(), String> {
        let profiles = crate::profiles::TranslationProfilesStore {
            profiles: vec![crate::profiles::TranslationProfile::from_config(
                "default", "fixture", config,
            )],
            ..Default::default()
        };
        crate::apply_history_profile(&mut Default::default(), entry, &profiles)
    }

    #[test]
    fn stdio_history_without_a_verified_launch_binding_cannot_replay() {
        let config = stdio_config();
        let entry: TranslationHistoryEntry = serde_json::from_value(serde_json::json!({
            "id": "legacy", "profile_id": "default", "provider": "mcp",
            "api_base_url": "stdio:node", "model": "translate",
            "source_text": "sample", "translated_text": "示例",
            "source_lang": "English", "target_lang": "Chinese",
            "created_at_ms": 1, "status": "success"
        }))
        .unwrap();
        assert!(original_replay(&entry, &config).is_err());
    }

    #[test]
    fn stdio_history_binds_the_launch_without_storing_parameters_or_credentials() {
        let fixture = HistoryFixture::new();
        let config = stdio_config();
        fixture
            .load()
            .record_success("sample", "示例", "English", "Chinese", &config, None)
            .unwrap();
        let saved = fs::read_to_string(&fixture.path).unwrap();
        for private in ["a.js", "synthetic", "FIXTURE_CREDENTIAL", "api_key"] {
            assert!(!saved.contains(private));
        }
        let entry = fixture.load().list().pop().unwrap();
        assert_eq!(
            entry.stdio_binding.as_deref(),
            Some("v1:8a0a687c77ad721602b14546f579f088a932823126124a54553bd507be117bf7")
        );
        let approval = crate::ReplayDestination {
            active_profile_id: config.active_profile_id.clone(),
            api_base_url: config.api_base_url.clone(),
            provider: Provider::Mcp,
            model: config.model.clone(),
            stdio_binding: entry.stdio_binding.clone(),
        };
        original_replay(&entry, &config).unwrap();
        approval.check(&config).unwrap();
        for change in 0..4 {
            let mut changed = config.clone();
            match change {
                0 => changed.recipe.args[0] = "b.js".into(),
                1 => changed.recipe.args.reverse(),
                2 => changed.recipe.args = vec!["a.js --private=synthetic".into()],
                _ => changed.recipe.env_name = "OTHER".into(),
            }
            assert!(original_replay(&entry, &changed).is_err());
            assert!(approval.check(&changed).is_err());
        }
    }

    #[test]
    fn older_entries_without_retry_metadata_remain_readable() {
        let entry: TranslationHistoryEntry = serde_json::from_str(
            r#"{
                "id":"history-legacy",
                "source_text":"hello",
                "translated_text":"你好",
                "error_message":null,
                "source_lang":"English",
                "target_lang":"Chinese",
                "provider":"deepseek",
                "model":"deepseek-chat",
                "usage":null,
                "status":"success",
                "created_at_ms":1
            }"#,
        )
        .expect("legacy history entry should deserialize");

        assert!(entry.api_base_url.is_empty());
        assert_eq!(entry.profile_id, None);
    }

    #[test]
    fn legacy_history_lists_the_exact_endpoint_used_by_original_replay() {
        let fixture = HistoryFixture::new();
        let bytes = br#"[{
            "id":"legacy", "source_text":"sample", "translated_text":"result",
            "source_lang":"English", "target_lang":"Chinese", "provider":"deepseek",
            "model":"deepseek-chat", "status":"success", "created_at_ms":1
        }]"#;
        fs::write(&fixture.path, bytes).unwrap();
        let store = fixture.load();
        let entry = store.find("legacy").unwrap();
        let mut config = AppConfig {
            api_key_storage: crate::config::ApiKeyStorage::PlaintextFallback,
            ..Default::default()
        };
        let profiles = crate::profiles::TranslationProfilesStore {
            profiles: vec![crate::profiles::TranslationProfile::from_config(
                "default", "fixture", &config,
            )],
            ..Default::default()
        };
        crate::apply_history_profile(&mut config, &entry, &profiles).unwrap();
        assert_eq!(config.api_base_url, "https://api.deepseek.com");
        assert_eq!(store.list()[0].api_base_url, config.api_base_url);
        config.desktop.local_only = true;
        assert!(crate::apply_history_profile(&mut config, &entry, &profiles).is_err());
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    }

    #[test]
    fn records_entries_newest_first_and_prunes_to_limit() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();

        for index in 0..55 {
            record_sample(&mut store, index).expect("history record should succeed");
        }

        let entries = store.list();
        assert_eq!(entries.len(), MAX_HISTORY_ENTRIES);
        assert_eq!(entries.first().unwrap().source_text, "source 54");
        assert_eq!(entries.last().unwrap().source_text, "source 5");
        assert_eq!(fixture.load().list(), entries);
    }

    #[test]
    fn loading_large_history_keeps_the_first_fifty_without_rewriting_the_file() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 0).unwrap();
        let template = store.list().pop().unwrap();
        let entries = (0..MAX_HISTORY_ENTRIES + 5)
            .map(|index| TranslationHistoryEntry {
                id: format!("imported-{index}"),
                source_text: format!("Original text {index}\n\n😃 "),
                translated_text: format!("译文 {index}\n\n "),
                created_at_ms: index as u64,
                ..template.clone()
            })
            .collect::<Vec<_>>();
        let original_file = serde_json::to_vec_pretty(&entries).unwrap();
        fs::write(&fixture.path, &original_file).unwrap();

        assert_eq!(fixture.load().list(), entries[..MAX_HISTORY_ENTRIES]);
        assert_eq!(fs::read(&fixture.path).unwrap(), original_file);
    }

    #[test]
    fn stale_history_ids_cannot_copy_deleted_cleared_or_evicted_translations() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        let translation = "Hello 📖\nثم أرسل النتيجة.";
        store
            .record_success(
                "hello",
                translation,
                "auto",
                "Arabic",
                &AppConfig::default(),
                None,
            )
            .unwrap();
        let first = store.list()[0].id.clone();
        record_sample(&mut store, 2).unwrap();
        let second = store.list()[0].id.clone();
        assert_eq!(store.translation_for_copy(&first).unwrap(), translation);
        store.delete(&first).unwrap();
        assert!(store.translation_for_copy(&first).is_err());
        assert_eq!(store.translation_for_copy(&second).unwrap(), "translated 2");
        let policy = crate::desktop::Preferences {
            keep: 1,
            ..Default::default()
        };
        store.set_policy(&policy).unwrap();
        record_sample(&mut store, 3).unwrap();
        assert!(store.translation_for_copy(&second).is_err());
        let third = store.list()[0].id.clone();
        store.clear().unwrap();
        assert!(store.translation_for_copy(&third).is_err());
    }

    #[test]
    fn history_write_failure_is_safe_to_report_and_recovers_on_the_next_save() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        let before = fs::read(&fixture.path).unwrap();
        let entries = store.list();
        #[cfg(windows)]
        let locked = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ.0)
                .open(&fixture.path)
                .unwrap()
        };
        #[cfg(not(windows))]
        {
            store.path = Some(fixture.path.with_extension("blocked"));
            fs::create_dir(store.path.as_ref().unwrap()).unwrap();
        }
        let config = AppConfig {
            api_key: "synthetic-private-value".into(),
            ..Default::default()
        };
        let result = store.record_success(
            "synthetic source",
            "synthetic result",
            "auto",
            "Chinese",
            &config,
            None,
        );
        assert_eq!(store.list(), entries);
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        assert_eq!(
            result.unwrap_err(),
            "翻译已完成，但本次历史未保存。请先复制译文。"
        );
        let private = crate::desktop::Preferences {
            history: "none".into(),
            ..Default::default()
        };
        store.set_policy(&private).unwrap();
        record_sample(&mut store, 2).unwrap();
        assert_eq!(store.list(), entries);
        #[cfg(windows)]
        drop(locked);
        let mut store = fixture.load();
        record_sample(&mut store, 3).unwrap();
        assert_eq!(fixture.load().list().len(), 2);
    }

    #[test]
    fn failed_writes_preserve_history_in_memory_and_on_disk() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        for index in 0..MAX_HISTORY_ENTRIES {
            record_sample(&mut store, index).unwrap();
        }
        let original_entries = store.list();
        let original_file = fs::read(&fixture.path).unwrap();
        let backup_path = fixture.path.with_extension("json.backup");
        fs::rename(&fixture.path, &backup_path).unwrap();
        fs::create_dir(&fixture.path).unwrap();

        let smaller = crate::desktop::Preferences {
            keep: 1,
            days: 7,
            ..Default::default()
        };
        assert!(store.set_policy(&smaller).is_err());
        assert_eq!(store.days, 0);
        assert_eq!(store.list(), original_entries);
        assert!(record_sample(&mut store, MAX_HISTORY_ENTRIES).is_err());
        assert_eq!(store.list(), original_entries);
        assert!(store.delete(&original_entries[0].id).is_err());
        assert_eq!(
            store.translation_for_copy(&original_entries[0].id).unwrap(),
            original_entries[0].translated_text
        );
        assert_eq!(
            store.find(&original_entries[0].id),
            Some(original_entries[0].clone())
        );
        assert!(store.clear().is_err());
        assert_eq!(store.list(), original_entries);

        fs::remove_dir(&fixture.path).unwrap();
        fs::rename(backup_path, &fixture.path).unwrap();
        assert_eq!(fs::read(&fixture.path).unwrap(), original_file);
        assert_eq!(fixture.load().list(), original_entries);
        record_sample(&mut store, MAX_HISTORY_ENTRIES).unwrap();
        assert_eq!(fixture.load().list(), store.list());
    }

    #[test]
    fn deletes_and_clears_entries() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        store
            .insert_entry(TranslationHistoryEntry {
                id: next_history_id(),
                source_text: "hello".into(),
                translated_text: String::new(),
                error_message: Some("Translation failed.".into()),
                source_lang: "English".into(),
                target_lang: "Chinese".into(),
                provider: Provider::OpenRouter,
                model: "mistral".into(),
                api_base_url: "https://openrouter.ai/api".into(),
                profile_id: Some("openrouter".into()),
                stdio_binding: None,
                usage: None,
                status: TranslationHistoryStatus::Error,
                created_at_ms: current_timestamp_ms(),
            })
            .expect("history record should succeed");
        let entry_id = store.list().first().unwrap().id.clone();

        let after_delete = store.delete(&entry_id).expect("delete should succeed");
        assert!(after_delete.is_empty());
        assert!(fixture.load().list().is_empty());

        store
            .record_success(
                "hello",
                "你好",
                "English",
                "Chinese",
                &AppConfig::default(),
                Some(TranslationUsage {
                    prompt_tokens: 12,
                    completion_tokens: 4,
                    total_tokens: 16,
                }),
            )
            .expect("history record should succeed");
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].usage.as_ref().unwrap().total_tokens, 16);
        assert!(store.clear().expect("clear should succeed").is_empty());
        assert!(fixture.load().list().is_empty());
    }

    #[test]
    fn history_damaged_during_use_is_not_overwritten_before_recovery() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        let id = store.list()[0].id.clone();
        let broken = b"[{\"source\":\"private-value\",";
        fs::write(&fixture.path, broken).unwrap();
        assert!(record_sample(&mut store, 2).is_err());
        assert!(store.delete(&id).is_err());
        assert!(store.clear().is_err());
        assert_eq!(store.list()[0].id, id);
        assert_eq!(fs::read(&fixture.path).unwrap(), broken);
    }

    #[test]
    fn unreadable_history_blocks_mutations_without_exposing_input() {
        let fixture = HistoryFixture::new();
        let data = r#"[{"status":"private-value"}]"#;
        fs::write(&fixture.path, data).unwrap();
        let (mut store, issues) = TranslationHistoryStore::load_from_path(fixture.path.clone());
        assert_eq!(issues.len(), 1);
        assert!(!issues[0].contains("private-value"));
        assert!(record_sample(&mut store, 1).is_err());
        assert!(store.clear().is_err());
        assert!(store.delete("1").is_err());
        assert!(store.set_policy(&Default::default()).is_err());
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), data);
    }

    #[test]
    fn retention_filters_before_capacity_and_expires_during_use() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        let template = store.list().pop().unwrap();
        let entries: Vec<_> = (0..102)
            .map(|index| TranslationHistoryEntry {
                id: index.to_string(),
                created_at_ms: if index == 0 {
                    1
                } else {
                    template.created_at_ms
                },
                ..template.clone()
            })
            .collect();
        write_json(&fixture.path, &entries).unwrap();
        let mut store = fixture.load();
        let mut policy = crate::desktop::Preferences {
            keep: 100,
            days: 7,
            ..Default::default()
        };
        store.set_policy(&policy).unwrap();
        assert_eq!(store.list(), entries[1..101]);
        assert!(store.find("0").is_none());
        assert!(store.find("101").is_none());
        store.entries[0].created_at_ms = 1;
        assert!(store.find("1").is_none());
        assert_eq!(store.list().len(), 99);
        record_sample(&mut store, 2).unwrap();
        let mut restored = fixture.load();
        policy.days = 0;
        restored.set_policy(&policy).unwrap();
        assert_eq!(restored.list(), store.list());
        policy.keep = 20;
        restored.set_policy(&policy).unwrap();
        assert_eq!(fixture.load().list(), store.list()[..20]);
    }

    #[test]
    fn incognito_retains_existing_entries_until_explicit_clear() {
        let fixture = HistoryFixture::new();
        let mut store = fixture.load();
        record_sample(&mut store, 1).unwrap();
        record_sample(&mut store, 2).unwrap();
        let before = fs::read(&fixture.path).unwrap();
        let policy = crate::desktop::Preferences {
            history: "none".into(),
            keep: 1,
            days: 1,
            ..Default::default()
        };
        store.set_policy(&policy).unwrap();
        record_sample(&mut store, 3).unwrap();
        assert_eq!(store.list().len(), 2);
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        store.clear().unwrap();
        assert!(fixture.load().list().is_empty());
        store.set_policy(&Default::default()).unwrap();
        record_sample(&mut store, 4).unwrap();
        assert_eq!(fixture.load().list().len(), 1);
    }
}
