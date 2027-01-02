use super::*;
use crate::editor::{self, HistoryAction};
use aura_runtime::{ReplayDestination, editor::Draft};

fn isolated(config: AppConfig) -> Service {
    let mut profiles = TranslationProfilesStore::default();
    profiles
        .profiles
        .push(aura_runtime::profiles::TranslationProfile::from_config(
            "default", "Test", &config,
        ));
    Service {
        runtime: Runtime::isolated().unwrap(),
        scope: RuntimeScope::NativeDev,
        config,
        history: Some(TranslationHistoryStore::load_with_issues().0),
        profiles,
        requests: Default::default(),
        active: None,
        editing: None,
        remote: false,
        stdio: false,
        version: None,
    }
}

#[test]
fn tray_does_not_retain_the_persistent_history_after_startup_or_replay() {
    let (config, _, server) = aura_runtime::fixture::local();
    config.save().unwrap();
    let mut opts = Options::parse(["--listen".to_string()].into_iter()).unwrap();
    let (mut service, _) = Service::load(
        &mut opts,
        RuntimeScope::NativeDev,
        Runtime::isolated().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert!(service.history.is_none());
    let (send, rx) = std::sync::mpsc::channel();
    let draft = Draft {
        profile: "default".into(),
        source: "auto".into(),
        target: "Chinese".into(),
        text: aura_runtime::fixture::SOURCE.into(),
    };
    let route = ReplayDestination::from_config(&config);
    service.manual(1, draft, &route, send).unwrap();
    loop {
        if let Event::Complete(1, done) =
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
        {
            assert_eq!(
                done.as_ref().unwrap().translated_text,
                aura_runtime::fixture::OUTPUT
            );
            assert!(!service.finish(1, &done));
            break;
        }
    }
    server.join().unwrap();
    assert!(service.history.is_none());
    assert_eq!(
        TranslationHistoryStore::load_with_issues().0.list().len(),
        1
    );
}

#[test]
fn stdio_execution_requires_both_the_reviewed_command_and_credential_source() {
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:fixture.exe".into(),
        model: "translate".into(),
        ..Default::default()
    };
    c.recipe.approved = c.api_base_url.clone();
    c.recipe.env_name = "TEST_KEY".into();
    let mut service = isolated(c.clone());
    service.remote = true;
    service.stdio = true;
    assert!(service.authorize(&mut c).is_err());
    c.recipe.stdio_approval = Some(desktop::StdioApproval::confirmed(&c));
    service.authorize(&mut c).unwrap();
    c.api_key = "synthetic".into();
    assert!(service.authorize(&mut c).is_err());
    c.api_key.clear();
    c.recipe.env_name = "OTHER_KEY".into();
    assert!(service.authorize(&mut c).is_err());
}

#[test]
fn editor_replay_checks_current_and_original_stdio_launch_before_dispatch() {
    let mut c = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:fixture".into(),
        model: "translate".into(),
        ..Default::default()
    };
    c.desktop.local_only = false;
    c.recipe.approved = c.api_base_url.clone();
    c.recipe.args = vec!["a".into()];
    c.recipe.stdio_approval = Some(
        serde_json::from_value(serde_json::json!({
            "command":"stdio:fixture","args":["a"],"env_name":"","use_api_key":false
        }))
        .unwrap(),
    );
    let mut service = isolated(c.clone());
    service.remote = true;
    service
        .history
        .as_mut()
        .unwrap()
        .record_success("hello", "你好", "English", "Chinese", &c, None)
        .unwrap();
    let e = service
        .editor_history(HistoryAction::List)
        .unwrap()
        .pop()
        .unwrap();
    let replay = editor::Replay {
        entry: Arc::new(e),
        original: true,
    };
    let approved = ReplayDestination::from_config(&c);
    let draft = Draft {
        profile: "default".into(),
        source: "auto".into(),
        target: "Chinese".into(),
        text: "hello".into(),
    };
    let resolve = |s: &Service| s.editor_intent(draft.clone(), &approved, Some(&replay));
    assert!(resolve(&service).is_err());
    service.stdio = true;
    assert_eq!(resolve(&service).unwrap().source_lang, "English");
    service.profiles.profiles[0].recipe.args[0] = "b".into();
    assert!(resolve(&service).is_err());
    c.recipe.args[0] = "b".into();
    assert!(
        service
            .editor_intent(
                draft.clone(),
                &ReplayDestination::from_config(&c),
                Some(&replay)
            )
            .is_err()
    );
    service.profiles.profiles[0].recipe.args[0] = "a".into();
    service.editor_history(HistoryAction::Clear).unwrap();
    assert!(resolve(&service).is_err());
}

#[test]
fn editor_storage_respects_session_only_and_revoked_settings() {
    let mut service = isolated(AppConfig::default());
    let draft = Draft {
        profile: "default".into(),
        source: "auto".into(),
        target: "Chinese".into(),
        text: "test".into(),
    };
    service.editor_save(Some(&draft)).unwrap();
    assert!(aura_runtime::editor::load_draft().unwrap().is_none());
    service.version = Some(Revision::new(
        aura_runtime::scope::SettingsVersion::capture().unwrap(),
    ));
    service.config.desktop.history = "none".into();
    service.editor_save(Some(&draft)).unwrap();
    assert!(aura_runtime::editor::load_draft().unwrap().is_none());
    service.config.desktop.history = "manual".into();
    service.editor_save(Some(&draft)).unwrap();
    assert_eq!(
        service.editor_seed(true).saved.unwrap(),
        Some(draft.clone())
    );
    service.config.save().unwrap();
    assert!(service.editor_save(None).is_err());
    assert_eq!(aura_runtime::editor::load_draft().unwrap(), Some(draft));
}

#[test]
fn manual_result_requires_authorization_and_records_only_one_completed_request() {
    use aura_runtime::fixture;
    let (mut config, text, server) = fixture::local();
    config.desktop.history = "manual".into();
    let mut service = isolated(config);
    let draft = Draft {
        profile: service.config.active_profile_id.clone(),
        source: service.config.source_lang.clone(),
        target: service.config.target_lang.clone(),
        text,
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let route = ReplayDestination::from_config(&service.config);
    service.scope = RuntimeScope::NativeDshDev;
    service.config.setup_completed = false;
    assert!(
        service
            .manual(1, draft.clone(), &route, tx.clone())
            .is_err()
    );
    service.scope = RuntimeScope::NativeDev;
    let mut stale = route.clone();
    stale.model.push('x');
    assert!(
        service
            .manual(2, draft.clone(), &stale, tx.clone())
            .is_err()
    );
    assert!(service.active.is_none() && rx.try_recv().is_err());
    service.manual(3, draft, &route, tx).unwrap();
    let mut stream = String::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
            Event::Delta(3, buf) => stream.push_str(&std::mem::take(&mut *buf.lock().unwrap())),
            Event::Complete(3, result) => {
                assert_eq!(stream, fixture::OUTPUT);
                assert_eq!(result.as_ref().unwrap().translated_text, stream);
                assert!(!service.finish(3, &result));
                assert!(!service.finish(3, &result));
                break;
            }
            _ => panic!("unexpected manual translation event"),
        }
    }
    server.join().unwrap();
    let list = service.history.unwrap().list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].source_text, fixture::SOURCE);
}

#[test]
fn shell_loopback_selection() {
    use crate::{
        session::Session,
        shared::{CursorAnchor, Source},
    };
    use aura_runtime::fixture;
    let (mut config, text, server) = fixture::local();
    config.desktop.history = "all".into();
    let target = Target {
        source: Source::fixture("fixture", 1, 2),
        point: CursorAnchor { x: 0., y: 0. },
    };
    let mut session = Session::default();
    let id = session.begin(target);
    session.offer(id, Some(&text)).unwrap();
    session.accept(id).unwrap();
    assert!(session.confirm(id, Some(&text), std::time::Instant::now()));
    let mut service = isolated(config.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    service
        .dispatch(id, &text, config, true, tx, || true)
        .unwrap();
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
            Event::Delta(i, s) => {
                session
                    .update(i, |p| {
                        p.output.push_str(&std::mem::take(&mut *s.lock().unwrap()))
                    })
                    .unwrap();
            }
            Event::Complete(i, result) => {
                let done = result.as_ref().unwrap();
                assert_eq!(session.panel().unwrap().output, fixture::OUTPUT);
                assert_eq!(done.translated_text, fixture::OUTPUT);
                assert_eq!(done.usage.as_ref().unwrap().total_tokens, 6);
                session.update(i, |p| p.done = true).unwrap();
                assert_eq!(session.copy(id), Some(fixture::OUTPUT));
                assert!(!service.finish(id, &result));
                assert!(!service.finish(id, &result));
                assert!(service.requests.register(id).is_err());
                assert_eq!(
                    TranslationHistoryStore::load_with_issues().0.list().len(),
                    1
                );
                break;
            }
            _ => panic!("unexpected event"),
        }
    }
    server.join().unwrap();
}
