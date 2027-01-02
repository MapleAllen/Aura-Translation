use super::*;
use aura_runtime::config::Provider;
use std::io::{BufRead, BufReader, Read, Write};

fn config() -> AppConfig {
    AppConfig {
        provider: Provider::Compatible,
        api_base_url: "http://127.0.0.1:1234/v1".into(),
        model: "local".into(),
        ..Default::default()
    }
}

fn inactive_mcp(duplicate: bool) -> Session {
    use aura_runtime::{config::ApiKeyStorage, desktop::StdioApproval};
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:original-fixture.exe".into(),
        api_key: "original-fixture-key".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        model: "translate".into(),
        ..config()
    };
    c.recipe.approved = c.api_base_url.clone();
    c.recipe.env_name = "ORIGINAL_TOKEN".into();
    c.recipe.args = vec!["--original".into()];
    c.recipe.stdio_approval = Some(StdioApproval::confirmed(&c));
    let mut s = Session::new(&c);
    s.ui.click("profiles");
    if duplicate {
        s.ui.click("duplicate");
    } else {
        s.ui.click("new");
        s.ui.paste("Separate");
        s.ui.frame(0.1);
    }
    assert!(s.ui.find("profile-service").is_none());
    s.ui.click("save");
    s.apply();
    assert_eq!(s.ui.state.browsing, 1);
    assert_eq!(s.ui.state.state.active, 0);
    assert!(
        s.ui.find("profile-service").is_some(),
        "missing inactive service editor"
    );
    s.ui.click("profile-service");
    s.apply();
    assert!(s.ui.find("service-form").is_some());
    assert!(s.ui.find("proxy").is_none());
    assert!(s.ui.find("stream").is_none(), "MCP owns streaming");
    assert!(s.ui.find("timeout").is_some());
    assert!(!s.ui.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|v| v.contains("original-fixture") || v.contains("ORIGINAL_TOKEN"))
    }));
    s
}

#[test]
fn duplicated_mcp_gets_its_own_service_and_key_before_explicit_activation() {
    use aura_runtime::{config::settings_dir, secrets};
    let mut s = inactive_mcp(true);
    let file = settings_dir().join("config.json");
    let original = std::fs::read(&file).unwrap();
    let id = s.ui.state.entries[1].id.clone();
    s.ui.click("provider");
    s.ui.click("choice-5");
    for (field, value) in [
        ("address", "new-fixture.exe"),
        ("arguments", "--new"),
        ("variable", "NEW_TOKEN"),
        ("api-key", "separate-fixture-key"),
    ] {
        s.ui.click(field);
        s.ui.paste(value);
        s.ui.frame(0.1);
    }
    s.ui.click("connection-save");
    s.ui.click("dismiss");
    assert!(s.events.try_recv().is_err());
    assert_eq!(std::fs::read(&file).unwrap(), original);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_none(), "{:?}", s.ui.state.notice);
    assert_eq!(s.ui.state.browsing, 1);
    assert_eq!(s.ui.state.state.active, 0);
    assert_eq!(std::fs::read(&file).unwrap(), original);
    let (active, profiles, _) = Book::management().unwrap().values();
    assert_eq!(active.api_key, "original-fixture-key");
    assert_eq!(active.api_base_url, "stdio:original-fixture.exe");
    assert_eq!(profiles.active_profile_id, "default");
    let copy = profiles.find(&id).unwrap();
    assert_eq!(copy.api_base_url, "stdio:new-fixture.exe");
    assert_eq!(copy.recipe.args, ["--new"]);
    assert!(copy.api_key.is_empty());
    assert!(
        !std::fs::read_to_string(settings_dir().join("profiles.json"))
            .unwrap()
            .contains("separate-fixture-key")
    );
    let mut selected = active.clone();
    copy.apply_to_config(&mut selected);
    secrets::hydrate_api_key(&mut selected).unwrap();
    assert_eq!(selected.api_key, "separate-fixture-key");
    assert!(
        selected
            .recipe
            .stdio_approval
            .as_ref()
            .unwrap()
            .matches(&selected)
    );
    s.ui.click("activate");
    assert!(s.events.try_recv().is_err());
    s.ui.click("confirm");
    s.apply();
    let (mut activated, _, _) = Book::management().unwrap().values();
    secrets::hydrate_api_key(&mut activated).unwrap();
    assert_eq!(activated, selected);
}

#[test]
fn failed_inactive_service_save_rolls_back_only_its_key_and_can_retry() {
    use aura_runtime::{config::settings_dir, secrets};
    use std::os::windows::fs::OpenOptionsExt;
    let mut s = inactive_mcp(false);
    let path = settings_dir().join("profiles.json");
    let original = std::fs::read(&path).unwrap();
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    s.ui.click("api-key");
    s.ui.paste("new-http-fixture");
    s.ui.frame(0.1);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_some());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let (active, profiles, _) = Book::management().unwrap().values();
    let mut candidate = active.clone();
    profiles.profiles[1].apply_to_config(&mut candidate);
    secrets::hydrate_api_key(&mut candidate).unwrap();
    assert!(candidate.api_key.is_empty() && candidate.recipe.approved.is_empty());
    drop(guard);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    let (after, profiles, _) = Book::management().unwrap().values();
    assert_eq!(active, after);
    profiles.profiles[1].apply_to_config(&mut candidate);
    secrets::hydrate_api_key(&mut candidate).unwrap();
    assert_eq!(candidate.api_key, "new-http-fixture");
    assert_eq!(candidate.recipe.approved, candidate.api_base_url);
}

#[test]
fn stale_profile_form_cannot_publish_approval_or_overwrite_a_changed_store() {
    let mut s = inactive_mcp(true);
    s.ui.click("connection-save");
    let path = aura_runtime::config::settings_dir().join("profiles.json");
    let mut store = s.link.book.values().1;
    store.profiles[1].name = "external".into();
    let changed = serde_json::to_vec(&store).unwrap();
    std::fs::write(&path, &changed).unwrap();
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_some());
    assert_eq!(s.ui.state.notice, Some((store::CHANGED, true)));
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    assert!(
        s.link.book.values().1.profiles[1]
            .recipe
            .approved
            .is_empty()
    );
}

#[test]
fn inactive_setup_from_overview_does_not_activate_an_unapproved_target() {
    let mut s = inactive_mcp(false);
    s.ui.click("connection-back");
    s.ui.click("overview");
    s.ui.click("profile");
    s.ui.click("choice-1");
    s.apply();
    assert!(s.ui.find("service-form").is_some());
    assert_eq!(s.ui.state.state.active, 0);
    s.ui.click("connection-back");
    assert!(s.ui.find("profile-setup").is_some());
    assert!(s.ui.find("activate").is_none());
    assert!(s.events.try_recv().is_err());
    assert_eq!(s.service.config.active_profile_id, "default");
}

#[test]
fn inactive_stdio_requires_the_saved_execution_binding_before_activation() {
    use aura_runtime::{
        desktop::StdioApproval,
        profiles::{TranslationProfile, TranslationProfilesStore},
    };
    for stale in [false, true] {
        let active = config();
        active.save().unwrap();
        let mut other = AppConfig {
            provider: Provider::Mcp,
            api_base_url: "stdio:fixture.exe".into(),
            model: "translate".into(),
            ..Default::default()
        };
        other.recipe.approved = other.api_base_url.clone();
        if stale {
            other.recipe.stdio_approval = Some(StdioApproval::confirmed(&other));
            other.recipe.args.push("--changed".into());
        }
        let mut profiles = TranslationProfilesStore::default();
        profiles.profiles.push(TranslationProfile::from_config(
            "default", "Active", &active,
        ));
        profiles
            .profiles
            .push(TranslationProfile::from_config("old", "Other", &other));
        profiles.sync_active_profile_from_config(&active).unwrap();

        let mut s = Session::restart();
        s.ui.click("profile");
        s.ui.click("choice-1");
        assert!(s.ui.find("confirm").is_none(), "expected service setup");
        s.apply();
        assert!(s.ui.find("service-form").is_some());
        s.ui.click("connection-back");
        assert!(s.ui.find("activate").is_none());
        assert!(s.link.book.apply(Change::Activate("old".into())).is_err());
        assert_eq!(Book::management().unwrap().values().0, active);

        s.ui.click("profile-setup");
        s.apply();
        s.ui.click("connection-save");
        s.ui.click("confirm");
        s.apply();
        assert_eq!(s.service.config, active);
        s.ui.click("activate");
        s.ui.click("confirm");
        s.apply();
        let (saved, _, _) = Book::management().unwrap().values();
        assert_eq!(saved.active_profile_id, "old");
        assert!(
            saved
                .recipe
                .stdio_approval
                .as_ref()
                .unwrap()
                .matches(&saved)
        );
    }
}

#[test]
fn inactive_sample_uses_only_the_reviewed_key_and_response_mode() {
    use aura_runtime::config::ApiKeyStorage;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let cfg = AppConfig {
        api_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        api_key: "fixture-active".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        ..config()
    };
    let mut s = Session::new(&cfg);
    s.ui.click("profiles");
    s.ui.click("duplicate");
    s.ui.click("save");
    s.apply();
    s.ui.click("profile-service");
    s.apply();
    s.ui.click("api-key");
    s.ui.paste("fixture-inactive");
    s.ui.frame(0.1);
    s.ui.update(|_, tx| tx.scroll_to("service-body", 0., 1000.));
    s.ui.frame(0.25);
    s.ui.click("stream");
    s.ui.click("choice-2");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    s.ui.click("profile-service");
    s.apply();
    s.ui.click("try-sample");
    assert!(s.events.try_recv().is_err());
    s.ui.click("confirm");
    s.apply();
    listener.set_nonblocking(true).unwrap();
    let started = Instant::now();
    let mut socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && started.elapsed() < Duration::from_secs(4) =>
            {
                std::thread::yield_now();
            }
            Err(e) => panic!("No loopback sample: {e}"),
        }
    };
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut reader = BufReader::new(&mut socket);
    let headers = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|line| !line.is_empty())
        .map(|line| line.to_ascii_lowercase())
        .collect::<Vec<_>>();
    assert!(
        headers
            .iter()
            .any(|h| h == "authorization: bearer fixture-inactive")
    );
    assert!(headers.iter().all(|h| !h.contains("fixture-active")));
    let len = headers
        .iter()
        .find_map(|h| h.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    let mut data = vec![0; len];
    reader.read_exact(&mut data).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(body["stream"], false);
    assert_eq!(body["messages"][1]["content"], "Hello, world!");
    let json = r#"{"choices":[{"message":{"content":"sample"},"finish_reason":"stop"}]}"#;
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len()).unwrap();
    while s.ui.find("cancel-check").is_some() {
        assert!(started.elapsed() < Duration::from_secs(6));
        std::thread::yield_now();
        s.ui.frame(0.1);
    }
    assert_eq!(s.ui.state.notice, Some(("试译成功。", false)));
    assert_eq!(s.service.config, cfg);
    assert!(
        TranslationHistoryStore::load_with_issues()
            .0
            .list()
            .is_empty()
    );
}

#[test]
fn response_mode_and_timeout_round_trip_without_changing_the_service() {
    let mut c = config();
    c.recipe.stream = "sse".into();
    c.recipe.timeout = 90;
    let mut s = Session::new(&c);
    s.ui.click("service");
    assert!(
        s.ui.find("stream").is_some(),
        "missing response mode selector"
    );
    for (selector, old, next) in [("stream", 1, 2), ("timeout", 2, 3)] {
        s.ui.update(|_, tx| tx.scroll_to("service-body", 0., 1000.));
        s.ui.frame(0.25);
        s.ui.click(selector);
        assert!(s.ui.find(&format!("choice-{old}")).is_some());
        s.ui.click(&format!("choice-{next}"));
        s.ui.frame(0.1);
        assert!(s.ui.state.dirty());
    }
    s.ui.click("connection-save");
    s.apply();
    let (loaded, profiles, _) = Book::management().unwrap().values();
    assert_eq!(loaded.recipe.timeout, 180);
    assert_eq!(loaded.recipe.stream, "json");
    assert_eq!(profiles.profiles[0].recipe, loaded.recipe);
    assert_eq!(loaded.api_base_url, c.api_base_url);
    assert_eq!(loaded.provider, c.provider);
    assert_eq!(loaded.model, c.model);
}

fn interrupted_key() -> Session {
    let c = config();
    let mut uncommitted = AppConfig {
        api_key: "uncommitted-fixture".into(),
        ..c.clone()
    };
    drop(
        aura_runtime::secrets::stage_api_key(&mut uncommitted, &c)
            .unwrap()
            .unwrap(),
    );
    let mut s = Session::new(&c);
    let mut blocked = s.service.config.clone();
    assert!(aura_runtime::secrets::hydrate_api_key(&mut blocked).is_err());
    assert!(blocked.api_key.is_empty());
    s.ui.click("service");
    s
}

#[test]
fn interrupted_key_can_be_explicitly_replaced_from_the_form() {
    use aura_runtime::secrets;
    let mut s = interrupted_key();
    s.ui.click("api-key");
    s.ui.paste("replacement-fixture");
    s.ui.frame(0.1);
    s.ui.click("connection-save");
    s.ui.click("dismiss");
    assert!(s.events.try_recv().is_err());
    assert!(secrets::credential_warning(&s.service.config).is_some());
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_none(), "{:?}", s.ui.state.notice);
    let (mut saved, _, _) = Book::management().unwrap().values();
    assert!(saved.api_key.is_empty());
    secrets::hydrate_api_key(&mut saved).unwrap();
    assert_eq!(saved.api_key, "replacement-fixture");
}

#[test]
fn interrupted_key_can_be_explicitly_removed_from_the_form() {
    let mut s = interrupted_key();
    s.ui.click("remove-key");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_none(), "{:?}", s.ui.state.notice);
    let (mut saved, _, _) = Book::management().unwrap().values();
    aura_runtime::secrets::hydrate_api_key(&mut saved).unwrap();
    assert!(saved.api_key.is_empty());
}

#[test]
fn interrupted_remote_key_can_be_removed_before_switching_to_a_local_service() {
    use aura_runtime::secrets;
    let mut c = AppConfig::default();
    let mut staged = AppConfig {
        api_key: "pending-fixture".into(),
        ..c.clone()
    };
    drop(secrets::stage_api_key(&mut staged, &c).unwrap().unwrap());
    c.desktop.local_only = true;
    let mut s = Session::new(&c);
    s.ui.click("service");
    for control in ["provider", "proxy", "discover", "try-sample"] {
        assert!(s.ui.find(control).is_none());
    }
    s.ui.click("remove-key");
    s.ui.click("connection-save");
    s.ui.click("dismiss");
    assert!(s.events.try_recv().is_err());
    assert!(secrets::credential_pending(&c).unwrap());
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(
        !secrets::credential_pending(&c).unwrap(),
        "{:?}",
        s.ui.state.notice
    );
    let (mut saved, _, _) = Book::management().unwrap().values();
    secrets::hydrate_api_key(&mut saved).unwrap();
    assert_eq!(saved, c);

    s.ui.click("service");
    s.ui.click("provider");
    s.ui.click("choice-2");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert_eq!(s.service.config.provider, Provider::Ollama);
    assert!(s.service.config.desktop.local_only);
}

#[test]
fn interrupted_inactive_key_repair_keeps_the_active_profile_and_global_policy() {
    use aura_runtime::{
        config::settings_dir,
        profiles::{TranslationProfile, TranslationProfilesStore},
        secrets,
    };
    let mut active = config();
    active.desktop.local_only = true;
    active.save().unwrap();
    let other = AppConfig {
        active_profile_id: "other".into(),
        ..Default::default()
    };
    let mut profiles = TranslationProfilesStore::default();
    profiles
        .profiles
        .push(TranslationProfile::from_config("other", "Other", &other));
    profiles.sync_active_profile_from_config(&active).unwrap();
    let mut staged = other.clone();
    staged.api_key = "interrupted".into();
    drop(
        secrets::stage_api_key(&mut staged, &other)
            .unwrap()
            .unwrap(),
    );
    let file = settings_dir().join("config.json");
    let before = std::fs::read(&file).unwrap();
    let mut s = Session::restart();
    s.ui.click("profiles");
    s.ui.click("profile-0");
    s.ui.click("profile-service");
    s.apply();
    s.ui.click("remove-key");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(!secrets::credential_pending(&other).unwrap());
    assert_eq!(std::fs::read(file).unwrap(), before);
    let (saved, loaded, _) = Book::management().unwrap().values();
    assert_eq!(saved, active);
    assert_eq!(loaded, profiles);
}

#[test]
fn interrupted_stdio_key_replacement_does_not_approve_execution_or_complete_setup() {
    use aura_runtime::{desktop::StdioApproval, secrets};
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:unused-fixture.exe".into(),
        model: "translate".into(),
        ..Default::default()
    };
    c.recipe.env_name = "TEST_KEY".into();
    let mut staged = c.clone();
    staged.api_key = "interrupted".into();
    staged.recipe.approved = c.api_base_url.clone();
    staged.recipe.stdio_approval = Some(StdioApproval::confirmed(&staged));
    drop(secrets::stage_api_key(&mut staged, &c).unwrap().unwrap());
    c.desktop.local_only = true;
    let mut s = Session::new(&c);
    s.ui.click("service");
    s.ui.click("api-key");
    s.ui.paste("new-fixture");
    s.ui.frame(0.1);
    s.ui.click("connection-save");
    assert!(!s.ui.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("确认后允许启动此程序"))
    }));
    s.ui.click("confirm");
    s.apply();
    let (mut saved, _, _) = Book::management().unwrap().values();
    assert_eq!(saved, c);
    secrets::hydrate_api_key(&mut saved).unwrap();
    assert_eq!(saved.api_key, "new-fixture");
    saved.desktop.local_only = false;
    assert!(aura_runtime::desktop::validate_service(&saved).is_err());
}

#[test]
fn interrupted_key_stays_blocked_when_repair_cannot_commit() {
    use aura_runtime::secrets;
    use std::os::windows::fs::OpenOptionsExt;
    let mut s = interrupted_key();
    let path = aura_runtime::config::settings_dir().join("config.json");
    let before = std::fs::read(&path).unwrap();
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    s.ui.click("api-key");
    s.ui.paste("retry-fixture");
    s.ui.frame(0.1);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_some());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let mut saved = AppConfig::load_with_issues().0;
    assert!(secrets::hydrate_api_key(&mut saved).is_err());
    assert!(saved.api_key.is_empty());
    drop(guard);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    secrets::hydrate_api_key(&mut saved).unwrap();
    assert_eq!(saved.api_key, "retry-fixture");
}

#[test]
fn legacy_key_migration_requires_explicit_consent_and_survives_restart() {
    use aura_runtime::config::{ApiKeyStorage, settings_dir};
    let c = AppConfig {
        api_key: "old-test-fixture".into(),
        api_key_storage: ApiKeyStorage::LegacyPlaintext,
        ..config()
    };
    c.save().unwrap();
    let root = settings_dir();
    let original = std::fs::read(root.join("config.json")).unwrap();
    let mut s = Session::new(&c);
    assert_eq!(std::fs::read(root.join("config.json")).unwrap(), original);
    assert!(!root.join("profiles.json").exists());
    s.ui.click("service");
    s.ui.click("connection-save");
    assert!(s.events.try_recv().is_err(), "unconfirmed migration");
    assert!(s.ui.find("confirm").is_some());
    s.ui.click("dismiss");
    assert_eq!(std::fs::read(root.join("config.json")).unwrap(), original);
    // A failed replacement must neither migrate the key nor leave the UI
    // claiming that the original plaintext has gone.
    use std::os::windows::fs::OpenOptionsExt;
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(root.join("config.json"))
        .unwrap();
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_some());
    assert_eq!(std::fs::read(root.join("config.json")).unwrap(), original);
    let mut probe = AppConfig {
        api_key_storage: ApiKeyStorage::System,
        ..c.clone()
    };
    aura_runtime::secrets::hydrate_api_key(&mut probe).unwrap();
    assert!(probe.api_key.is_empty());
    drop(guard);
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    let (mut loaded, _, _) = Book::management().unwrap().values();
    assert_eq!(loaded.api_key_storage, ApiKeyStorage::System);
    assert!(loaded.api_key.is_empty());
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    assert_eq!(loaded.api_key, c.api_key);
    for name in ["config.json", "profiles.json"] {
        assert!(
            !std::fs::read_to_string(root.join(name))
                .unwrap()
                .contains(&c.api_key)
        );
    }
}

#[test]
fn migrating_a_blocked_remote_key_never_enables_the_service_or_grants_mcp_consent() {
    use aura_runtime::config::ApiKeyStorage;
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "https://unused.invalid/mcp".into(),
        api_key: "migration-only-fixture".into(),
        api_key_storage: ApiKeyStorage::LegacyPlaintext,
        ..config()
    };
    c.desktop.local_only = true;
    let mut s = Session::new(&c);
    s.ui.click("service");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    let (mut loaded, _, _) = Book::management().unwrap().values();
    assert_eq!(loaded.api_key_storage, ApiKeyStorage::System);
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    c.api_key_storage = ApiKeyStorage::System;
    assert_eq!(loaded, c);
    assert!(aura_runtime::desktop::validate_service(&loaded).is_err());
}

#[test]
fn unapproved_stdio_stays_unapproved_after_storage_migration() {
    use aura_runtime::config::ApiKeyStorage;
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:unused-fixture.exe".into(),
        api_key: "migration-only-fixture".into(),
        api_key_storage: ApiKeyStorage::LegacyPlaintext,
        ..config()
    };
    c.recipe.env_name = "FIXTURE_TOKEN".into();
    let mut s = Session::new(&c);
    s.ui.click("service");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    let (mut loaded, _, _) = Book::management().unwrap().values();
    assert_eq!(loaded.api_key_storage, ApiKeyStorage::System);
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    c.api_key_storage = ApiKeyStorage::System;
    assert_eq!(loaded, c);
    assert!(aura_runtime::desktop::validate_service(&loaded).is_err());
}

#[test]
fn explicit_plaintext_fallback_survives_a_model_only_edit() {
    let c = AppConfig {
        api_key: "fallback-fixture".into(),
        api_key_storage: aura_runtime::config::ApiKeyStorage::PlaintextFallback,
        ..config()
    };
    let mut s = Session::new(&c);
    s.ui.click("service");
    s.ui.click("model");
    s.ui.paste("-v2");
    s.ui.frame(0.1);
    s.ui.click("connection-save");
    s.apply();
    let (loaded, _, _) = Book::management().unwrap().values();
    assert_ne!(loaded.model, c.model);
    assert_eq!(loaded.api_key_storage, c.api_key_storage);
    assert_eq!(loaded.api_key, c.api_key);
}

#[test]
fn legacy_config_without_profiles_survives_first_read_and_saved_profile_roundtrip() {
    let dir = aura_runtime::config::settings_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let original = r#"{"provider":"compatible","api_base_url":"http://127.0.0.1:8091/v1","model":"local","hotkey":"CmdOrCtrl+Shift+K","aura_mode_enabled":true,"source_lang":"auto","target_lang":"Japanese","setup_completed":true}"#;
    std::fs::write(dir.join("config.json"), original).unwrap();
    let mut book = Book::management().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("config.json")).unwrap(),
        original
    );
    assert!(!dir.join("profiles.json").exists());
    let (initial, _, _) = book.values();
    assert!(initial.aura_mode_enabled);
    assert_eq!(initial.desktop.selection, "off");
    assert_eq!(initial.hotkey, "CmdOrCtrl+Shift+K");
    let mut fields = book.snapshot().entries[0].fields.clone();
    fields.name = "Preserved".into();
    assert!(
        book.apply(Change::Save {
            base: "default".into(),
            origin: store::Origin::Existing,
            fields
        })
        .is_ok()
    );
    let (saved, err) = AppConfig::load_with_issues();
    assert!(err.is_empty());
    assert!(saved == initial);
    let (profiles, err) = aura_runtime::profiles::TranslationProfilesStore::load_with_issues();
    assert!(err.is_empty());
    let p = profiles.find("default").unwrap();
    assert_eq!(p.name, "Preserved");
    assert_eq!(p.target_lang, "Japanese");
    assert!(Book::management().is_ok());
}
#[test]
fn cancelled_discovery_cannot_start_or_overwrite_a_new_form() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut cfg = config();
    cfg.api_base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut session = Session::new(&cfg);
    session.ui.click("service");
    session.ui.click("discover");
    session.ui.click("cancel-check");
    let Event::Center(message) = session.events.try_recv().unwrap() else {
        panic!()
    };
    let Operation::Check(_, _, mut signal, id) = message.0 else {
        panic!()
    };
    assert!(signal.cancelled());
    session.ui.click("connection-back");
    session.ui.click("service");
    session.ui.update(|s, _| {
        s.checked(
            id,
            Ok(aura_runtime::ConnectionResult::Sample("late".into())),
        )
    });
    session.ui.frame(0.5);
    assert!(
        !session
            .ui
            .elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|v| v.contains("late")))
    );
    assert!(listener.accept().is_err());
}

#[test]
fn proxy_and_model_persist_together_while_unsaved_credentials_stay_in_the_editor() {
    let mut session = Session::new(&config());
    session.ui.click("service");
    session.ui.click("proxy");
    session.ui.click("choice-2");
    session.ui.click("proxy-url");
    session.ui.paste("http://127.0.0.1:7890");
    session.ui.frame(0.24);
    session.ui.click("connection-save");
    session.ui.click("dismiss");
    assert!(session.events.try_recv().is_err());
    session.ui.click("connection-save");
    session.ui.click("confirm");
    session.apply();
    let (stored, _, _) = Book::management().unwrap().values();
    assert_eq!(
        stored.desktop.proxy,
        aura_runtime::network::ProxySettings::Custom {
            url: "http://127.0.0.1:7890".into()
        }
    );
    assert_eq!(stored.model, "local");
}
#[test]
fn save_and_remove_key_without_returning_it_to_the_form_or_disk() {
    let mut s = Session::new(&config());
    s.ui.click("service");
    s.ui.click("api-key");
    s.ui.paste("synthetic-only");
    s.ui.frame(0.1);
    assert!(s.ui.state.dirty());
    assert!(!s.ui.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|v| v.contains("synthetic-only"))
    }));
    s.ui.click("connection-save");
    assert!(s.events.try_recv().is_err());
    s.ui.click("confirm");
    s.apply();
    assert!(s.ui.state.connection.is_none(), "{:?}", s.ui.state.notice);
    assert!(s.service.config.api_key.is_empty());
    let mut loaded = AppConfig::load_with_issues().0;
    assert!(loaded.setup_completed);
    assert!(loaded.api_key.is_empty());
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    assert_eq!(loaded.api_key, "synthetic-only");
    for file in ["config.json", "profiles.json"] {
        assert!(
            !std::fs::read_to_string(aura_runtime::config::settings_dir().join(file))
                .unwrap()
                .contains("synthetic-only")
        );
    }
    s.ui.click("service");
    s.ui.click("remove-key");
    s.ui.click("connection-save");
    s.ui.click("confirm");
    s.apply();
    aura_runtime::secrets::hydrate_api_key(&mut loaded).unwrap();
    assert!(loaded.api_key.is_empty());
}

#[test]
fn connection_editor_fits_both_languages_and_protects_unsaved_edits() {
    let mut s = Session::new(&config());
    for english in [false, true] {
        s.ui.update(|c, _| c.appearance.english = english);
        s.ui.click("service");
        for i in [0, 1, 2, 3, 4, 5] {
            s.ui.click("provider");
            s.ui.click(&format!("choice-{i}"));
            s.ui.frame(0.45);
            let issues = s.ui.a11y_audit_with(&rune::A11yAuditOptions::all());
            assert!(issues.is_empty(), "{i}: {issues:?}");
            for k in [
                "provider",
                "address",
                "discover",
                "try-sample",
                "connection-save",
            ] {
                let ([x, y, w, h], _) = s.ui.presented(k).unwrap();
                assert!(
                    x >= 0. && y >= 0. && x + w <= MIN.0 && y + h <= MIN.1,
                    "{k}: {x} {y} {w} {h}"
                );
            }
        }
        s.ui.click("profiles");
        assert!(matches!(
            s.ui.state.layer,
            Some(Layer::Dialog(Dialog::Unsaved(_)))
        ));
        s.ui.click("discard");
        assert!(s.ui.state.connection.is_none());
        s.ui.click("overview");
        assert!(s.events.try_recv().is_err());
    }
}

#[test]
fn model_discovery_and_sample_are_explicit_and_do_not_save_history() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut cfg = config();
    cfg.api_base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    cfg.recipe.terms = "hidden=secret".into();
    cfg.recipe.prompt = "private instructions".into();
    let mut s = Session::new(&cfg);
    s.ui.click("service");
    assert!(s.events.try_recv().is_err());
    for sample in [false, true] {
        if sample {
            s.ui.click("try-sample");
            assert!(s.events.try_recv().is_err());
            s.ui.click("confirm");
        } else {
            s.ui.click("discover");
        }
        let (connected, socket) = channel();
        let listener = listener.try_clone().unwrap();
        let server =
            std::thread::spawn(move || connected.send(listener.accept().unwrap().0).unwrap());
        s.apply();
        let mut socket = socket.recv_timeout(Duration::from_secs(4)).unwrap();
        server.join().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut headers = reader
            .by_ref()
            .lines()
            .map(Result::unwrap)
            .take_while(|v| !v.is_empty());
        let first = headers.next().unwrap();
        let size = headers
            .find_map(|h| {
                h.to_lowercase()
                    .strip_prefix("content-length: ")?
                    .parse::<usize>()
                    .ok()
            })
            .unwrap_or(0);
        let (mime, body) = if sample {
            assert!(first.starts_with("POST /v1/chat/completions "));
            for line in reader.by_ref().lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let mut data = vec![0; size];
            reader.read_exact(&mut data).unwrap();
            let data = String::from_utf8(data).unwrap();
            assert!(!data.contains("private instructions") && !data.contains("hidden=secret"));
            let json: serde_json::Value = serde_json::from_str(&data).unwrap();
            assert_eq!(json["messages"][1]["content"], "Hello, world!");
            assert_eq!(json["model"], "chosen");
            (
                "text/event-stream",
                "data: {\"choices\":[{\"delta\":{\"content\":\"success\"}}]}\n\ndata: [DONE]\n\n",
            )
        } else {
            assert!(first.starts_with("GET /v1/models "));
            (
                "application/json",
                r#"{"data":[{"id":"chosen"},{"id":"other"}]}"#,
            )
        };
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        let start = Instant::now();
        while s.ui.find("cancel-check").is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
            s.ui.frame(0.2);
        }
        assert!(
            matches!(s.ui.state.notice, Some((_, false))),
            "{:?}",
            s.ui.state.notice
        );
        if !sample {
            s.ui.click("models");
            s.ui.click("choice-0");
        }
    }
    assert!(
        s.ui.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|v| v.contains("success")))
    );
    assert_eq!(s.service.config.model, "local");
    assert!(
        TranslationHistoryStore::load_with_issues()
            .0
            .list()
            .is_empty()
    );
    s.ui.click("connection-save");
    s.apply();
    assert_eq!(s.service.config.model, "chosen");
}
