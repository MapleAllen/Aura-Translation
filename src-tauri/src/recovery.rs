use crate::{
    config::{self, AppConfig},
    history::TranslationHistoryStore,
    profiles::TranslationProfilesStore,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Target {
    Config,
    Profiles,
    History,
}

use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, WebviewWindow};

const CHANGED: &str = "recovery_changed";
const FAILED: &str = "recovery_failed";

impl Target {
    fn path(self) -> PathBuf {
        match self {
            Self::Config => AppConfig::config_path(),
            Self::Profiles => crate::profiles::profiles_path(),
            Self::History => crate::history::history_path(),
        }
    }

    fn damaged_bytes(self) -> Option<Vec<u8>> {
        let path = self.path();
        let dir = fs::symlink_metadata(path.parent()?).ok()?;
        let file = fs::symlink_metadata(&path).ok()?;
        if !dir.is_dir() || !file.is_file() {
            return None;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if (dir.file_attributes() | file.file_attributes()) & FILE_ATTRIBUTE_REPARSE_POINT.0
                != 0
            {
                return None;
            }
        }
        let bytes = fs::read(&path).ok()?;
        let invalid = match self {
            Self::Config => serde_json::from_slice::<AppConfig>(&bytes).is_err(),
            Self::Profiles => serde_json::from_slice::<TranslationProfilesStore>(&bytes).is_err(),
            Self::History => {
                serde_json::from_slice::<Vec<crate::history::TranslationHistoryEntry>>(&bytes)
                    .is_err()
            }
        };
        if !invalid {
            return None;
        }
        // Don't offer to discard data from an explicitly versioned newer format.
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            if value.get("version").is_some()
                || value
                    .pointer("/desktop/version")
                    .is_some_and(|v| *v != crate::desktop::Preferences::default().version)
            {
                return None;
            }
        }
        Some(bytes)
    }
}

// Keep the fingerprint on the native side. The UI can only select a damaged
// file observed at startup, never pass a path or specify replacement contents.
#[derive(Default)]
pub(crate) struct Pending(Mutex<BTreeMap<Target, [u8; 32]>>);

impl Pending {
    pub(super) fn startup(issues: &crate::StartupLoadIssues) -> Self {
        let mut pending = BTreeMap::new();
        for (target, errors) in [
            (Target::Config, &issues.config),
            (Target::Profiles, &issues.profiles),
            (Target::History, &issues.history),
        ] {
            if !errors.is_empty() {
                if let Some(data) = target.damaged_bytes() {
                    pending.insert(target, Sha256::digest(&data).into());
                }
            }
        }
        Self(Mutex::new(pending))
    }

    #[cfg(test)]
    fn detect(target: Target) -> Self {
        let mut issues = crate::StartupLoadIssues::default();
        match target {
            Target::Config => &mut issues.config,
            Target::Profiles => &mut issues.profiles,
            Target::History => &mut issues.history,
        }
        .push(FAILED.into());
        Self::startup(&issues)
    }

    pub(super) fn files(&self) -> Vec<Target> {
        self.0.lock().unwrap().keys().copied().collect()
    }

    fn repair(
        &self,
        target: Target,
        config: &mut AppConfig,
        profiles: &mut TranslationProfilesStore,
        history: &mut TranslationHistoryStore,
    ) -> Result<String, String> {
        let mut pending = self.0.lock().unwrap();
        let expected = pending.get(&target).ok_or(CHANGED)?;
        let bytes = target.damaged_bytes().ok_or(CHANGED)?;
        if &<[u8; 32]>::from(Sha256::digest(&bytes)) != expected {
            return Err(CHANGED.into());
        }
        let path = target.path();
        let mut next_config = None;
        let mut next_profiles = None;
        let replacement = match target {
            Target::Config => {
                let mut reset = AppConfig::recovery_defaults();
                if let Some(p) = profiles
                    .find(&profiles.active_profile_id)
                    .or_else(|| profiles.profiles.first().cloned())
                {
                    p.apply_to_config(&mut reset);
                }
                let value = reset.stored_value().map_err(|_| FAILED)?;
                next_config = Some(reset);
                value
            }
            Target::Profiles => {
                // Never persist the temporary fallback from an unreadable config.
                config::read_json::<AppConfig>(&AppConfig::config_path())
                    .map_err(|_| CHANGED)?
                    .ok_or(CHANGED)?;
                let seed = TranslationProfilesStore::seeded(config);
                let value = serde_json::to_value(&seed).map_err(|_| FAILED)?;
                next_profiles = Some(seed);
                value
            }
            Target::History => serde_json::json!([]),
        };
        let name = backup(&path, &bytes).map_err(|_| FAILED)?;
        let mut changed = false;
        config::write_json_checked(&path, &replacement, || {
            if target.damaged_bytes().as_deref() != Some(bytes.as_slice()) {
                changed = true;
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(())
        })
        .map_err(|_| if changed { CHANGED } else { FAILED })?;
        if let Some(reset) = next_config {
            *config = reset;
        }
        if let Some(seed) = next_profiles {
            *profiles = seed;
        }
        if target == Target::History {
            history.recovered(&config.desktop).map_err(|_| FAILED)?;
        }
        pending.remove(&target);
        Ok(name)
    }
}

fn backup(path: &Path, bytes: &[u8]) -> io::Result<String> {
    let timestamp = crate::desktop::now();
    for sequence in 0..100 {
        let name = format!(
            "{}.recovery-{timestamp}-{sequence}.bak",
            path.file_name().unwrap().to_string_lossy()
        );
        let dst = path.with_file_name(&name);
        let mut options = fs::OpenOptions::new();
        options.create_new(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let mut file = match options.open(&dst) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?,
        };
        let mut write = || -> io::Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            file.rewind()?;
            let mut copy = Vec::new();
            file.read_to_end(&mut copy)?;
            if copy != bytes {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(())
        };
        let result = write();
        drop(file);
        if let Err(error) = result {
            let _ = fs::remove_file(dst);
            return Err(error);
        }
        return Ok(name);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[tauri::command]
pub(super) async fn recover_data_file(
    app: AppHandle,
    window: WebviewWindow,
    target: Target,
    expected_revision: u64,
) -> Result<String, String> {
    if window.label() != crate::SETTINGS_WINDOW_LABEL {
        return Err(FAILED.into());
    }
    let mutations = app.state::<crate::SettingsMutationState>();
    let mut revision = mutations.0.lock().await;
    if *revision != expected_revision {
        return Err("settings_conflict".into());
    }
    let (name, updated, warning) = {
        let history = app.state::<crate::HistoryState>();
        let mut history = history.lock().await;
        let config = app.state::<crate::ConfigState>();
        let mut config = config.write().unwrap();
        let profiles = app.state::<crate::ProfilesState>();
        let mut profiles = profiles.write().unwrap();
        let name =
            app.state::<Pending>()
                .repair(target, &mut config, &mut profiles, &mut history)?;
        let warning = if target != Target::History {
            crate::secrets::hydrate_api_key(&mut config).err()
        } else {
            None
        };
        *revision += 1;
        (name, config.clone(), warning)
    };
    if target == Target::History {
        crate::emit_history_changed(&app);
    } else {
        crate::invalidate_readiness_probe_cache(app.state::<crate::ReadinessState>().inner());
        crate::publish_config_update(&app, &updated);
    }
    if let Some(error) = warning {
        crate::emit_daemon_error(&app, "secret-storage-init-failed", error, true);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::TranslationProfile;
    use std::fs;
    const BROKEN: &[u8] = b"{\"api_key\":\"sensitive-test-only\",\xff";

    #[derive(Default)]
    struct Session {
        config: AppConfig,
        profiles: TranslationProfilesStore,
    }

    impl Session {
        fn repair(&mut self, pending: &Pending, target: Target) -> Result<String, String> {
            let (mut history, _) = TranslationHistoryStore::load_with_issues();
            pending.repair(target, &mut self.config, &mut self.profiles, &mut history)
        }
    }

    #[test]
    fn damaged_config_requires_a_byte_exact_backup_and_keeps_healthy_profiles_and_history() {
        let dir = config::settings_dir();
        let path = dir.join("config.json");
        fs::write(&path, BROKEN).unwrap();
        let mut session = Session::default();
        let healthy = AppConfig {
            active_profile_id: "retained".into(),
            model: "kept".into(),
            ..Default::default()
        };
        session
            .profiles
            .sync_active_profile_from_config(&healthy)
            .unwrap();
        fs::write(dir.join("history.json"), b" [ ] ").unwrap();
        let original = fs::read(dir.join("profiles.json")).unwrap();
        let pending = Pending::detect(Target::Config);
        assert_eq!(pending.files(), [Target::Config]);
        assert_eq!(fs::read(&path).unwrap(), BROKEN);
        assert!(session.config.save().is_err());
        let name = session.repair(&pending, Target::Config).unwrap();
        assert!(name.starts_with("config.json.recovery-") && name.ends_with(".bak"));
        assert_eq!(fs::read(dir.join(name)).unwrap(), BROKEN);
        assert!(pending.files().is_empty());
        assert!(session.config.desktop.local_only);
        assert_eq!(session.config.desktop.history, "none");
        assert_eq!(session.config.model, "kept");
        assert_eq!(session.config.active_profile_id, "retained");
        assert!(!fs::read_to_string(&path).unwrap().contains("\"api_key\":"));
        assert_eq!(fs::read(dir.join("profiles.json")).unwrap(), original);
        assert_eq!(fs::read(dir.join("history.json")).unwrap(), b" [ ] ");
        session.config.save().unwrap();
        assert!(session.repair(&pending, Target::Config).is_err());
    }

    #[test]
    fn invalid_profile_ids_cannot_be_used_as_credential_accounts() {
        for invalid in ["", "  ", "profile\0other"] {
            let mut value = serde_json::to_value(AppConfig::default()).unwrap();
            value["active_profile_id"] = invalid.into();
            assert!(serde_json::from_value::<AppConfig>(value).is_err());
            let mut store = TranslationProfilesStore::seeded(&AppConfig::default());
            store.profiles[0].id = invalid.to_owned();
            let value = serde_json::to_value(store).unwrap();
            assert!(serde_json::from_value::<TranslationProfilesStore>(value).is_err());
        }
    }

    #[test]
    fn duplicate_profile_accounts_are_recoverable_before_any_credential_change() {
        let dir = config::settings_dir();
        let mut session = Session::default();
        session.config.save().unwrap();
        let path = dir.join("profiles.json");
        let mut store = TranslationProfilesStore::seeded(&session.config);
        let mut duplicate = store.profiles[0].clone();
        duplicate.id.make_ascii_uppercase();
        store.profiles.push(duplicate);
        let bytes = serde_json::to_vec(&store).unwrap();
        fs::write(&path, &bytes).unwrap();
        let (mut loaded, issues) = TranslationProfilesStore::load_with_issues();
        assert_eq!(issues.len(), 1);
        assert!(loaded.profiles.is_empty());
        assert!(loaded
            .ensure_seeded_from_config(&mut session.config)
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let pending = Pending::detect(Target::Profiles);
        let name = session.repair(&pending, Target::Profiles).unwrap();
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
        assert_eq!(session.profiles.profiles.len(), 1);
    }

    #[test]
    fn broken_profiles_are_reseeded_from_the_active_config_without_system_secrets() {
        let dir = config::settings_dir();
        let mut session = Session::default();
        session.config.active_profile_id = "retained".into();
        session.config.api_key = "sensitive-test-only".into();
        session.config.save().unwrap();
        let path = dir.join("profiles.json");
        fs::write(&path, BROKEN).unwrap();
        let pending = Pending::detect(Target::Profiles);
        let name = session.repair(&pending, Target::Profiles).unwrap();
        assert_eq!(fs::read(dir.join(name)).unwrap(), BROKEN);
        let (profiles, issues) = TranslationProfilesStore::load_with_issues();
        assert!(issues.is_empty());
        assert_eq!(profiles, session.profiles);
        assert_eq!(
            profiles.profiles,
            [TranslationProfile::from_config(
                "retained",
                "Default",
                &session.config
            )]
        );
        assert!(!fs::read_to_string(path)
            .unwrap()
            .contains("sensitive-test-only"));
        session
            .profiles
            .sync_active_profile_from_config(&session.config)
            .unwrap();
    }

    #[test]
    fn history_repair_unlocks_live_writes_without_touching_other_files_or_prior_backups() {
        let dir = config::settings_dir();
        let path = dir.join("history.json");
        fs::write(&path, BROKEN).unwrap();
        let (mut history, issues) = TranslationHistoryStore::load_with_issues();
        assert!(!issues.is_empty() && history.clear().is_err());
        let mut session = Session::default();
        let mut names = vec![];
        for _ in 0..2 {
            fs::write(&path, BROKEN).unwrap();
            let pending = Pending::detect(Target::History);
            let name = pending
                .repair(
                    Target::History,
                    &mut session.config,
                    &mut session.profiles,
                    &mut history,
                )
                .unwrap();
            assert!(!names.contains(&name));
            names.push(name);
            assert!(history.clear().unwrap().is_empty());
            assert_eq!(fs::read(&path).unwrap(), b"[]");
        }
        for name in names {
            assert_eq!(fs::read(dir.join(name)).unwrap(), BROKEN);
        }
        assert!(!dir.join("config.json").exists() && !dir.join("profiles.json").exists());
    }

    #[test]
    fn recovery_refuses_a_newer_format_changed_content_valid_json_and_directories() {
        let dir = config::settings_dir();
        let path = dir.join("config.json");
        let mut session = Session::default();
        fs::write(&path, BROKEN).unwrap();
        let pending = Pending::detect(Target::Config);
        assert_eq!(pending.files(), [Target::Config]);
        for next in [
            b"{changed".as_slice(),
            br#"{"desktop":{"version":99}}"#,
            b"{}",
        ] {
            fs::write(&path, next).unwrap();
            assert!(session.repair(&pending, Target::Config).is_err());
            assert_eq!(fs::read(&path).unwrap(), next);
        }
        fs::write(&path, br#"{"desktop":{"version":99}}"#).unwrap();
        assert!(Pending::detect(Target::Config).files().is_empty());
        fs::remove_file(&path).unwrap();
        session.config.save().unwrap();
        assert!(Pending::detect(Target::Config).files().is_empty());
        fs::create_dir(dir.join("history.json")).unwrap();
        assert!(Pending::detect(Target::History).files().is_empty());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
        assert!(serde_json::from_str::<Target>(r#""../settings""#).is_err());
    }

    #[test]
    fn failed_replacement_leaves_verified_backup_original_and_retry_available() {
        let dir = config::settings_dir();
        let path = dir.join("profiles.json");
        fs::write(&path, BROKEN).unwrap();
        let mut session = Session::default();
        let pending = Pending::detect(Target::Profiles);
        assert!(session.repair(&pending, Target::Profiles).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        session.config.save().unwrap();
        crate::settings_commit_tests::fail_next_replace("profiles.json");
        let error = session.repair(&pending, Target::Profiles).unwrap_err();
        assert!(!error.contains("sensitive-test-only"));
        assert!(session.profiles.profiles.is_empty());
        assert_eq!(pending.files(), [Target::Profiles]);
        assert_eq!(fs::read(&path).unwrap(), BROKEN);
        let files = fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| !p.ends_with("config.json"))
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|p| fs::read(p).unwrap() == BROKEN));
        session.repair(&pending, Target::Profiles).unwrap();
    }
}
