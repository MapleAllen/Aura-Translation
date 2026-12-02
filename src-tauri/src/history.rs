use crate::config::Provider;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufWriter, ErrorKind, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY_ENTRIES: usize = 50;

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
    #[serde(default)]
    pub usage: Option<TranslationUsage>,
    pub status: TranslationHistoryStatus,
    pub created_at_ms: u64,
}

pub struct TranslationHistoryStore {
    entries: Vec<TranslationHistoryEntry>,
    path: PathBuf,
}

impl TranslationHistoryStore {
    pub fn load_with_issues() -> (Self, Vec<String>) {
        Self::load_from_path(history_path())
    }

    fn load_from_path(path: PathBuf) -> (Self, Vec<String>) {
        let mut store = Self {
            entries: Vec::new(),
            path,
        };
        let mut issues = Vec::new();
        match fs::read_to_string(&store.path) {
            Ok(content) => match serde_json::from_str::<Vec<TranslationHistoryEntry>>(&content) {
                Ok(mut entries) => {
                    entries.truncate(MAX_HISTORY_ENTRIES);
                    store.entries = entries;
                }
                Err(err) => issues.push(format!(
                    "翻译历史文件 {} 解析失败：{}。Aura 已以空历史状态启动。",
                    store.path.display(),
                    err
                )),
            },
            Err(err) if err.kind() == ErrorKind::NotFound => {
                let _ = store.save_entries(&[]);
            }
            Err(err) => issues.push(format!(
                "翻译历史文件 {} 读取失败：{}。Aura 已以空历史状态启动。",
                store.path.display(),
                err
            )),
        }
        (store, issues)
    }

    pub fn list(&self) -> Vec<TranslationHistoryEntry> {
        self.entries.clone()
    }

    pub fn record_success(
        &mut self,
        source_text: &str,
        translated_text: &str,
        source_lang: &str,
        target_lang: &str,
        provider: &Provider,
        model: &str,
        api_base_url: &str,
        profile_id: Option<&str>,
        usage: Option<TranslationUsage>,
    ) -> Result<(), String> {
        self.insert_entry(TranslationHistoryEntry {
            id: next_history_id(),
            source_text: source_text.to_string(),
            translated_text: translated_text.to_string(),
            error_message: None,
            source_lang: source_lang.to_string(),
            target_lang: target_lang.to_string(),
            provider: provider.clone(),
            model: model.to_string(),
            api_base_url: api_base_url.to_string(),
            profile_id: profile_id.map(str::to_string),
            usage,
            status: TranslationHistoryStatus::Success,
            created_at_ms: current_timestamp_ms(),
        })
    }

    pub fn record_error(
        &mut self,
        source_text: &str,
        error_message: &str,
        source_lang: &str,
        target_lang: &str,
        provider: &Provider,
        model: &str,
        api_base_url: &str,
        profile_id: Option<&str>,
        usage: Option<TranslationUsage>,
    ) -> Result<(), String> {
        self.insert_entry(TranslationHistoryEntry {
            id: next_history_id(),
            source_text: source_text.to_string(),
            translated_text: String::new(),
            error_message: Some(error_message.to_string()),
            source_lang: source_lang.to_string(),
            target_lang: target_lang.to_string(),
            provider: provider.clone(),
            model: model.to_string(),
            api_base_url: api_base_url.to_string(),
            profile_id: profile_id.map(str::to_string),
            usage,
            status: TranslationHistoryStatus::Error,
            created_at_ms: current_timestamp_ms(),
        })
    }

    pub fn find(&self, entry_id: &str) -> Option<TranslationHistoryEntry> {
        self.entries
            .iter()
            .find(|entry| entry.id == entry_id)
            .cloned()
    }

    pub fn delete(&mut self, entry_id: &str) -> Result<Vec<TranslationHistoryEntry>, String> {
        let remaining = self
            .entries
            .iter()
            .filter(|entry| entry.id != entry_id)
            .collect::<Vec<_>>();
        self.save_entries(&remaining)?;
        self.entries.retain(|entry| entry.id != entry_id);
        Ok(self.list())
    }

    pub fn clear(&mut self) -> Result<Vec<TranslationHistoryEntry>, String> {
        self.save_entries(&[])?;
        self.entries.clear();
        Ok(Vec::new())
    }

    fn insert_entry(&mut self, entry: TranslationHistoryEntry) -> Result<(), String> {
        let entries = std::iter::once(&entry)
            .chain(self.entries.iter())
            .take(MAX_HISTORY_ENTRIES)
            .collect::<Vec<_>>();
        self.save_entries(&entries)?;
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_HISTORY_ENTRIES);
        Ok(())
    }

    fn save_entries(&self, entries: &[&TranslationHistoryEntry]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let tmp_path = self.path.with_extension("json.tmp");
        let mut file = BufWriter::new(fs::File::create(&tmp_path).map_err(|err| err.to_string())?);
        serde_json::to_writer_pretty(&mut file, entries).map_err(|err| err.to_string())?;
        file.flush().map_err(|err| err.to_string())?;
        drop(file);
        fs::rename(&tmp_path, &self.path).map_err(|err| err.to_string())?;
        Ok(())
    }
}

fn history_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("aura-translation")
        .join("history.json")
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
            let directory = std::env::temp_dir().join(format!(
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

    fn record_sample(store: &mut TranslationHistoryStore, index: usize) -> Result<(), String> {
        store.record_success(
            &format!("source {index}"),
            &format!("translated {index}"),
            "auto",
            "Chinese",
            &Provider::DeepSeek,
            "deepseek-chat",
            "https://api.deepseek.com",
            Some("default"),
            None,
        )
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

        assert!(record_sample(&mut store, MAX_HISTORY_ENTRIES).is_err());
        assert_eq!(store.list(), original_entries);
        assert!(store.delete(&original_entries[0].id).is_err());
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
            .record_error(
                "hello",
                "Translation failed.",
                "English",
                "Chinese",
                &Provider::OpenRouter,
                "mistral",
                "https://openrouter.ai/api",
                Some("openrouter"),
                None,
            )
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
                &Provider::DeepSeek,
                "deepseek-chat",
                "https://api.deepseek.com",
                Some("default"),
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
}
