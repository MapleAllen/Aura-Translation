use super::*;

const SAVE: Action = Action::Save(Next::Stay);

fn request(c: &AppConfig) -> Submission {
    Submission {
        values: Config::read(c),
        key: String::new(),
        remove: false,
        confirmed: true,
        migration_only: false,
    }
}

#[test]
fn mcp_approval_is_bound_to_the_command_arguments_and_environment() {
    let c = AppConfig::default();
    let mut q = request(&c);
    q.values.kind = 5;
    q.values.address = "fixture.exe".into();
    q.values.args = "--test\none argument".into();
    q.values.env = "TEST_TOKEN".into();
    q.values.model = "translate".into();
    q.confirmed = false;
    let retry = |confirmed| Submission {
        values: q.values.clone(),
        key: "fixture".into(),
        remove: false,
        confirmed,
        migration_only: false,
    };
    assert!(retry(false).prepare(c.clone(), SAVE).is_err());
    let (mut next, _) = retry(true).prepare(c, SAVE).unwrap();
    assert_eq!(next.recipe.args, ["--test", "one argument"]);
    assert!(next.recipe.stdio_approval.as_ref().unwrap().matches(&next));
    next.recipe.args.push("changed".into());
    assert!(!next.recipe.stdio_approval.as_ref().unwrap().matches(&next));
    next.recipe.args.pop();
    next.api_key.clear();
    assert!(!next.recipe.stdio_approval.as_ref().unwrap().matches(&next));
    next.recipe.args = vec!["--first".into(), "two\nlines".into(), String::new()];
    let (resaved, _) = request(&next).prepare(next.clone(), SAVE).unwrap();
    assert_eq!(resaved.recipe.args, next.recipe.args);
}

#[test]
fn provider_defaults_and_local_only_rules_apply_before_discovery() {
    let mut c = AppConfig::default();
    let mut f = Form::new(Config::read(&c));
    for kind in [1, 0, 2, 3, 4, 5] {
        f.key.insert("test-secret");
        f.choose(List::Provider, kind);
        assert!(f.key.text.is_empty() && f.key.is_secure());
        if kind != 5 {
            assert_eq!(f.address.text, provider(kind).default_base_url());
        }
        if kind == 5 {
            f.address.insert("example.exe");
        }
        c.desktop.local_only = true;
        let request = Submission {
            values: f.values(),
            key: String::new(),
            remove: false,
            confirmed: true,
            migration_only: false,
        };
        assert_eq!(
            request.prepare(c.clone(), Action::Discover).is_ok(),
            matches!(kind, 2 | 3)
        );
    }
}

#[test]
fn migration_consent_cannot_authorize_other_operations_or_changed_forms() {
    let c = AppConfig {
        api_key_storage: ApiKeyStorage::LegacyPlaintext,
        api_key: "old-fixture".into(),
        ..Default::default()
    };
    let submission = || Submission {
        migration_only: true,
        ..request(&c)
    };
    assert!(submission().prepare(c.clone(), SAVE).is_ok());
    for action in [Action::Discover, Action::Sample] {
        assert!(submission().prepare(c.clone(), action).is_err());
    }
    let mut stale = submission();
    stale.values.model.push_str("-changed");
    assert!(stale.prepare(c.clone(), SAVE).is_err());
    let mut unconfirmed = submission();
    unconfirmed.confirmed = false;
    assert!(unconfirmed.prepare(c, SAVE).is_err());
}

#[test]
fn invalid_proxy_embedded_credentials_and_changed_destination_never_accept_the_previous_key() {
    let c = AppConfig {
        api_key: "test-secret".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        ..Default::default()
    };
    let mut q = request(&c);
    q.values.proxy = ProxySettings::Custom {
        url: "http://user:secret@localhost:3000".into(),
    };
    assert!(q.prepare(c.clone(), Action::Discover).is_err());
    for address in [
        "https://localhost/?token=abc",
        "https://user:secret@localhost",
        "https://other.invalid",
    ] {
        let mut q = request(&c);
        q.values.address = address.into();
        q.key = "test-secret".into();
        assert!(q.prepare(c.clone(), Action::Discover).is_err());
    }
    let mut q = request(&c);
    q.values.kind = 3;
    q.values.address = "http://127.0.0.1:8080".into();
    let (next, _) = q.prepare(c, SAVE).unwrap();
    assert!(next.api_key.is_empty());
}

#[test]
fn interrupted_key_cannot_be_reused_probed_or_moved() {
    let c = AppConfig::default();
    let mut staged = c.clone();
    staged.api_key = "interrupted-fixture".into();
    drop(secrets::stage_api_key(&mut staged, &c).unwrap().unwrap());
    assert!(request(&c).prepare(c.clone(), SAVE).is_err());
    for action in [Action::Sample, Action::Discover, SAVE] {
        let mut q = request(&c);
        q.key = "new-fixture".into();
        if action == SAVE {
            q.values.address = "https://another.invalid".into();
        }
        assert_eq!(q.prepare(c.clone(), action).err(), Some(REPAIR));
    }
    assert!(secrets::credential_pending(&c).unwrap());
}
