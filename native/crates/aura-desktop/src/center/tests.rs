use super::*;
use rune::{Env, Ime, Mods, Runtime};
mod history_flow;
mod management;

fn window(size: (f32, f32), theme: Theme, english: bool) -> Runtime<Center> {
    let mut rt = application(Appearance { theme, english }).headless_runtime(size, Env::default());
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    rt.window_focus(true);
    rt.frame(0.);
    rt
}
fn bounds(rt: &Runtime<Center>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .0
}
fn press(rt: &mut Runtime<Center>, key: Key) {
    let ev = KeyEvent::from(key);
    rt.key(ev.clone());
    rt.frame(0.02);
    rt.key_up(ev);
    rt.frame(0.02);
}
fn ctrl(rt: &mut Runtime<Center>, key: &str) {
    let ev = KeyEvent {
        key: Key::Command(key.chars().next().unwrap()),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    };
    rt.key(ev.clone());
    rt.frame(0.02);
    rt.key_up(ev);
    rt.frame(0.02);
}

#[test]
fn preview_never_accepts_service_or_listener_flags() {
    for arg in [
        "--local-port=8080",
        "--source-pid=42",
        "--listen",
        "--approve-stdio",
        "--allow-remote",
        "--editor",
    ] {
        assert!(Appearance::parse([arg.to_owned()].into_iter()).is_err())
    }
}

#[test]
fn keyboard_commits_one_choice_and_hands_focus_back() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("profile");
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.state.active, 0);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.layer, None);
    assert_eq!(rt.state.state.active, 1);
    rt.update(|_, tx| assert_eq!(tx.focused(), Some("profile")));
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.layer, Some(Layer::Menu(Menu::Profile)));
    press(&mut rt, Key::Up);
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.layer, None);
    assert_eq!(rt.state.state.active, 1);
}

#[test]
fn both_languages_fit_the_minimum_and_default_views() {
    for size in [MIN, INITIAL] {
        for (theme, en) in [(Theme::Dark, false), (Theme::Light, true)] {
            let mut rt = window(size, theme, en);
            let rect = |rt: &Runtime<Center>, id: &str| {
                let [x, y, w, h] = bounds(rt, id);
                assert!(
                    x >= 0.
                        && y >= 0.
                        && w > 0.
                        && h >= 20.
                        && x + w <= size.0 + 0.5
                        && y + h <= size.1 + 0.5,
                    "{id}: {x} {y} {w} {h}"
                );
                [x, y, w, h]
            };
            assert_eq!(rect(&rt, "rail")[2], style::RAIL);
            assert_eq!(rect(&rt, "titlebar")[3], style::HEADER);
            for id in [
                "language",
                "theme",
                "pause",
                "sample",
                "manage",
                "profile",
                "service",
                "selection",
                "clipboard",
                "shortcut",
                "scope",
                "reset",
            ] {
                rect(&rt, id);
            }
            let [_, y, _, h] = rect(&rt, "scope");
            assert!(y + h <= size.1 - style::FOOTER);
            for menu in [
                Menu::Profile,
                Menu::Selection,
                Menu::Shortcut,
                Menu::Pause,
                Menu::Theme,
            ] {
                rt.click(&menu.anchor());
                rect(&rt, "choices");
                press(&mut rt, Key::Escape);
                assert!(rt.state.layer.is_none());
            }
            for page in Page::ALL {
                rt.click(page.id());
                assert_eq!(rt.state.page, page);
                if page == Page::Profiles {
                    rt.click("profile-2");
                    rect(&rt, "activate");
                }
            }
        }
    }
}

#[test]
fn overview_has_no_unnecessary_scroll_when_switching_density() {
    for size in [MIN, (880., 634.), (880., 635.), (960., 675.), INITIAL] {
        let rt = window(size, Theme::Light, true);
        let (_, max) = rt.scroll_max_f64("overview-body").unwrap();
        assert!(max < 1., "overview at {size:?} scrolls by {max} points");
    }
}

#[test]
fn pages_and_popups_pass_rune_accessibility_checks() {
    let audit = rune::A11yAuditOptions::all();
    for (theme, en) in [(Theme::Light, true), (Theme::Dark, false)] {
        let mut rt = window(MIN, theme, en);
        let mut issues = Vec::new();
        for page in Page::ALL {
            rt.click(page.id());
            issues.extend(rt.a11y_audit_with(&audit));
            if page == Page::Overview {
                for id in [
                    "profile",
                    "theme",
                    "selection",
                    "shortcut",
                    "pause",
                    "clipboard",
                    "reset",
                    "help",
                    "sample",
                ] {
                    rt.click(id);
                    issues.extend(rt.a11y_audit_with(&audit));
                    press(&mut rt, Key::Escape);
                }
            }
        }
        assert!(issues.is_empty(), "{issues:#?}");
    }
}

#[test]
fn system_theme_tracks_changes_until_an_explicit_theme_is_chosen() {
    let mut rt = window(MIN, Theme::System, false);
    let rail = |rt: &Runtime<Center>| {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("rail"))
            .unwrap()
            .fill
    };
    for dark in [true, false] {
        rt.set_system_dark(dark);
        rt.frame(0.25);
        assert_eq!(rail(&rt), style::Style::new(dark, MIN).rail);
    }
    rt.click("settings");
    rt.click("theme-Dark");
    rt.set_system_dark(true);
    rt.frame(0.25);
    rt.set_system_dark(false);
    rt.frame(0.25);
    assert_eq!(rail(&rt), style::Style::new(true, MIN).rail);
}

#[test]
fn profile_browsing_and_history_do_not_activate_a_profile() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("manage");
    rt.click("profile-1");
    assert_eq!(rt.state.browsing, 1);
    assert_eq!(rt.state.state.active, 0);
    rt.click("history");
    rt.click("record-2");
    rt.click("profiles");
    assert_eq!(rt.state.history, 2);
    assert_eq!(rt.state.browsing, 1);
    assert_eq!(rt.state.state.active, 0);
    rt.click("activate");
    rt.click("overview");
    assert_eq!(rt.state.state.active, 1);
    rt.click("sample");
    assert!(rt.find_by_role("dialog", "浮窗预览").is_ok());
    let elements = rt.elements();
    let shows = |text: &str| elements.iter().any(|e| e.text.as_deref() == Some(text));
    assert!(shows(PROFILES[1].result));
    assert!(!shows(PROFILES[1].original));
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.page, Page::Overview);
    assert_eq!(rt.state.layer, None);
}

#[test]
fn clipboard_is_explicit_and_pause_resume_preserves_trigger_choices() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("selection");
    rt.click("choice-3");
    assert_eq!(rt.state.state.status(), Status::Off);
    rt.click("clipboard");
    assert!(!rt.state.state.clipboard);
    ctrl(&mut rt, "5");
    assert_eq!(rt.state.page, Page::Overview);
    rt.click("dismiss");
    assert!(!rt.state.state.clipboard);
    rt.click("clipboard");
    rt.click("confirm");
    assert_eq!(rt.state.state.status(), Status::Ready);
    rt.click("pause");
    rt.click("choice-2");
    assert_eq!(rt.state.state.status(), Status::Paused);
    rt.click("pause");
    assert_eq!(rt.state.state.status(), Status::Ready);
    assert_eq!(rt.state.state.selection, 3);
    rt.click("clipboard");
    assert_eq!(rt.state.state.status(), Status::Off);
    rt.click("enable-selection");
    assert_eq!(rt.state.state.status(), Status::Ready);
}

#[test]
fn search_and_activation_scope_survive_navigation_and_ime() {
    let mut rt = window(MIN, Theme::System, true);
    ctrl(&mut rt, "3");
    assert_eq!(rt.state.page, Page::Apps);
    ctrl(&mut rt, "f");
    rt.paste("EDGE");
    rt.frame(0.05);
    assert!(rt.find("allow-0").is_none());
    assert!(rt.find("allow-1").is_some());
    rt.ime(Ime::Preedit("zhong".into(), Some((5, 5)), vec![]));
    rt.frame(0.02);
    assert!(rt.state.search.is_composing());
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.search.text, "EDGE");
    rt.ime(Ime::Preedit(String::new(), None, vec![]));
    rt.frame(0.02);
    rt.click("allow-1");
    assert!(!rt.state.state.rules.items[1].enabled);
    ctrl(&mut rt, "1");
    rt.click("scope");
    assert!(rt.find("allow-0").is_none());
    assert_eq!(rt.state.search.text, "EDGE");
    press(&mut rt, Key::Escape);
    assert!(rt.find("allow-0").is_some());
}

#[test]
fn inactive_reasons_and_reset_keep_appearance() {
    let mut rt = window(MIN, Theme::Dark, false);
    rt.click("theme");
    rt.click("choice-1");
    rt.click("language");
    assert_eq!(rt.state.appearance.theme, Theme::Light);
    assert!(rt.state.appearance.english);
    rt.click("scope");
    for i in 0..4 {
        rt.click(&format!("allow-{i}"));
    }
    rt.click("overview");
    assert_eq!(rt.state.state.status(), Status::NoApps);
    rt.click("service");
    rt.click("service-toggle");
    rt.click("overview");
    assert_eq!(rt.state.state.status(), Status::ServicePaused);
    rt.click("reset");
    rt.click("confirm");
    assert_eq!(rt.state.state.status(), Status::Ready);
    assert_eq!(rt.state.appearance.theme, Theme::Light);
    assert!(rt.state.appearance.english);
}

#[test]
fn timed_pause_advances_only_at_minute_boundaries_and_expires_after_sleep() {
    let mut rt = window(MIN, Theme::System, true);
    rt.click("pause");
    rt.click("choice-1");
    let Pause::Until {
        deadline,
        minutes: 30,
    } = rt.state.state.pause
    else {
        panic!("expected 30 minutes")
    };
    rt.update(|s, tx| {
        let pause = &mut s.state.pause;
        assert!(pause.refresh(deadline - Duration::from_millis(60001), tx));
        assert!(matches!(pause, Pause::Until { minutes: 2, .. }));
        assert!(pause.refresh(deadline - Duration::from_secs(60), tx));
        assert!(matches!(pause, Pause::Until { minutes: 1, .. }));
        assert!(!pause.refresh(deadline - Duration::from_millis(10), tx));
        assert!(pause.refresh(deadline + Duration::from_secs(77), tx));
        assert_eq!(s.state.status(), Status::Ready);
    });
}

#[test]
fn escape_and_outside_dismissal_never_apply_the_pending_action() {
    let mut rt = window(MIN, Theme::Light, false);
    rt.click("shortcut");
    rt.click("choice-1");
    assert_eq!(rt.state.state.shortcut, 1);
    rt.click("reset");
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.state.shortcut, 1);
    rt.click("clipboard");
    rt.pointer_down(200., 130.);
    rt.pointer_up(200., 130.);
    rt.frame(0.03);
    assert!(rt.state.layer.is_none());
    assert!(!rt.state.state.clipboard);
}

#[test]
fn new_profile_edits_languages_and_prompt_without_implicitly_activating() {
    let mut rt = window(MIN, Theme::Light, true);
    rt.click("profiles");
    ctrl(&mut rt, "n");
    rt.paste("  Research  ");
    rt.frame(0.05);
    rt.click("to");
    let [_, y, _, h] = bounds(&rt, "choices");
    assert!(y >= 0. && y + h <= MIN.1);
    rt.click("choice-2");
    rt.click("profile-prompt");
    rt.paste("keep citations\n保留公式");
    rt.frame(0.05);
    ctrl(&mut rt, "s");
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.state.active, 0);
    let f = &rt.state.entries[3].fields;
    assert_eq!(
        (&*f.name, &*f.to, &*f.prompt),
        ("Research", "Japanese", "keep citations\n保留公式")
    );
    rt.click("activate");
    rt.click("overview");
    rt.click("sample");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(PROFILES[2].original))
    );
    press(&mut rt, Key::Escape);
    rt.click("apps");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Research"))
    );
}

#[test]
fn dirty_navigation_cancel_discard_save_and_close_protect_the_right_draft() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("profiles");
    rt.click("duplicate");
    let copy = rt.state.draft.name.text.clone();
    assert_eq!(rt.state.draft.prompt.text, PROFILES[0].instruction);
    rt.click("profile-1");
    assert_eq!(
        rt.state.layer,
        Some(Layer::Dialog(Dialog::Unsaved(Next::Browse(1))))
    );
    rt.click("dismiss");
    assert_eq!(rt.state.draft.name.text, copy);
    rt.click("profile-2");
    rt.click("confirm");
    assert_eq!(rt.state.entries[3].fields.name, copy);
    assert_eq!(rt.state.browsing, 2);
    assert_eq!(rt.state.state.active, 0);
    rt.click("two-way");
    assert!(rt.state.dirty());
    rt.update(|s, tx| assert!(matches!(s.close_request(tx), CloseResponse::Defer)));
    rt.frame(0.05);
    press(&mut rt, Key::Escape);
    assert!(rt.state.dirty());
    ctrl(&mut rt, "4");
    rt.click("discard");
    assert_eq!(rt.state.page, Page::History);
    rt.click("profiles");
    assert!(!rt.state.draft.two_way());
    rt.click("profile-3");
    rt.click("delete");
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.entries.len(), 4);
    rt.click("delete");
    rt.click("confirm");
    assert_eq!(rt.state.entries.len(), 3);
    assert_eq!(rt.state.browsing, 0);
    assert!(rt.find("delete").is_none());
}

#[test]
fn discarding_a_new_profile_returns_to_the_browsed_profile() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("profiles");
    rt.click("profile-2");
    rt.click("new");
    rt.paste("临时方案");
    rt.frame(0.02);
    rt.click("cancel-edit");
    rt.click("discard");
    assert_eq!(rt.state.browsing, 2);
    assert_eq!(rt.state.draft.name.text, PROFILES[2].name);
    assert_eq!(rt.state.state.active, 0);
    assert!(!rt.state.dirty());
}

#[test]
fn name_and_language_errors_do_not_commit_or_leave_the_page() {
    let mut rt = window(MIN, Theme::Dark, true);
    rt.click("profiles");
    rt.click("new");
    rt.click("save");
    assert_eq!(rt.state.notice, Some((store::INVALID_NAME, true)));
    rt.update(|s, _| s.draft.name.replace_text(" everyday READING "));
    rt.frame(0.05);
    ctrl(&mut rt, "1");
    rt.click("confirm");
    assert_eq!(rt.state.notice, Some((store::DUPLICATE, true)));
    assert_eq!(rt.state.page, Page::Profiles);
    rt.update(|s, _| s.draft.name.replace_text("Test"));
    rt.frame(0.04);
    rt.click("from");
    rt.click("choice-1");
    rt.click("save");
    assert_eq!(
        rt.state.notice,
        Some(("原文语言和首选语言必须不同。", true))
    );
    rt.click("two-way");
    rt.click("to");
    rt.click("choice-1");
    rt.click("save");
    assert_eq!(
        rt.state.notice,
        Some(("第二语言和首选语言必须不同。", true))
    );
    assert_eq!(rt.state.entries.len(), 3);
    rt.click("to");
    rt.click("choice-2");
    rt.click("save");
    let f = &rt.state.entries[3].fields;
    assert_eq!(
        (&*f.from, &*f.to, &*f.second),
        ("auto", "Japanese", "English")
    );
}

#[test]
fn composing_prompt_blocks_shortcuts_and_deferred_close() {
    let mut rt = window(INITIAL, Theme::Dark, false);
    rt.click("profiles");
    rt.click("profile-prompt");
    rt.ime(Ime::Preedit("wen".into(), Some((3, 3)), vec![]));
    rt.frame(0.02);
    assert!(rt.state.composing());
    ctrl(&mut rt, "n");
    ctrl(&mut rt, "3");
    assert_eq!(rt.state.page, Page::Profiles);
    assert!(!rt.state.draft.creating());
    rt.update(|s, tx| assert!(matches!(s.close_request(tx), CloseResponse::Defer)));
    rt.ime(Ime::Commit("文".into()));
    rt.frame(0.02);
    assert!(rt.state.draft.prompt.text.contains('文'));
}

#[test]
fn development_form_waits_for_storage_and_keeps_failed_edits() {
    let mut book = store::Book::open().unwrap();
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
    assert!(rt.find("reset").is_none());
    rt.click("new");
    rt.paste("Draft");
    rt.frame(0.02);
    rt.click("save");
    assert!(rt.state.saving.is_some());
    rt.update(|s, tx| assert!(matches!(s.close_request(tx), CloseResponse::Defer)));
    ctrl(&mut rt, "s");
    let _failed = rx.try_recv().unwrap().unwrap();
    assert!(rx.try_recv().is_err());
    rt.update(|s, tx| s.saved(Err(store::FAILED), tx));
    rt.frame(0.03);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.draft.name.text, "Draft");
    assert_eq!(rt.state.entries.len(), 1);
    rt.click("save");
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    rt.update(move |s, tx| s.saved(result, tx));
    rt.frame(0.03);
    assert_eq!(rt.state.browsing, 1);
    assert_eq!(rt.state.state.active, 0);
    assert!(!rt.state.dirty());
    rt.click("activate");
    rt.click("dismiss");
    assert!(rx.try_recv().is_err());
    rt.click("activate");
    rt.click("confirm");
    let result = book.apply(rx.try_recv().unwrap().unwrap());
    rt.update(move |s, tx| s.saved(result, tx));
    rt.frame(0.03);
    assert_eq!(rt.state.state.active, 1);
    assert_eq!(store::Book::open().unwrap().snapshot().active, 1);
}

#[test]
fn committed_fields_reopen_with_the_same_route_and_protected_rules() {
    use aura_runtime::{
        config::{ApiKeyStorage, AppConfig, Provider},
        desktop::Rule,
        profiles::TranslationProfilesStore,
    };
    use store::{Book, Change, Fields};
    let mut cfg = AppConfig {
        api_key: "synthetic-only".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        provider: Provider::Compatible,
        api_base_url: "http://127.0.0.1:8089/v1".into(),
        model: "fixture".into(),
        ..Default::default()
    };
    cfg.recipe.terms = "dry=dry".into();
    cfg.desktop.local_only = true;
    cfg.desktop.history = "none".into();
    cfg.desktop.rules.insert(
        "test.exe".into(),
        Rule {
            profile: "default".into(),
            ..Default::default()
        },
    );
    cfg.save().unwrap();
    let mut book = Book::open().unwrap();
    assert!(matches!(
        book.apply(Change::Delete("default".into())),
        Err(store::IN_USE)
    ));
    let fields = Fields {
        name: "Reports".into(),
        from: "auto".into(),
        to: "Chinese".into(),
        second: "English".into(),
        prompt: "Keep figures".into(),
        terms: cfg.recipe.terms.clone(),
    };
    let new = book
        .apply(Change::Save {
            base: "default".into(),
            origin: store::Origin::Duplicate,
            fields: fields.clone(),
        })
        .unwrap();
    assert_eq!(new.active, 0);
    let id = new.entries[1].id.clone();
    let (profiles, errors) = TranslationProfilesStore::load_with_issues();
    assert!(errors.is_empty());
    let p = profiles.find(&id).unwrap();
    assert_eq!(p.recipe.terms, cfg.recipe.terms);
    assert!(
        p.api_key.is_empty() && p.recipe.approved.is_empty() && p.recipe.stdio_approval.is_none()
    );
    assert_eq!(profiles.find("default").unwrap().api_key, "synthetic-only");
    book.apply(Change::Activate(id.clone())).unwrap();
    let (mut live, issues) = AppConfig::load_with_issues();
    assert!(issues.is_empty());
    assert_eq!(live.active_profile_id, id);
    assert_eq!(live.desktop, cfg.desktop);
    assert_eq!(live.recipe.prompt, "Keep figures");
    assert_eq!(
        aura_runtime::desktop::choose_language("你好", &live.target_lang, &live.recipe),
        "English"
    );
    assert!(live.api_key.is_empty());
    assert!(matches!(
        book.apply(Change::Delete("default".into())),
        Err(store::BOUND)
    ));
    let mut copy = fields;
    copy.name = "Renamed".into();
    book.apply(Change::Save {
        base: id.clone(),
        origin: store::Origin::Existing,
        fields: copy,
    })
    .unwrap();
    let reopened = Book::open().unwrap().snapshot();
    assert_eq!(reopened.entries[reopened.active].fields.name, "Renamed");
    live.model = "changed-on-disk".into();
    live.save().unwrap();
    assert!(matches!(
        book.apply(Change::Activate("default".into())),
        Err(store::CHANGED)
    ));
    assert_eq!(AppConfig::load_with_issues().0.model, "changed-on-disk");
}

#[test]
fn management_rechecks_both_files_even_when_size_and_modified_time_match() {
    use aura_runtime::{
        config::{AppConfig, settings_dir},
        profiles::TranslationProfilesStore,
        scope::SettingsVersion,
    };
    use std::fs;
    let mut config = AppConfig {
        hotkey: "Ctrl+Shift+P".into(),
        ..Default::default()
    };
    config.save().unwrap();
    TranslationProfilesStore::default()
        .ensure_seeded_from_config(&mut config)
        .unwrap();

    // A file sync tool can preserve the original mtime. The cheap stream
    // check is not sufficient proof that a management write is still valid.
    for (file, from, to) in [
        ("config.json", "Ctrl+Shift+P", "Ctrl+Shift+Y"),
        ("profiles.json", "Default", "Renamed"),
    ] {
        let mut book = Book::management().unwrap();
        book.check_revision().unwrap();
        let version = SettingsVersion::capture().unwrap();
        let path = settings_dir().join(file);
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replace(from, to);
        assert_ne!(original, changed);
        fs::write(&path, &changed).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert!(version.current());
        assert!(matches!(
            book.apply(store::Change::Setting(preferences::Field::Theme, 1)),
            Err(store::CHANGED)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[test]
fn unreadable_store_does_not_get_replaced_by_examples() {
    use aura_runtime::config::{AppConfig, settings_dir};
    let _ = AppConfig::load_with_issues();
    let file = settings_dir().join("profiles.json");
    std::fs::write(&file, b"{malformed").unwrap();
    assert!(store::Book::open().is_err());
    assert_eq!(std::fs::read(file).unwrap(), b"{malformed");
}

#[test]
fn conflicting_active_routes_do_not_silently_replace_config_on_an_edit() {
    use aura_runtime::{config::AppConfig, profiles::TranslationProfilesStore};
    let mut config = AppConfig::default();
    config.save().unwrap();
    TranslationProfilesStore::default()
        .ensure_seeded_from_config(&mut config)
        .unwrap();
    config.api_base_url = "https://changed.invalid/v1".into();
    config.save().unwrap();
    assert!(store::Book::open().is_err());
    assert_eq!(
        AppConfig::load_with_issues().0.api_base_url,
        config.api_base_url
    );
}

#[test]
fn activation_checks_stored_languages_and_leaves_history_untouched() {
    use aura_runtime::{config::settings_dir, profiles::TranslationProfilesStore};
    use store::{Book, Change, Fields, Origin};
    let mut book = Book::open().unwrap();
    let path = settings_dir().join("history.json");
    let original = br#"{"entries":[{"text":"fixture"}]}"#;
    std::fs::write(&path, original).unwrap();
    let saved = book
        .apply(Change::Save {
            base: "default".into(),
            origin: Origin::New,
            fields: Fields {
                name: "Other".into(),
                ..Fields::blank()
            },
        })
        .unwrap();
    let id = saved.entries[1].id.clone();
    let mut store = TranslationProfilesStore::load_with_issues().0;
    store.profiles[1].source_lang = "English".into();
    store.profiles[1].target_lang = "auto".into();
    std::fs::write(
        settings_dir().join("profiles.json"),
        serde_json::to_vec(&store).unwrap(),
    )
    .unwrap();
    let mut reopened = Book::open().unwrap();
    assert!(reopened.apply(Change::Activate(id.clone())).is_err());
    assert_eq!(reopened.snapshot().active, 0);
    reopened.apply(Change::Delete(id)).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn failed_profile_replace_rolls_back_and_is_retryable() {
    use aura_runtime::config::{AppConfig, settings_dir};
    use std::os::windows::fs::OpenOptionsExt;
    use store::{Book, Change, Fields};
    let mut book = Book::open().unwrap();
    let change = |name: &str| Change::Save {
        base: "default".into(),
        origin: store::Origin::Existing,
        fields: Fields {
            name: name.into(),
            prompt: name.into(),
            ..Fields::blank()
        },
    };
    book.apply(change("Before")).unwrap();
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(settings_dir().join("profiles.json"))
        .unwrap();
    assert!(matches!(book.apply(change("After")), Err(store::FAILED)));
    drop(guard);
    assert_eq!(book.snapshot().entries[0].fields.name, "Before");
    assert_eq!(AppConfig::load_with_issues().0.recipe.prompt, "Before");
    assert_eq!(
        Book::open().unwrap().snapshot().entries[0].fields.name,
        "Before"
    );
    book.apply(change("After")).unwrap();
    assert_eq!(
        Book::open().unwrap().snapshot().entries[0].fields.name,
        "After"
    );
}

#[test]
fn persisted_prompt_reaches_the_runtime_without_reading_a_user_selection() {
    loopback(false);
}

#[test]
fn app_specific_glossary_reaches_automatic_translation_after_restart() {
    loopback(true);
}

fn loopback(application: bool) {
    use aura_runtime::{
        Runtime as Engine,
        config::AppConfig,
        fixture,
        profiles::TranslationProfilesStore,
        request::CancellationRegistry,
        translate::{Intent, TranslationErrorPayload, TranslationEventSink},
    };
    struct Sink;
    impl TranslationEventSink for Sink {
        fn emit_chunk(&mut self, _: u64, _: String) {}
        fn emit_done(&mut self, _: u64) {}
        fn emit_retry(&mut self, _: u64, _: u8) {}
        fn emit_error(&mut self, _: TranslationErrorPayload) {}
    }
    // The mock requires this phrase in the system message. The default
    // profile must contain neither the phrase nor an alternative source.
    let (mut config, text, server) = fixture::local();
    let phrase = std::mem::take(&mut config.recipe.terms);
    let path = r"c:\fixture\reader\app-3.1.4\reader.exe";
    if application {
        config.desktop.selection = "icon".into();
        config.desktop.rules.insert(
            path.into(),
            aura_runtime::desktop::Rule {
                enabled: Some(true),
                name: "Reader".into(),
                ..Default::default()
            },
        );
    }
    config.save().unwrap();
    let mut book = store::Book::open().unwrap();
    let added = book
        .apply(store::Change::Save {
            base: "default".into(),
            origin: store::Origin::New,
            fields: store::Fields {
                name: "Fixture".into(),
                prompt: if application {
                    String::new()
                } else {
                    phrase.clone()
                },
                terms: if application { phrase } else { String::new() },
                ..store::Fields::blank()
            },
        })
        .unwrap();
    if application {
        book.apply(store::Change::Apps(rules::Request::Apply(
            rules::Edit::Profile(0, Some(1)),
        )))
        .unwrap();
    } else {
        book.apply(store::Change::Activate(added.entries[1].id.clone()))
            .unwrap();
    }
    drop(book);
    let (profiles, issues) = TranslationProfilesStore::load_with_issues();
    assert!(issues.is_empty());
    let mut active = AppConfig::load_with_issues().0;
    profiles
        .find(&profiles.active_profile_id)
        .unwrap()
        .apply_to_config(&mut active);
    if application {
        assert_eq!(active.active_profile_id, "default");
        assert!(active.recipe.terms.is_empty());
        assert_eq!(active.desktop.trigger(path), "icon");
        crate::service::apply_app_profile(&mut active, &profiles, path).unwrap();
        assert_eq!(active.active_profile_id, added.entries[1].id);
        assert_eq!(active.recipe.terms, "Aura=极光");
        assert!(active.recipe.prompt.is_empty());
    } else {
        assert!(active.recipe.terms.is_empty());
    }
    let engine = Engine::isolated().unwrap();
    let (_reg, signal) = CancellationRegistry::default().register(1).unwrap();
    let intent = Intent {
        source_lang: active.source_lang.clone(),
        target_lang: active.target_lang.clone(),
        text,
        automatic: application,
        config: active,
    };
    let (send, rx) = std::sync::mpsc::channel();
    engine
        .submit(
            signal,
            intent,
            Sink,
            || true,
            move |done| {
                let _ = send.send(done);
            },
        )
        .unwrap();
    let result = rx.recv_timeout(Duration::from_secs(6)).unwrap().unwrap();
    assert_eq!(result.translated_text, fixture::OUTPUT);
    server.join().unwrap();
}

#[test]
fn duplicate_never_copies_mcp_launch_or_credential_authority() {
    use aura_runtime::{
        config::{ApiKeyStorage, AppConfig, Provider},
        profiles::TranslationProfilesStore,
    };
    let mut cfg = AppConfig {
        provider: Provider::Mcp,
        api_base_url: "stdio:private-command".into(),
        api_key_storage: ApiKeyStorage::PlaintextFallback,
        api_key: "fixture-only".into(),
        ..Default::default()
    };
    cfg.recipe.approved = cfg.api_base_url.clone();
    cfg.recipe.env_name = "FIXTURE_KEY".into();
    cfg.recipe.args.push("synthetic-arg".into());
    cfg.save().unwrap();
    let mut book = store::Book::open().unwrap();
    let added = book
        .apply(store::Change::Save {
            base: "default".into(),
            origin: store::Origin::Duplicate,
            fields: store::Fields {
                name: "Copy".into(),
                ..store::Fields::blank()
            },
        })
        .unwrap();
    let id = added.entries[1].id.clone();
    let store = TranslationProfilesStore::load_with_issues().0;
    let copy = store.find(&id).unwrap();
    assert!(
        copy.api_key.is_empty() && copy.recipe.env_name.is_empty() && copy.recipe.args.is_empty()
    );
    assert!(copy.recipe.approved.is_empty() && copy.recipe.stdio_approval.is_none());
    assert!(!copy.api_base_url.starts_with("stdio:"));
    assert_eq!(store.find("default").unwrap().recipe, cfg.recipe);
    assert!(book.apply(store::Change::Activate(id)).is_err());
    assert_eq!(book.snapshot().active, 0);
}

#[test]
fn long_names_language_menus_and_edit_actions_fit_in_both_themes() {
    let audit = rune::A11yAuditOptions::all();
    for (theme, en) in [(Theme::Light, true), (Theme::Dark, false)] {
        let mut rt = window(MIN, theme, en);
        rt.click("profiles");
        rt.click("new");
        rt.paste("W".repeat(64));
        rt.frame(0.02);
        rt.click("to");
        for _ in 0..9 {
            press(&mut rt, Key::Down)
        }
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.draft.language(Menu::To), "Portuguese");
        rt.click("save");
        let check = |rt: &Runtime<Center>, ids: &[&str]| {
            for id in ids {
                let [x, y, w, h] = bounds(rt, id);
                assert!(
                    x >= 0. && y >= 0. && x + w <= MIN.0 + 0.5 && y + h <= MIN.1 + 0.5,
                    "{id}: {x} {y} {w} {h}"
                );
            }
            let issues = rt.a11y_audit_with(&audit);
            assert!(issues.is_empty(), "{issues:?}");
        };
        check(&rt, &["duplicate", "delete", "profile-3", "activate"]);
        rt.click("duplicate");
        check(&rt, &["save", "cancel-edit", "profile-name", "to", "from"]);
        rt.click("overview");
        check(&rt, &["discard", "confirm", "dismiss"]);
        rt.click("discard");
        rt.click("profile");
        rt.click("choice-3");
        check(&rt, &["profile", "scope"]);
    }
}

#[test]
fn deleting_a_saved_profile_only_removes_its_own_fixture_credentials() {
    use aura_runtime::{config::AppConfig, secrets};
    use store::{Book, Change, Fields, Origin};
    let mut book = Book::open().unwrap();
    let added = book
        .apply(Change::Save {
            base: "default".into(),
            origin: Origin::New,
            fields: Fields {
                name: "Temporary".into(),
                ..Fields::blank()
            },
        })
        .unwrap();
    let id = added.entries[1].id.clone();
    for (profile, key) in [("default", "keep-fixture"), (id.as_str(), "delete-fixture")] {
        let before = AppConfig {
            active_profile_id: profile.into(),
            ..Default::default()
        };
        let mut candidate = before.clone();
        candidate.api_key = key.into();
        let pending = secrets::stage_api_key(&mut candidate, &before)
            .unwrap()
            .unwrap();
        assert!(pending.commit().is_none());
    }
    book.apply(Change::Delete(id.clone())).unwrap();
    assert_eq!(Book::open().unwrap().snapshot().entries.len(), 1);
    for (profile, expected) in [("default", "keep-fixture"), (id.as_str(), "")] {
        let mut config = AppConfig {
            active_profile_id: profile.into(),
            ..Default::default()
        };
        secrets::hydrate_api_key(&mut config).unwrap();
        assert_eq!(config.api_key, expected);
    }
    let raw = std::fs::read_to_string(aura_runtime::config::settings_dir().join("profiles.json"))
        .unwrap();
    assert!(!raw.contains("keep-fixture") && !raw.contains("delete-fixture"));
}
