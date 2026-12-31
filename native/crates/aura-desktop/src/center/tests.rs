use super::*;
use rune::{Env, Ime, Mods, Runtime};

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
                rt.click(menu.anchor());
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
    assert!(!rt.state.state.allowed[1]);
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
