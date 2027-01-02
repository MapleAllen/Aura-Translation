//! A shell chooses one product before installing diagnostics or opening storage.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeScope {
    #[cfg(feature = "legacy")]
    Legacy,
    #[cfg(feature = "legacy")]
    LegacyDsh,
    #[cfg(feature = "standalone")]
    NativeStandalone,
    NativeDev,
    NativeDshDev,
    NativeDshPreview,
}

impl RuntimeScope {
    pub fn folder(self) -> &'static str {
        match self {
            #[cfg(feature = "legacy")]
            Self::Legacy => "aura-translation",
            #[cfg(feature = "legacy")]
            Self::LegacyDsh => "aura-translation-dsh",
            #[cfg(feature = "standalone")]
            Self::NativeStandalone => "aura-translation",
            Self::NativeDev => "aura-translation-native-dev",
            Self::NativeDshDev => "aura-translation-dsh-native-dev",
            Self::NativeDshPreview => "aura-translation-dsh-rune",
        }
    }

    pub fn host(self) -> bool {
        match self {
            #[cfg(feature = "legacy")]
            Self::LegacyDsh => true,
            Self::NativeDshDev | Self::NativeDshPreview => true,
            _ => false,
        }
    }

    pub(crate) fn native(self) -> bool {
        #[cfg(feature = "standalone")]
        if self == Self::NativeStandalone {
            return true;
        }
        matches!(
            self,
            Self::NativeDev | Self::NativeDshDev | Self::NativeDshPreview
        )
    }

    fn isolated_credentials(self) -> bool {
        self == Self::NativeDev || self.host()
    }

    pub fn bind(self) -> Result<(), String> {
        if self.host() != cfg!(feature = "dsh") {
            return Err("Runtime scope does not match the compiled product".into());
        }
        #[cfg(any(test, feature = "test-support"))]
        return Err("Tests must use an isolated fixture".into());
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let settings = dirs::config_dir()
                .ok_or("Missing settings root")?
                .join(self.folder());
            let local = dirs::data_local_dir()
                .ok_or("Missing local root")?
                .join(self.folder());
            if self.native() {
                for root in [&settings, &local] {
                    validate(root)?;
                }
            }
            BOUND
                .set(Arc::new(Context {
                    scope: self,
                    settings,
                    local,
                }))
                .map_err(|_| "Runtime scope already bound".into())
        }
    }

    #[cfg(any(test, all(feature = "standalone", not(feature = "test-support"))))]
    pub(crate) fn credential(self, account: &str) -> Result<(&'static str, String), String> {
        if self.host() {
            return Err("Host owns credentials".into());
        }
        Ok(if self.isolated_credentials() {
            (self.folder(), format!("{}:{account}", self.folder()))
        } else {
            ("Aura Translation", account.to_owned())
        })
    }
}

pub(crate) struct Context {
    pub scope: RuntimeScope,
    pub settings: PathBuf,
    pub local: PathBuf,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture: Fixture,
}
#[cfg(not(any(test, feature = "test-support")))]
static BOUND: std::sync::OnceLock<Arc<Context>> = std::sync::OnceLock::new();

pub(crate) fn context() -> Arc<Context> {
    #[cfg(any(test, feature = "test-support"))]
    return FIXTURE.with(|slot| slot.borrow().clone());
    #[cfg(not(any(test, feature = "test-support")))]
    BOUND
        .get()
        .expect("bind RuntimeScope before storage")
        .clone()
}

pub fn host_managed() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    return context().scope.host();
    #[cfg(not(any(test, feature = "test-support")))]
    BOUND.get().is_some_and(|ctx| ctx.scope.host())
}

#[cfg(feature = "standalone")]
pub fn installed_standalone() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    return false;
    #[cfg(not(any(test, feature = "test-support")))]
    BOUND
        .get()
        .is_some_and(|ctx| ctx.scope == RuntimeScope::NativeStandalone)
}
pub fn logs_dir() -> Option<PathBuf> {
    let dir = context().local.join("logs");
    check(&dir).ok().map(|_| dir)
}

// Inspect every existing ancestor, including the leaf. Do not follow a junction
// to decide whether its target looks safe. A missing leaf may be created later.
fn validate(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err("Invalid private data path".into());
    }
    for part in path
        .ancestors()
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let meta = match fs::symlink_metadata(part) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(_) => return Err("Cannot inspect private data directory".into()),
        };
        reject_link(&meta)?;
    }
    Ok(())
}

fn reject_link(meta: &fs::Metadata) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Private data path contains a reparse point".into());
        }
    }
    if meta.is_symlink() {
        return Err("Private data path contains a symbolic link".into());
    }
    Ok(())
}

pub fn check(path: &Path) -> Result<(), String> {
    let ctx = context();
    if ctx.scope.native() {
        if !path.starts_with(&ctx.settings) && !path.starts_with(&ctx.local) {
            return Err("Outside private data directory".into());
        }
        validate(path)?;
    }
    Ok(())
}

/// A native shell consumes a snapshot of the settings files. A replacement
/// (including a change to routing, application rules or history) revokes that
/// snapshot. Never silently switch an in-flight selection to a new destination.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SettingsVersion([Option<(std::time::SystemTime, u64)>; 2]);
impl SettingsVersion {
    pub fn initialized(self) -> bool {
        self.0[0].is_some()
    }
    pub fn capture() -> Result<Self, String> {
        // The two fixed leaves share one ancestry. Recheck that ancestry on
        // every capture, and take each stamp from the non-following lookup
        // itself so checking the leaf never requires reopening its target.
        let ctx = context();
        if ctx.scope.native() {
            validate(&ctx.settings)?;
        }
        let stamp = |name: &str| -> Result<_, String> {
            match fs::symlink_metadata(ctx.settings.join(name)) {
                Ok(m) if m.is_file() => {
                    reject_link(&m)?;
                    Ok(Some((
                        m.modified().map_err(|_| "Unknown settings revision")?,
                        m.len(),
                    )))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                _ => Err("Cannot inspect settings revision".into()),
            }
        };
        Ok(Self([
            stamp(crate::config::FILE)?,
            stamp(crate::profiles::FILE)?,
        ]))
    }
    pub fn current(self) -> bool {
        Self::capture() == Ok(self)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub(crate) struct Fixture {
    pub keys: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub faults: std::sync::Mutex<Faults>,
    _dir: crate::config::TestDirectory,
}
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub(crate) struct Faults {
    #[cfg(test)]
    pub replace: Option<&'static str>,
    #[cfg(test)]
    pub restore: bool,
    pub write: bool,
    pub delete: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for crate::config::TestDirectory {
    fn default() -> Self {
        Self::at(std::env::temp_dir())
    }
}
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // Legacy synchronous tests enter here. Workers explicitly inherit this Arc.
    static FIXTURE: std::cell::RefCell<Arc<Context>> = {
        let fixture = Fixture::default();
        let root = fixture._dir.0.clone();
        std::cell::RefCell::new(Arc::new(Context {
            scope: RuntimeScope::NativeDev, settings: root.clone(), local: root, fixture,
        }))
    };
}
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn inherit(ctx: Arc<Context>) {
    FIXTURE.with(|slot| *slot.borrow_mut() = ctx);
}

/// Select the actual host-only defaults for an isolated shell test. Must run
/// before creating workers; never binds either installed product directory.
#[cfg(all(feature = "dsh", any(test, feature = "test-support")))]
pub fn isolated_host() {
    FIXTURE.with(|s| {
        Arc::get_mut(&mut s.borrow_mut())
            .expect("fixture already shared")
            .scope = RuntimeScope::NativeDshDev;
    });
}

pub(crate) fn allow_legacy_keys() -> bool {
    cfg!(test) || !context().scope.isolated_credentials()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "standalone")]
    #[test]
    fn standalone_reuses_the_existing_profile_accounts_and_validates_paths() {
        let product = RuntimeScope::NativeStandalone;
        assert!(product.native() && !product.host());
        assert_eq!(product.folder(), "aura-translation");
        assert_eq!(
            product.credential("profile:x:key").unwrap(),
            ("Aura Translation", "profile:x:key".into())
        );
        assert_ne!(
            product.credential("default"),
            RuntimeScope::NativeDev.credential("default")
        );
        assert!(product.bind().is_err());
    }
    #[cfg(feature = "dsh")]
    #[test]
    fn recovered_host_configuration_requires_fresh_consent_and_a_host_route() {
        use crate::{profiles::TranslationProfilesStore, recovery::SettingsRepair, AppConfig};
        let invalid = TranslationProfilesStore::seeded(&AppConfig::default());
        FIXTURE.with(|s| {
            Arc::get_mut(&mut s.borrow_mut()).unwrap().scope = RuntimeScope::NativeDshPreview
        });
        let path = AppConfig::config_path();
        fs::write(&path, b"{").unwrap();
        let profiles = crate::profiles::profiles_path();
        fs::write(&profiles, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(SettingsRepair::inspect().is_none());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        let mut host = AppConfig::default();
        host.desktop.local_only = false;
        host.setup_completed = true;
        let store = TranslationProfilesStore::seeded(&host);
        fs::write(&profiles, serde_json::to_vec(&store).unwrap()).unwrap();
        let mut repair = SettingsRepair::inspect().unwrap();
        repair.repair(crate::recovery::Target::Config).unwrap();
        let (c, issues) = AppConfig::load_with_issues();
        assert!(issues.is_empty());
        crate::host::validate(&c).unwrap();
        assert!(!c.setup_completed && c.desktop.local_only);
        assert!(crate::desktop::validate_service(&c).is_err());
    }
    #[cfg(feature = "dsh")]
    #[test]
    fn dsh_requires_positive_consent_even_for_partial_config() {
        isolated_host();
        for json in [
            r#"{"provider":"dsh"}"#,
            r#"{"provider":"dsh","desktop":{"selection":"instant"}}"#,
        ] {
            let c: crate::AppConfig = serde_json::from_str(json).unwrap();
            assert!(c.desktop.local_only);
            assert!(crate::desktop::validate_service(&c).is_err());
        }
    }
    #[test]
    fn profile_replacement_invalidates_the_development_snapshot() {
        let version = SettingsVersion::capture().unwrap();
        assert!(version.current());
        crate::config::write_json(&crate::profiles::profiles_path(), &"fixture").unwrap();
        assert!(!version.current());
    }
    #[test]
    fn stamps_follow_both_files_through_creation_changes_and_removal() {
        let before = SettingsVersion::capture().unwrap();
        crate::AppConfig::default().save().unwrap();
        assert!(!before.current());
        let saved = SettingsVersion::capture().unwrap();
        assert!(saved.initialized() && saved.current());
        let path = crate::profiles::profiles_path();
        fs::write(&path, b"{}").unwrap();
        assert!(!saved.current());
        let paired = SettingsVersion::capture().unwrap();
        fs::write(crate::AppConfig::config_path(), b"{}").unwrap();
        assert!(!paired.current());
        let changed = SettingsVersion::capture().unwrap();
        fs::remove_file(&path).unwrap();
        assert!(!changed.current());
        fs::create_dir(path).unwrap();
        assert!(SettingsVersion::capture().is_err());
    }
    #[test]
    fn installed_dsh_has_a_fresh_host_only_storage_scope() {
        let scope = RuntimeScope::NativeDshPreview;
        assert!(scope.host() && scope.native());
        assert!(scope.credential("default").is_err());
        for other in [
            "aura-translation",
            "aura-translation-dsh",
            RuntimeScope::NativeDev.folder(),
            RuntimeScope::NativeDshDev.folder(),
        ] {
            assert_ne!(scope.folder(), other);
        }
    }
    #[test]
    fn isolation_precedes_first_access() {
        assert!(RuntimeScope::NativeDev.bind().is_err());
        assert!(RuntimeScope::NativeDshDev.credential("default").is_err());
        let (service, account) = RuntimeScope::NativeDev.credential("default").unwrap();
        assert_ne!(service, "Aura Translation");
        assert_ne!(account, "default");
        assert!(check(&context().settings.join("../aura-translation")).is_err());
        assert!(check(&context().settings.with_file_name("aura-translation")).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn junction_never_redirects_storage() {
        let other = crate::config::TestDirectory::new();
        let link = context().settings.join("junction");
        let status = std::process::Command::new("node")
            .args([
                "-e",
                "require('fs').symlinkSync(process.argv[1],process.argv[2],'junction')",
            ])
            .arg(&other.0)
            .arg(&link)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(crate::config::write_json(&link.join("data.json"), &1).is_err());
        // A shared-directory check in the request path must still reject an
        // ancestor junction even when neither leaf has been created yet.
        FIXTURE.with(|slot| {
            Arc::get_mut(&mut slot.borrow_mut()).unwrap().settings = link.join("settings");
        });
        assert!(SettingsVersion::capture().is_err());
        assert!(fs::read_dir(&other.0).unwrap().next().is_none());
        fs::remove_dir(link).unwrap();
    }
}
