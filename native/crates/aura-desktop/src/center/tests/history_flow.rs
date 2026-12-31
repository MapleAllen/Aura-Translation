use super::*;
use archive::Action;
use aura_runtime::{
    config::{AppConfig, settings_dir},
    history::{TranslationHistoryStatus, TranslationHistoryStore},
};
use preferences::Field;
use std::fs;
use store::{Book, Change};

fn seed() {
    let mut h = TranslationHistoryStore::load_with_issues().0;
    let cfg = AppConfig::default();
    cfg.save().unwrap();
    for i in 1..=3 {
        h.record_success(
            &format!("entry {i}"),
            &format!("译文 {i}"),
            "English",
            "Chinese",
            &cfg,
            None,
        )
        .unwrap();
    }
}
fn visit(book: &mut Book, action: Action) -> archive::View {
    book.apply(Change::History(action))
        .unwrap()
        .history
        .unwrap()
}
fn managed() -> (
    Runtime<Center>,
    Book,
    std::sync::mpsc::Receiver<Option<Change>>,
) {
    let book = Book::management().unwrap();
    let (sender, rx) = std::sync::mpsc::channel();
    let center = Center::new(
        Appearance {
            theme: Theme::Light,
            english: true,
        },
        Source::Development(sender),
        book.snapshot(),
    );
    let mut rt = build(center).headless_runtime(MIN, Env::default());
    rt.window_focus(true);
    rt.frame(0.);
    (rt, book, rx)
}
fn complete(
    rt: &mut Runtime<Center>,
    book: &mut Book,
    rx: &std::sync::mpsc::Receiver<Option<Change>>,
) {
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    rt.update(move |s, tx| s.saved(result, tx));
    rt.frame(0.05);
}

#[test]
fn preview_search_is_independent_and_never_clears_hidden_history_without_confirmation() {
    let mut rt = window(MIN, Theme::Dark, false);
    ctrl(&mut rt, "4");
    ctrl(&mut rt, "f");
    rt.paste("睡眠");
    rt.frame(0.04);
    assert!(!rt.state.recent.view.records.is_empty());
    assert_eq!(rt.state.history, 1);
    assert!(rt.find("record-0").is_none());
    assert!(rt.find("copy-record").is_none());
    rt.click("clear-history");
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.recent.view.records.len(), 3);
    rt.click("history-search");
    press(&mut rt, Key::Escape);
    assert!(rt.find("record-0").is_some());
    rt.click("history-pair");
    rt.click("choice-3");
    assert!(rt.find("record-2").is_some());
    rt.click("history-status");
    rt.click("choice-2");
    assert!(rt.find("delete-record").is_none());
    rt.click("clear-history");
    rt.click("confirm");
    assert!(rt.state.recent.view.records.is_empty());
    rt.click("reset");
    rt.click("confirm");
    assert_eq!(rt.state.recent.view.records.len(), 3);
    assert!(!settings_dir().join("history.json").exists());
}

#[test]
fn development_loads_history_on_demand_and_discards_the_view_on_leave() {
    seed();
    let (mut rt, mut book, rx) = managed();
    assert!(rt.state.recent.view.records.is_empty());
    assert!(rx.try_recv().is_err());
    ctrl(&mut rt, "4");
    assert!(rt.state.saving.is_some());
    complete(&mut rt, &mut book, &rx);
    assert_eq!(rt.state.recent.view.records.len(), 3);
    rt.click("record-1");
    rt.click("delete-record");
    rt.click("dismiss");
    assert!(rx.try_recv().is_err());
    rt.click("delete-record");
    rt.click("confirm");
    complete(&mut rt, &mut book, &rx);
    let list = TranslationHistoryStore::load_with_issues().0.list();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|v| v.source_text != "entry 2"));
    assert!(!rt.state.recent.view.records[0].reroute);
    assert!(book.replay(0, false).is_ok());
    let issues = rt.a11y_audit_with(&rune::A11yAuditOptions::all());
    assert!(issues.is_empty(), "{issues:?}");
    ctrl(&mut rt, "f");
    rt.paste("entry");
    rt.frame(0.03);
    rt.ime(Ime::Preedit("abc".into(), Some((3, 3)), vec![]));
    rt.frame(0.03);
    ctrl(&mut rt, "3");
    assert_eq!(rt.state.page, Page::History);
    rt.ime(Ime::Preedit(String::new(), None, vec![]));
    rt.frame(0.03);
    rt.click("profiles");
    assert!(matches!(
        rx.try_recv(),
        Ok(Some(Change::History(Action::Leave)))
    ));
    assert!(rt.state.recent.view.records.is_empty());
    assert!(rt.state.recent.query.text.is_empty());
    book.forget_history();
    assert_eq!(
        book.apply(Change::History(Action::Clear)).err(),
        Some(archive::STALE)
    );
    assert_eq!(
        Book::open()
            .unwrap()
            .apply(Change::History(Action::Open))
            .err(),
        Some(archive::UNAVAILABLE)
    );
}

#[test]
fn history_rechecks_file_and_original_service_before_actions_without_exposing_error_details() {
    seed();
    let path = settings_dir().join("history.json");
    let mut rows = TranslationHistoryStore::load_with_issues().0.list();
    rows[0].status = TranslationHistoryStatus::Error;
    rows[0].error_message = Some("sensitive server detail".into());
    rows[0].translated_text = "sensitive error body".into();
    rows[0].api_base_url = "https://example.invalid/?secret=fixture".into();
    rows[0].model = "stdio:private".into();
    fs::write(&path, serde_json::to_vec(&rows).unwrap()).unwrap();
    let mut book = Book::management().unwrap();
    let view = visit(&mut book, Action::Open);
    assert!(!view.records[0].success);
    assert!(view.records[0].result.is_empty());
    assert!(!view.records[0].service.contains("private"));
    assert!(view.records[0].reroute);
    assert!(book.replay(0, false).is_err());
    rows[1].source_text = "replaced".into();
    let changed = serde_json::to_vec(&rows).unwrap();
    fs::write(&path, &changed).unwrap();
    assert_eq!(book.replay(1, true).err(), Some(archive::STALE));
    for action in [Action::Delete(2), Action::Clear] {
        assert_eq!(
            book.apply(Change::History(action)).err(),
            Some(archive::STALE)
        );
    }
    assert_eq!(fs::read(&path).unwrap(), changed);
}

#[test]
fn damaged_history_is_repaired_only_after_fresh_confirmation_and_backup() {
    let mut book = Book::management().unwrap();
    let path = settings_dir().join("history.json");
    fs::write(&path, b"{broken").unwrap();
    let view = visit(&mut book, Action::Open);
    assert!(view.failed && view.repairable);
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    fs::write(&path, b"{other").unwrap();
    assert_eq!(
        book.apply(Change::History(Action::Repair)).err(),
        Some(archive::STALE)
    );
    assert_eq!(fs::read(&path).unwrap(), b"{other");
    assert!(visit(&mut book, Action::Open).repairable);
    let repaired = visit(&mut book, Action::Repair);
    assert_eq!(
        fs::read(settings_dir().join(repaired.backup.unwrap())).unwrap(),
        b"{other"
    );
    assert!(TranslationHistoryStore::load_with_issues().1.is_empty());
    fs::write(&path, br#"{"version":99}"#).unwrap();
    assert!(!visit(&mut book, Action::Open).repairable);
    assert!(book.apply(Change::History(Action::Repair)).is_err());
    assert_eq!(fs::read(&path).unwrap(), br#"{"version":99}"#);
}

#[test]
fn all_privacy_and_trigger_controls_are_visible_at_minimum_size() {
    let (mut rt, _, _) = managed();
    rt.click("settings");
    let [_, y, _, h] = bounds(&rt, "setting-Clipboard");
    assert!(
        y + h <= MIN.1 - style::FOOTER,
        "clipboard control bottom: {}",
        y + h
    );
    rt.click("setting-Clipboard");
    assert_eq!(
        rt.state.layer,
        Some(Layer::Dialog(Dialog::Setting(Field::Clipboard, 1)))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(rt.state.tr("启用复制后翻译")))
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(rt.state.tr("已开启")))
    );
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.settings.selected(Field::Clipboard), Some(0));
}

#[test]
fn privacy_controls_confirm_before_commit_and_keep_shortcuts_and_storage_scopes_separate() {
    seed();
    let path = settings_dir().join("history.json");
    let before = fs::read(&path).unwrap();
    let (mut rt, mut book, rx) = managed();
    ctrl(&mut rt, "5");
    let audit = rune::A11yAuditOptions::all();
    for key in ["setting-Scope", "setting-Keep", "setting-Days"] {
        rt.click(key);
        let issues = rt.a11y_audit_with(&audit);
        assert!(issues.is_empty(), "{issues:?}");
        press(&mut rt, Key::Escape);
    }
    rt.click("setting-Scope");
    rt.click("choice-1");
    rt.click("dismiss");
    assert!(rx.try_recv().is_err());
    rt.click("setting-Scope");
    rt.click("choice-2");
    assert!(rt.state.layer.is_none());
    complete(&mut rt, &mut book, &rx);
    assert!(rt.find("setting-Keep").is_none());
    assert!(!AppConfig::load_with_issues().0.desktop.records(false));
    assert!(book.apply(Change::Setting(Field::Keep, 0)).is_err());
    assert!(book.apply(Change::Setting(Field::Limit, 50)).is_err());
    assert!(
        Book::open()
            .unwrap()
            .apply(Change::Setting(Field::Guard, 0))
            .is_err()
    );
    for (field, index) in [
        (Field::Local, 1),
        (Field::Guard, 1),
        (Field::Limit, 0),
        (Field::Selection, 1),
        (Field::Modifier, 2),
        (Field::Clipboard, 1),
    ] {
        book.apply(Change::Setting(field, index)).unwrap();
    }
    let cfg = AppConfig::load_with_issues().0;
    assert!(cfg.desktop.local_only && cfg.aura_guard_enabled && cfg.aura_mode_enabled);
    assert_eq!(cfg.desktop.trigger("fixture"), "modifier");
    assert_eq!(cfg.desktop.modifier, "Shift");
    assert_eq!(cfg.desktop.limit, 500);
    assert_eq!(visit(&mut book, Action::Open).records.len(), 3);
    assert!(book.snapshot().entries[0].blocked);
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(!settings_dir().join("profiles.json").exists());
}
