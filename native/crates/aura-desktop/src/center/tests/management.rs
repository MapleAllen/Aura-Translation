use super::*;
use aura_runtime::{
    config::{AppConfig, settings_dir},
    desktop::{Preferences, Rule},
    profiles::TranslationProfilesStore,
};
use rules::{Edit, Request};
use store::{Book, Change, Fields, Origin};

#[test]
fn glossary_tab_keeps_each_draft_and_reports_the_conflicting_line() {
    let mut rt = window(MIN, Theme::Light, true);
    rt.click("profiles");
    rt.click("terms-tab");
    rt.paste("Rust = 铁锈\n\nrust → Rust");
    rt.frame(0.03);
    rt.click("prompt-tab");
    assert_eq!(
        rt.state.draft.prompt.text,
        rt.state.entries[0].fields.prompt
    );
    rt.click("apps");
    rt.click("confirm");
    assert_eq!(rt.state.page, Page::Profiles);
    assert_eq!(rt.state.notice, Some((store::TERM_CONFLICT, true)));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|v| v.starts_with("Line 3:")))
    );
    assert!(rt.state.entries[0].fields.terms.is_empty());
    rt.update(|s, _| s.draft.terms.replace_text("Rust = Rust\nUI → 界面"));
    rt.frame(0.05);
    ctrl(&mut rt, "s");
    assert_eq!(rt.state.entries[0].fields.terms, "Rust = Rust\nUI → 界面");
    rt.click("duplicate");
    assert_eq!(rt.state.draft.terms.text, "Rust = Rust\nUI → 界面");
    rt.update(|s, _| s.draft.terms.replace_text("seal = 印章"));
    rt.frame(0.05);
    rt.click("save");
    assert_eq!(rt.state.entries[3].fields.terms, "seal = 印章");
    rt.click("profile-0");
    assert_eq!(rt.state.draft.terms.text, "Rust = Rust\nUI → 界面");
    rt.click("new");
    assert!(rt.state.draft.terms.text.is_empty());
}

#[test]
fn glossary_composition_and_dirty_close_keep_uncommitted_text() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("profiles");
    rt.click("terms-tab");
    rt.paste("UI = ");
    rt.ime(Ime::Preedit("jie".into(), Some((3, 3)), vec![]));
    rt.frame(0.03);
    assert!(rt.state.composing());
    ctrl(&mut rt, "3");
    ctrl(&mut rt, "s");
    assert_eq!(rt.state.layer, None);
    assert_eq!(rt.state.notice, None);
    rt.ime(Ime::Commit("界面".into()));
    rt.frame(0.03);
    rt.update(|s, tx| assert!(matches!(s.close_request(tx), CloseResponse::Defer)));
    rt.frame(0.03);
    rt.click("dismiss");
    assert_eq!(rt.state.draft.terms.text, "UI = 界面");
    rt.click("apps");
    rt.click("discard");
    rt.click("profiles");
    assert!(rt.state.draft.terms.text.is_empty());
}

#[test]
fn worker_preserves_legacy_notes_but_validates_new_terms_before_writing() {
    let mut config = AppConfig::default();
    config.recipe.terms = "Old glossary notes\nCat=猫".into();
    config.save().unwrap();
    let mut book = Book::open().unwrap();
    let save = |terms: &str| Change::Save {
        base: "default".into(),
        origin: Origin::Existing,
        fields: Fields {
            name: "Renamed".into(),
            terms: terms.into(),
            ..Fields::blank()
        },
    };
    book.apply(save(&config.recipe.terms)).unwrap();
    for (bad, reason) in [
        ("bad line", store::TERM_FORMAT),
        ("abc →   ", store::TERM_FORMAT),
        (" = empty", store::TERM_FORMAT),
        ("ID=甲\n id → 乙", store::TERM_CONFLICT),
        ("id=\0", store::INVALID_TERMS),
        (&"x".repeat(32001), store::INVALID_TERMS),
    ] {
        assert_eq!(book.apply(save(bad)).err(), Some(reason));
        assert_eq!(
            AppConfig::load_with_issues().0.recipe.terms,
            config.recipe.terms
        );
    }
    let valid = "CHIP → 芯片\n\nchip = 芯片\ncode=a=b";
    book.apply(save(valid)).unwrap();
    assert_eq!(
        Book::open().unwrap().snapshot().entries[0].fields.terms,
        valid
    );
    book.apply(save("")).unwrap();
    assert!(AppConfig::load_with_issues().0.recipe.terms.is_empty());
}

#[test]
fn sample_rules_follow_profiles_default_scope_and_filters_without_disk_access() {
    let mut rt = window(MIN, Theme::Dark, false);
    rt.click("apps");
    assert!(rt.find("add-app").is_none() && rt.find("refresh-apps").is_none());
    rt.click("binding-0");
    rt.click("choice-2");
    assert_eq!(rt.state.state.active, 0);
    assert!(rt.state.entries[1].bound);
    rt.click("trigger-0");
    rt.click("choice-3");
    assert_eq!(rt.state.state.rules.items[0].rule.trigger, "instant");
    rt.click("app-filter");
    rt.click("choice-3");
    assert!(rt.find("allow-1").is_none());
    rt.click("profiles");
    rt.click("profile-1");
    rt.click("delete");
    assert_eq!(rt.state.notice, Some((store::BOUND, true)));
    rt.click("apps");
    rt.click("restore-0");
    assert!(!rt.state.entries[1].bound);
    assert!(rt.find("allow-0").is_none());
    rt.click("app-filter");
    rt.click("choice-0");
    rt.click("default-on");
    assert_eq!(rt.state.state.rules.allowed(), 0);
    rt.click("allow-1");
    rt.click("default-on");
    assert_eq!(rt.state.state.rules.allowed(), 4);
    assert!(rt.state.state.rules.items[1].enabled);
    rt.click("reset");
    rt.click("confirm");
    assert_eq!(rt.state.filter, 0);
    assert_eq!(rt.state.state.rules.allowed(), 4);
}

fn apply(book: &mut Book, edit: Edit) -> store::Snapshot {
    book.apply(Change::Apps(Request::Apply(edit))).unwrap()
}
fn seeded() -> Book {
    let mut c = AppConfig::default();
    c.desktop.selection = "icon".into();
    c.desktop.history = "none".into();
    c.desktop.rules.insert(
        r"c:\tools\reader.exe".into(),
        Rule {
            name: "Reader".into(),
            enabled: Some(false),
            ..Default::default()
        },
    );
    c.save().unwrap();
    Book::open().unwrap()
}
#[test]
fn persisted_rules_refine_only_permitted_triggers_and_never_change_active_profile() {
    let mut book = seeded();
    let path = r"c:\tools\reader.exe";
    let new = book
        .apply(Change::Save {
            base: "default".into(),
            origin: Origin::New,
            fields: Fields {
                name: "Tech".into(),
                terms: "API = 接口".into(),
                ..Fields::blank()
            },
        })
        .unwrap();
    let id = new.entries[1].id.clone();
    let file = settings_dir().join("profiles.json");
    let before = std::fs::read(&file).unwrap();
    apply(&mut book, Edit::Profile(0, Some(1)));
    apply(&mut book, Edit::Trigger(0, 3));
    assert_eq!(AppConfig::load_with_issues().0.desktop.trigger(path), "off");
    apply(&mut book, Edit::Permission(0, None));
    let mut cfg = AppConfig::load_with_issues().0;
    assert_eq!(cfg.active_profile_id, "default");
    assert_eq!(cfg.desktop.history, "none");
    assert_eq!(cfg.desktop.trigger(path), "instant");
    assert_eq!(cfg.desktop.rule(path).unwrap().profile, id);
    assert_eq!(cfg.desktop.trigger(r"d:\tools\reader.exe"), "icon");
    cfg.desktop.paused_until = u64::MAX;
    assert_eq!(cfg.desktop.trigger(path), "off");
    cfg.desktop.paused_until = 0;
    cfg.desktop.selection = "off".into();
    assert_eq!(cfg.desktop.trigger(path), "off");
    assert!(
        crate::service::apply_app_profile(&mut cfg, &TranslationProfilesStore::default(), path)
            .is_err()
    );
    let mut reopened = Book::open().unwrap();
    assert_eq!(
        reopened.apply(Change::Delete(id.clone())).err(),
        Some(store::BOUND)
    );
    apply(&mut reopened, Edit::Default(false));
    assert!(!AppConfig::load_with_issues().0.desktop.allows(path));
    apply(&mut reopened, Edit::Reset(0));
    assert!(AppConfig::load_with_issues().0.desktop.rules.is_empty());
    assert_eq!(std::fs::read(file).unwrap(), before);
    reopened.apply(Change::Delete(id)).unwrap();
}

#[test]
fn catalog_groups_updates_but_keeps_distinct_installs_and_private_directories_out_of_labels() {
    let mut prefs = Preferences::default();
    let mut catalog = rules::Catalog::saved(&prefs);
    catalog.refresh(
        &prefs,
        vec![
            r"c:\private\reader\app-1.2.3\reader.exe".into(),
            r"c:\private\reader\app-2.1\reader.exe".into(),
            r"d:\other\reader\reader.exe".into(),
            r"c:\private\setup.exe".into(),
            r"\\remote\share\reader.exe".into(),
            "self".into(),
        ],
    );
    let rows = catalog.summary(&prefs, false).items;
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].name, rows[1].name);
    assert!(
        rows.iter()
            .all(|a| a.file == "reader.exe" && !a.name.contains("private"))
    );
    catalog
        .update(
            &mut prefs,
            Edit::Permission(0, Some(false)),
            &TranslationProfilesStore::default(),
        )
        .unwrap();
    assert!(!prefs.app_enabled(r"c:\private\reader\app-4.1\reader.exe"));
    assert!(prefs.app_enabled(r"d:\other\reader\reader.exe"));
}

#[test]
fn development_app_changes_require_confirmation_and_retain_errors_on_locked_config() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut book = seeded();
    let (send, rx) = std::sync::mpsc::channel();
    let center = Center::new(
        Appearance {
            theme: Theme::Light,
            english: true,
        },
        Source::Development(send),
        book.snapshot(),
    );
    let mut rt = build(center).headless_runtime(MIN, Env::default());
    rt.window_focus(true);
    rt.frame(0.);
    rt.click("apps");
    ctrl(&mut rt, "1");
    assert_eq!(rt.state.page, Page::Apps);
    assert!(rt.find("overview").is_none());
    let audit = rune::A11yAuditOptions::all();
    for key in [
        "binding-0",
        "trigger-0",
        "app-filter",
        "allow-0",
        "restore-0",
        "default-on",
    ] {
        rt.click(key);
        let issues = rt.a11y_audit_with(&audit);
        assert!(issues.is_empty(), "{key}: {issues:?}");
        press(&mut rt, Key::Escape);
        assert!(rx.try_recv().is_err());
    }
    rt.click("allow-0");
    rt.click("confirm");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(settings_dir().join("config.json"))
        .unwrap();
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    assert_eq!(result.err(), Some(store::FAILED));
    drop(lock);
    rt.update(|s, tx| s.saved(Err(store::FAILED), tx));
    rt.frame(0.05);
    assert!(!rt.state.state.rules.items[0].enabled);
    rt.click("confirm");
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    rt.update(move |s, tx| s.saved(result, tx));
    rt.frame(0.05);
    assert!(rt.state.layer.is_none() && rt.state.saving.is_none());
    assert!(
        AppConfig::load_with_issues()
            .0
            .desktop
            .app_enabled(r"c:\tools\reader.exe")
    );
    assert!(!settings_dir().join("profiles.json").exists());
}

#[test]
fn add_exe_is_explicit_and_rejects_invalid_files_without_creating_a_rule() {
    let mut book = Book::open().unwrap();
    let (send, rx) = std::sync::mpsc::channel();
    let center = Center::new(
        Appearance {
            theme: Theme::Dark,
            english: false,
        },
        Source::Development(send),
        book.snapshot(),
    );
    let mut rt = build(center).headless_runtime(INITIAL, Env::default());
    rt.window_focus(true);
    rt.frame(0.);
    rt.click("apps");
    rt.click("add-app");
    assert!(!rt.file_dialog().unwrap().1.add_to_recent);
    rt.resolve_file_dialog(None).unwrap();
    rt.frame(0.05);
    assert!(rx.try_recv().is_err());
    for bad in [
        "reader.exe",
        r"\\remote\reader.exe",
        r"c:\bad\..\reader.exe",
    ] {
        assert_eq!(
            book.apply(Change::Apps(Request::Add(bad.into()))).err(),
            Some(rules::INVALID)
        );
    }
    let exe = settings_dir().join("Example.EXE");
    std::fs::write(&exe, b"not executable").unwrap();
    rt.click("add-app");
    rt.resolve_file_dialog(Some(exe.clone())).unwrap();
    rt.frame(0.05);
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    rt.update(move |s, tx| s.saved(result, tx));
    rt.frame(0.05);
    assert_eq!(rt.state.state.rules.items[0].file, "example.exe");
    assert!(AppConfig::load_with_issues().0.desktop.rules.is_empty());
    apply(&mut book, Edit::Permission(0, Some(false)));
    assert!(
        !AppConfig::load_with_issues()
            .0
            .desktop
            .app_enabled(&exe.to_string_lossy().to_lowercase())
    );
}

#[test]
fn stale_settings_and_local_only_block_rule_changes_without_leaking_or_rerouting() {
    let mut book = seeded();
    let mut changed = AppConfig::load_with_issues().0;
    changed.desktop.local_only = true;
    changed.save().unwrap();
    assert_eq!(
        book.apply(Change::Apps(Request::Apply(Edit::Default(false))))
            .err(),
        Some(store::CHANGED)
    );
    let mut book = Book::open().unwrap();
    assert!(book.snapshot().entries[0].blocked);
    assert!(
        book.apply(Change::Apps(Request::Apply(Edit::Profile(0, Some(0)))))
            .is_err()
    );
    assert!(
        book.apply(Change::Apps(Request::Apply(Edit::Profile(0, Some(100)))))
            .is_err()
    );
    assert!(
        book.apply(Change::Apps(Request::Apply(Edit::Trigger(0, 99))))
            .is_err()
    );
    assert_eq!(AppConfig::load_with_issues().0, changed);
}
