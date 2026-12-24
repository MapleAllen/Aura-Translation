use super::*;
use crate::config::ApiKeyStorage;
use crate::desktop::Rule;
use crate::profiles::{TranslationProfile, TranslationProfilesStore};

fn fixture() -> (AppConfig, TranslationProfilesStore) {
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_key: "synthetic-key".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        api_base_url: r"stdio:C:\Private\wrapper.exe".into(),
        model: "translate".into(),
        ..Default::default()
    };
    c.recipe.approved.clone_from(&c.api_base_url);
    c.recipe.env_name = "PRIVATE_ENV".into();
    c.recipe.args = vec!["--local-user=private".into()];
    c.recipe.terms = "blade=叶片".into();
    c.desktop.rules.insert(
        r"c:\users\private\editor.exe".into(),
        Rule {
            enabled: Some(true),
            profile: "default".into(),
            name: "Private Editor".into(),
            trigger: "instant".into(),
        },
    );
    let mut store = TranslationProfilesStore::default();
    store
        .profiles
        .push(TranslationProfile::from_config("default", "My project", &c));
    (c, store)
}

#[test]
fn portable_export_excludes_secrets_commands_and_paths() {
    let (c, store) = fixture();
    let json = serde_json::to_string(&Backup::export(&c, &store).unwrap()).unwrap();
    assert!(json.contains("blade=叶片"));
    for forbidden in [
        "api_key",
        "synthetic-key",
        "api_base_url",
        "Private",
        "private",
        "env_name",
        "PRIVATE_ENV",
        "approved",
        "approval",
        "args",
        "stdio:",
        "desktop",
        "history",
    ] {
        assert!(
            !json.contains(forbidden),
            "unsafe field or value: {forbidden}"
        );
    }
}

fn editor() -> Application {
    Application {
        id: r"d:\apps\editor.exe".into(),
        name: "Editor".into(),
        icon: None,
    }
}

#[test]
fn imported_profiles_get_new_ids_and_no_authority() {
    let (c, store) = fixture();
    let bytes = serde_json::to_vec(&Backup::export(&c, &store).unwrap()).unwrap();
    let backup = Backup::parse(&bytes).unwrap();
    let state = ConfigState::default();
    let profiles = ProfilesState::default();
    let mut revision = 1;
    let plan = Plan::prepare(
        backup,
        &desktop::Preferences::default(),
        &[editor()],
        revision,
    );
    assert_eq!(plan.preview().rules, 1);
    let mut result = plan.apply(&state, &profiles, &mut revision).unwrap();
    assert_eq!(revision, 2);
    assert_eq!(result.active_profile_id, "default");
    let rule = &result.desktop.rules[&editor().id];
    assert_eq!(rule.enabled, Some(false));
    assert_eq!(rule.trigger, "instant");
    let imported = profiles.read().unwrap().find(&rule.profile).unwrap();
    assert_ne!(imported.id, c.active_profile_id);
    assert_eq!(imported.recipe.terms, "blade=叶片");
    imported.apply_to_config(&mut result);
    assert!(unconfigured_mcp(&result));
    assert!(desktop::validate_service(&result).is_err());
    result.api_base_url = "stdio:tool".into();
    assert!(!unconfigured_mcp(&result));
}

#[test]
fn rejects_extra_fields_sensitive_values_oversize_or_unsafe_rules() {
    let (mut c, mut store) = fixture();
    let value = serde_json::to_value(Backup::export(&c, &store).unwrap()).unwrap();
    for field in [
        "api_key",
        "api_base_url",
        "args",
        "stdio_approval",
        "approved",
        "env_name",
    ] {
        let mut doc = value.clone();
        doc["profiles"][0][field] = serde_json::json!("do-not-load");
        assert!(Backup::parse(&serde_json::to_vec(&doc).unwrap()).is_err());
    }
    for file in [
        r"c:\users\foo.exe",
        "../editor.exe",
        "editor.cmd",
        "web.exe:abc.exe",
    ] {
        let mut doc = value.clone();
        doc["rules"][0]["executable"] = serde_json::json!(file);
        assert!(Backup::parse(&serde_json::to_vec(&doc).unwrap()).is_err());
    }
    let mut doc = value.clone();
    doc["rules"][0]["profile"] = serde_json::json!(10);
    assert!(Backup::parse(&serde_json::to_vec(&doc).unwrap()).is_err());
    assert!(Backup::parse(&vec![b' '; MAX_BYTES + 1]).is_err());
    store.profiles[0].recipe.prompt = "Authorization: Bearer fake".into();
    assert_eq!(Backup::export(&c, &store).err().unwrap(), SENSITIVE);
    c.api_key = "nonstandard-test-value".into();
    store.profiles[0].recipe.prompt = format!("prefix {}", c.api_key);
    assert_eq!(Backup::export(&c, &store).err().unwrap(), SENSITIVE);
}

#[test]
fn skips_uninstalled_ambiguous_or_already_configured_apps() {
    let (c, store) = fixture();
    let backup = || Backup::export(&c, &store).unwrap();
    let mut prefs = desktop::Preferences::default();
    let other = Application {
        id: r"e:\editor.exe".into(),
        ..editor()
    };
    assert_eq!(Plan::prepare(backup(), &prefs, &[], 1).skipped, 1);
    assert_eq!(
        Plan::prepare(backup(), &prefs, &[editor(), other], 1).skipped,
        1
    );
    prefs.rules.insert(editor().id, Default::default());
    assert_eq!(Plan::prepare(backup(), &prefs, &[editor()], 1).skipped, 1);
    let mut dup = backup();
    dup.rules.extend(backup().rules);
    assert_eq!(
        Plan::prepare(dup, &Default::default(), &[editor()], 1).skipped,
        2
    );
}

#[test]
fn stale_preview_does_not_touch_the_current_state_or_profile_store() {
    let (c, store) = fixture();
    let plan = Plan::prepare(
        Backup::export(&c, &store).unwrap(),
        &Default::default(),
        &[editor()],
        2,
    );
    let state = ConfigState::default();
    let profiles = ProfilesState::default();
    assert_eq!(plan.apply(&state, &profiles, &mut 3).unwrap_err(), CONFLICT);
    assert_eq!(*state.read().unwrap(), AppConfig::default());
    assert!(profiles.read().unwrap().profiles.is_empty());
}

#[test]
fn backup_cannot_overwrite_internal_json_files() {
    let root = config::settings_dir();
    std::fs::create_dir_all(&root).unwrap();
    assert!(check_path(&root.join("profiles.json")).is_err());
    assert!(check_path(&std::env::temp_dir().join("data.cmd")).is_err());
    assert!(check_path(&std::env::temp_dir().join("data.json")).is_ok());
}
