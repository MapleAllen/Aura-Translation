use super::*;
use aura_runtime::{RuntimeScope, config::AppConfig, fixture, history::TranslationHistoryStore};
use std::sync::mpsc::{Receiver, channel};
#[cfg(feature = "standalone")]
mod connections;
#[cfg(feature = "standalone")]
mod upgrade;

struct Session {
    ui: rune::Runtime<Center>,
    link: Link,
    events: Receiver<Event>,
    service: Service,
}
impl Session {
    fn new(config: &AppConfig) -> Self {
        config.save().unwrap();
        Self::restart()
    }
    fn restart() -> Self {
        let mut opts = Options::parse(["--listen".into()].into_iter()).unwrap();
        let (service, owner) = Service::load(
            &mut opts,
            if aura_runtime::scope::host_managed() {
                RuntimeScope::NativeDshDev
            } else {
                RuntimeScope::NativeDev
            },
            aura_runtime::Runtime::isolated().unwrap(),
        )
        .unwrap()
        .unwrap();
        let book = owner.unwrap();
        let (send, events) = channel();
        let state = Center::new(
            Appearance {
                theme: Theme::System,
                english: false,
            },
            Source::Live(send.clone()),
            book.snapshot(),
        );
        let app = build(state);
        let link = Link {
            window: app.handle(),
            book,
            send,
            #[cfg(feature = "dsh-companion")]
            authorization: 0,
        };
        let mut ui = app.headless_runtime(MIN, rune::Env::default());
        ui.window_focus(true);
        ui.frame(0.);
        Self {
            ui,
            link,
            events,
            service,
        }
    }
    fn apply(&mut self) {
        self.apply_with(|_, _| Ok(()));
    }
    fn apply_with(&mut self, register: impl FnMut(Binding, &str) -> Result<(), ()>) {
        let Event::Center(message) = self.events.try_recv().unwrap() else {
            panic!("expected management action")
        };
        self.link.handle(*message, &mut self.service, register);
        self.ui.frame(0.05);
    }
    fn history(&mut self) {
        self.ui.click("history");
        self.apply();
        assert!(self.events.try_recv().is_err());
        assert!(self.ui.find("inspect-record").is_none());
        assert!(self.ui.find("retranslate").is_some());
    }
}
fn record(config: &AppConfig) {
    TranslationHistoryStore::load_with_issues()
        .0
        .record_success(
            fixture::SOURCE,
            "previous",
            "English",
            "Chinese",
            config,
            None,
        )
        .unwrap();
}

#[test]
fn same_service_replays_once_and_respects_history_policy() {
    for history in ["none", "manual"] {
        let (mut config, _, server) = fixture::local();
        config.desktop.history = history.into();
        let path = aura_runtime::config::settings_dir().join("history.json");
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
        record(&config);
        let mut session = Session::new(&config);
        session.history();
        session.ui.click("retranslate");
        session.ui.update(|s, tx| s.retranslate(0, tx));
        session.apply();
        assert!(session.ui.find("cancel-replay").is_some());
        let mut streamed = String::new();
        loop {
            let Event::Editor(event) = session.events.recv_timeout(Duration::from_secs(6)).unwrap()
            else {
                panic!("duplicate request")
            };
            match *event {
                editor::Command::Chunk(key, buf) => {
                    session.link.chunk(key.history_id().unwrap(), buf);
                    session.ui.frame(0.1);
                    streamed = session.ui.state.recent.translation.clone().unwrap();
                }
                editor::Command::Complete(key, _, result) => {
                    assert_eq!(streamed, fixture::OUTPUT);
                    assert_eq!(session.service.editor_finish(key, &result), Some(false));
                    assert_eq!(session.service.editor_finish(key, &result), None);
                    session
                        .link
                        .complete(key.history_id().unwrap(), result, false);
                    session.ui.frame(0.15);
                    break;
                }
                _ => panic!("unexpected editor event"),
            }
        }
        server.join().unwrap();
        if history == "manual" {
            session.apply();
            assert_eq!(session.ui.state.history, 1);
            assert_eq!(
                session.ui.state.recent.view.records[0].result,
                fixture::OUTPUT
            );
        }
        assert_eq!(
            session.ui.state.recent.translation.as_deref(),
            Some(fixture::OUTPUT)
        );
        assert_eq!(
            session.ui.state.recent.view.records[session.ui.state.history].result,
            "previous"
        );
        assert_eq!(
            TranslationHistoryStore::load_with_issues().0.list().len(),
            if history == "manual" { 2 } else { 1 }
        );
        session.ui.click("delete-record");
        session.ui.click("confirm");
        session.apply();
        assert_eq!(
            session.ui.state.recent.view.records.len(),
            usize::from(history == "manual")
        );
    }
}

#[test]
fn endpoint_change_requires_one_confirmation_and_stale_records_cannot_send() {
    let mut cfg = AppConfig {
        provider: aura_runtime::config::Provider::Compatible,
        model: "local".into(),
        api_base_url: "http://127.0.0.1:65001/v1".into(),
        ..Default::default()
    };
    record(&cfg);
    cfg.api_base_url = "http://127.0.0.1:65002/v1".into();
    let mut session = Session::new(&cfg);
    session.history();
    assert!(session.link.book.replay(0, false).is_err());
    session.ui.click("retranslate");
    assert_eq!(
        session.ui.state.layer,
        Some(Layer::Dialog(Dialog::Reroute(0)))
    );
    session.ui.click("dismiss");
    assert!(session.events.try_recv().is_err());
    session.ui.click("retranslate");
    TranslationHistoryStore::load_with_issues()
        .0
        .clear()
        .unwrap();
    session.ui.click("confirm");
    session.apply();
    assert_eq!(session.ui.state.notice, Some((archive::STALE, true)));
    assert!(session.ui.state.recent.running.is_none());
    assert!(session.events.try_recv().is_err());
}

fn started_replay() -> (Session, std::net::TcpStream) {
    use std::io::{BufRead, BufReader, Read};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let config = AppConfig {
        provider: aura_runtime::config::Provider::Compatible,
        model: "local".into(),
        api_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        ..Default::default()
    };
    record(&config);
    let mut session = Session::new(&config);
    session.history();
    let (connected, socket) = channel();
    let server = std::thread::spawn(move || connected.send(listener.accept().unwrap().0).unwrap());
    session.ui.click("retranslate");
    session.apply();
    let mut socket = socket.recv_timeout(Duration::from_secs(5)).unwrap();
    server.join().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(&mut socket);
    let length = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length: ")?
                .parse::<usize>()
                .ok()
        })
        .last()
        .unwrap();
    let mut request = vec![0; length];
    reader.read_exact(&mut request).unwrap();
    assert!(
        std::str::from_utf8(&request)
            .unwrap()
            .contains(fixture::SOURCE)
    );
    (session, socket)
}

#[test]
fn external_settings_change_stops_replay_and_discards_the_partial_translation() {
    use std::io::Write;
    let (mut session, mut socket) = started_replay();
    let history = aura_runtime::config::settings_dir().join("history.json");
    let before = std::fs::read(&history).unwrap();
    let partial = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
    let tail = "data: {\"choices\":[{\"delta\":{\"content\":\"late\"}}]}\n\ndata: [DONE]\n\n";
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{partial}",
        partial.len() + tail.len()
    ).unwrap();

    let receive = |s: &Session| {
        let Event::Editor(event) = s.events.recv_timeout(Duration::from_secs(3)).unwrap() else {
            panic!("unexpected replay event")
        };
        *event
    };
    let editor::Command::Chunk(key, buffer) = receive(&session) else {
        panic!("expected the first delta")
    };
    let id = key.history_id().unwrap();
    session.link.chunk(id, buffer);
    session.ui.frame(0.1);
    assert_eq!(
        session.ui.state.recent.translation.as_deref(),
        Some("partial")
    );

    // A writer outside the management transaction does not inherit its grant.
    let mut config = session.service.config.clone();
    config.desktop.history = "none".into();
    config.save().unwrap();
    assert!(!session.service.current());
    let _ = socket.write_all(tail.as_bytes());
    let editor::Command::Complete(done, _, result) = receive(&session) else {
        panic!("a revoked replay must not retry or emit further deltas")
    };
    assert_eq!(done, key);
    assert_eq!(
        result.as_ref().err().map(String::as_str),
        Some("本次翻译已被取消或替换。")
    );
    assert!(session.service.editor_finish(done, &result).is_some());
    session.link.complete(id, result, false);
    session.ui.frame(0.2);
    assert!(session.ui.state.recent.running.is_none());
    assert!(session.ui.state.recent.translation.is_none());
    assert!(session.events.try_recv().is_err());
    assert_eq!(std::fs::read(history).unwrap(), before);
}

#[test]
fn changing_appearance_keeps_the_current_stream_alive() {
    use std::io::Write;
    let (mut session, mut socket) = started_replay();
    session.ui.click("language");
    session.apply();
    assert!(session.ui.state.appearance.english);
    session.ui.click("theme");
    session.ui.click("choice-1");
    session.apply();
    assert_eq!(session.ui.state.appearance.theme, Theme::Light);
    let data = "data: {\"choices\":[{\"delta\":{\"content\":\"finished\"}}]}\n\ndata: [DONE]\n\n";
    let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
        data.len()
    );
    loop {
        let Event::Editor(event) = session.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!()
        };
        if let editor::Command::Complete(_, _, result) = *event {
            assert_eq!(result.unwrap().translated_text, "finished");
            break;
        }
    }
}

#[test]
fn leaving_history_or_cancelling_invalidates_a_queued_replay() {
    let cfg = AppConfig::default();
    record(&cfg);
    let mut session = Session::new(&cfg);
    session.history();
    for button in ["cancel-replay", "overview"] {
        session.ui.click("retranslate");
        let id = session.ui.state.recent.running.unwrap();
        session.ui.click(button);
        let Event::Center(message) = session.events.try_recv().unwrap() else {
            panic!()
        };
        let Operation::Replay(_, _, reg, _) = message.0 else {
            panic!()
        };
        assert!(reg.while_active(|| ()).is_none());
        assert!(
            matches!(session.events.try_recv(), Ok(Event::Editor(cmd)) if matches!(*cmd,editor::Command::Cancel(_)))
        );
        session
            .link
            .complete(id, Err("untrusted backend detail".into()), false);
        session.ui.frame(0.1);
        assert!(session.ui.state.notice.is_none());
        assert!(session.ui.state.recent.translation.is_none());
    }
    assert!(session.ui.state.recent.view.records.is_empty());
}

#[test]
fn overview_tray_and_appearance_share_settings_without_overwriting_a_draft() {
    let mut session = Session::new(&AppConfig::default());
    assert_eq!(session.ui.state.state.status(), Status::Off);
    session.ui.click("enable-selection");
    session.ui.click("dismiss");
    assert!(session.events.try_recv().is_err());
    session.ui.click("enable-selection");
    session.ui.click("confirm");
    session.apply();
    assert_eq!(session.service.config.desktop.trigger("fixture"), "icon");
    assert_eq!(session.ui.state.state.status(), Status::Ready);
    session.ui.click("pause");
    session.ui.click("choice-0");
    session.apply();
    assert!(session.service.config.desktop.paused());
    session.ui.click("profiles");
    session.ui.click("new");
    session.ui.paste("Keep this draft");
    session.ui.frame(0.05);
    session.ui.click("theme");
    session.ui.click("choice-0");
    session.apply();
    session.ui.click("language");
    session.apply();
    let mut prefs = crate::Preferences::default();
    prefs.read(&session.service.config);
    assert!(prefs.paused && prefs.dark && prefs.english);
    session.link.tray("pause", prefs, &mut session.service);
    session.ui.frame(0.1);
    assert_eq!(session.ui.state.state.status(), Status::Ready);
    assert_eq!(session.ui.state.draft.name.text, "Keep this draft");
    let (cfg, _, _) = Book::management().unwrap().values();
    assert_eq!(cfg.desktop.language, "en");
    assert_eq!(cfg.desktop.theme, "dark");
    assert_eq!(cfg.desktop.paused_until, 0);
}

#[test]
fn record_custom_shortcuts_without_enabling_automatic_triggers() {
    let mut session = Session::new(&AppConfig::default());
    for (control, binding, key, expected) in [
        (
            "shortcut",
            Binding::Selection,
            Key::Command('p'),
            "Ctrl+Shift+P",
        ),
        (
            "setting-InputKey",
            Binding::Input,
            Key::Function(8),
            "Ctrl+Shift+F8",
        ),
    ] {
        if binding == Binding::Input {
            session.ui.click("settings");
        }
        session.ui.click(control);
        session.ui.click("choice-3");
        assert!(session.ui.find("confirm").is_none());
        let ev = KeyEvent {
            key,
            mods: rune::Mods {
                ctrl: true,
                cmd: true,
                shift: true,
                ..rune::Mods::NONE
            },
        };
        session.ui.key(ev.clone());
        session.ui.key_up(ev);
        session.ui.frame(0.1);
        assert!(session.events.try_recv().is_err());
        session.ui.click("confirm");
        session.apply_with(|b, k| {
            assert_eq!((b, k), (binding, expected));
            Ok(())
        });
    }
    let cfg = AppConfig::load_with_issues().0;
    assert_eq!(cfg.hotkey, "Ctrl+Shift+P");
    assert_eq!(cfg.desktop.manual_hotkey, "Ctrl+Shift+F8");
    // Startup and DSH reauthorization obtain their keys from the saved profile.
    for (binding, expected) in [
        (Binding::Selection, "Ctrl+Shift+P"),
        (Binding::Input, "Ctrl+Shift+F8"),
    ] {
        assert_eq!(binding.saved(&cfg, true), expected);
        assert_eq!(binding.saved(&cfg, false), "");
        assert!(crate::triggers::chord(binding.saved(&cfg, true)).is_some());
    }
    assert_eq!(cfg.desktop.selection, "off");
    assert!(!cfg.aura_mode_enabled);
    assert!(
        session
            .link
            .book
            .apply(Change::Shortcut(
                Field::InputKey,
                "CmdOrCtrl+Shift+P".into()
            ))
            .is_err()
    );
    assert!(
        session
            .link
            .book
            .apply(Change::Shortcut(Field::Shortcut, "B".into()))
            .is_err()
    );
}

#[test]
fn clearing_a_version_override_previews_the_rule_used_after_regrouping() {
    let version = r"c:\apps\reader\app-1.2.3\reader.exe";
    let group = r"c:\apps\reader\reader.exe";
    let other = r"c:\apps\reader\app-2.0\reader.exe";
    for (original, peer) in [("icon", group), ("off", group), ("icon", other)] {
        let mut config = AppConfig::default();
        config.desktop.selection = "icon".into();
        for (id, trigger) in [(version, original), (peer, "instant")] {
            config.desktop.rules.insert(
                id.into(),
                aura_runtime::desktop::Rule {
                    trigger: trigger.into(),
                    ..Default::default()
                },
            );
        }
        let mut s = Session::new(&config);
        s.ui.click("apps");
        let row =
            s.ui.state
                .state
                .rules
                .items
                .iter()
                .position(|item| item.rule.trigger == original)
                .unwrap();
        for decision in ["dismiss", "confirm"] {
            s.ui.click(&format!("trigger-{row}"));
            s.ui.click("choice-0");
            assert!(s.events.try_recv().is_err(), "edit sent before consent");
            assert!(s.ui.elements().iter().any(|e| {
                e.text.as_deref().is_some_and(|text| {
                    text.starts_with("划词方式 · ") && text.ends_with("选中即译")
                })
            }));
            s.ui.click(decision);
            if decision == "dismiss" {
                assert!(s.events.try_recv().is_err());
                assert_eq!(
                    AppConfig::load_with_issues().0.desktop.trigger(version),
                    original
                );
            }
        }
        s.apply();
        let saved = AppConfig::load_with_issues().0;
        assert_eq!(saved.desktop.trigger(version), "instant");
        assert_eq!(saved.desktop.trigger(peer), "instant");
        assert_eq!(saved.desktop.selection, "icon");
    }
}

#[test]
fn inherited_instant_translation_requires_consent_before_saving() {
    let mut config = AppConfig::default();
    config.desktop.selection = "instant".into();
    let app = r"c:\tools\reader.exe";
    config.desktop.rules.insert(
        app.into(),
        aura_runtime::desktop::Rule {
            trigger: "off".into(),
            enabled: Some(true),
            ..Default::default()
        },
    );
    let mut s = Session::new(&config);
    s.ui.click("apps");
    for decision in ["dismiss", "confirm"] {
        s.ui.click("trigger-0");
        s.ui.click("choice-0");
        assert!(s.events.try_recv().is_err(), "edit sent before consent");
        assert!(s.ui.find("confirm").is_some());
        assert_eq!(s.service.config.desktop.trigger(app), "off");
        s.ui.click(decision);
        if decision == "dismiss" {
            assert!(s.events.try_recv().is_err());
            assert_eq!(AppConfig::load_with_issues().0.desktop.trigger(app), "off");
        }
    }
    s.apply();
    assert_eq!(s.service.config.desktop.trigger(app), "instant");
    s.ui.click("trigger-0");
    s.ui.click("choice-1");
    s.apply();
    assert_eq!(s.service.config.desktop.trigger(app), "icon");
    s.ui.click("trigger-0");
    s.ui.click("choice-0");
    assert!(s.ui.find("confirm").is_some());
    assert!(s.events.try_recv().is_err());
}

#[cfg(feature = "standalone-package")]
#[test]
fn update_checks_respect_opt_in_and_discard_late_completions() {
    let mut session = Session::new(&AppConfig::default());
    session.link.automatic_update();
    session.ui.frame(0.1);
    assert!(session.events.try_recv().is_err());
    session.ui.update(|s, _| {
        s.start_update(false);
        s.update.cancel();
    });
    session.ui.frame(0.1);
    let Event::Center(msg) = session.events.try_recv().unwrap() else {
        panic!()
    };
    let Operation::Update(None, mut signal, id, false) = msg.0 else {
        panic!()
    };
    assert!(signal.cancelled());
    session.ui.update(|s, _| {
        s.update.finish(id, Err("late"));
        assert!(!s.has_update());
        s.approve_install();
    });
    session.ui.frame(0.1);
    assert!(session.events.try_recv().is_err());
    assert!(session.ui.state.saving.is_none());
}

#[cfg(feature = "standalone-package")]
#[test]
fn isolated_scope_never_manages_real_startup_items() {
    let mut session = Session::new(&AppConfig::default());
    session.ui.click("settings");
    assert!(session.ui.find("setting-Login").is_none());
    assert!(
        session
            .link
            .book
            .apply(Change::Setting(Field::Login, 1))
            .is_err()
    );
}

#[test]
fn shortcut_conflict_keeps_existing_registration_and_preference() {
    let cfg = AppConfig {
        hotkey: KEYS[0].into(),
        ..Default::default()
    };
    let mut session = Session::new(&cfg);
    session.ui.click("shortcut");
    session.ui.click("choice-1");
    session.apply_with(|binding, key| {
        assert_eq!(binding, Binding::Selection);
        assert_eq!(key, KEYS[1]);
        Err(())
    });
    assert_eq!(session.ui.state.state.shortcut, 0);
    assert_eq!(session.service.config.hotkey, KEYS[0]);
    assert_eq!(AppConfig::load_with_issues().0.hotkey, KEYS[0]);
    assert_eq!(
        session.ui.state.notice,
        Some(("快捷键冲突，请选择其他组合。", true))
    );
    session.ui.click("shortcut");
    session.ui.click("choice-1");
    session.apply();
    assert_eq!(session.ui.state.state.shortcut, 1);
    assert_eq!(AppConfig::load_with_issues().0.hotkey, KEYS[1]);
}

#[test]
fn manual_shortcut_changes_never_enable_selection_and_a_conflict_keeps_the_old_key() {
    let mut session = Session::new(&AppConfig::default());
    session.ui.click("settings");
    for (i, conflict, expected) in [
        (0, false, "Ctrl+Alt+I"),
        (1, true, "Ctrl+Alt+I"),
        (2, false, ""),
    ] {
        session.ui.click("setting-InputKey");
        session.ui.click(&format!("choice-{i}"));
        let mut called = false;
        session.apply_with(|binding, key| {
            assert_eq!(binding, Binding::Input);
            assert_eq!(key, crate::triggers::INPUT_KEYS[i]);
            called = true;
            if conflict { Err(()) } else { Ok(()) }
        });
        assert!(called);
        let c = AppConfig::load_with_issues().0;
        assert_eq!(c.desktop.manual_hotkey, expected);
        assert_eq!(session.service.config.desktop.manual_hotkey, expected);
        assert_eq!(c.desktop.selection, "off");
        assert!(c.hotkey.is_empty() && !c.aura_mode_enabled);
        assert!(session.events.try_recv().is_err());
    }
}

#[test]
#[cfg(feature = "dsh-companion")]
fn restart_and_reauthorization_preserve_shortcuts_and_reject_old_probe_results() {
    aura_runtime::scope::isolated_host();
    let mut config = AppConfig {
        hotkey: "Ctrl+Alt+K".into(),
        ..AppConfig::default()
    };
    config.desktop.manual_hotkey = "Ctrl+Shift+I".into();
    let mut session = Session::new(&config);
    let bindings = |s: &Session| {
        [Binding::Selection, Binding::Input].map(|binding| {
            binding
                .saved(&s.service.config, s.service.permitted())
                .to_owned()
        })
    };
    assert!(!session.service.permitted());
    assert_eq!(bindings(&session), ["", ""]);
    session.ui.click("account");
    session.ui.click("confirm");
    session.apply();
    assert!(session.service.permitted());
    session.link.authorization(&session.service);
    let Event::Probed(old, false) = session.events.recv_timeout(Duration::from_secs(2)).unwrap()
    else {
        panic!("isolated host has no account transport");
    };
    assert_eq!(bindings(&session), ["Ctrl+Alt+K", "Ctrl+Shift+I"]);
    session.ui.click("settings");
    session.ui.click("setting-Account");
    session.apply();
    session.link.authorization(&session.service);
    session.link.probed(old, false);
    session.ui.frame(0.1);
    assert!(!session.ui.state.host_error);
    assert!(!session.service.permitted());
    assert_eq!(bindings(&session), ["", ""]);
    drop(session);

    let mut session = Session::restart();
    assert_eq!(bindings(&session), ["", ""]);
    session.ui.click("settings");
    session.ui.click("setting-Account");
    assert!(session.events.try_recv().is_err());
    session.ui.click("confirm");
    session.apply();
    assert_eq!(bindings(&session), ["Ctrl+Alt+K", "Ctrl+Shift+I"]);
    session.link.authorization(&session.service);
    let Event::Probed(epoch, false) = session.events.recv_timeout(Duration::from_secs(2)).unwrap()
    else {
        panic!("expected a new probe");
    };
    session.link.probed(epoch, false);
    session.ui.frame(0.1);
    assert!(session.ui.state.host_error);
    session.link.probed(epoch, true);
    session.ui.frame(0.1);
    assert!(!session.ui.state.host_error);
    drop(session);
    assert_eq!(
        bindings(&Session::restart()),
        ["Ctrl+Alt+K", "Ctrl+Shift+I"]
    );
}

#[test]
fn account_approval_is_explicit_revocable_and_separate_from_local_mode() {
    let mut session = Session::new(&AppConfig::default());
    session.service.scope = RuntimeScope::NativeDshDev;
    session.service.config.desktop.local_only = false;
    assert!(!session.service.permitted());
    session.service.config.setup_completed = true;
    assert!(session.service.permitted());
    session.service.config.desktop.local_only = true;
    assert!(!session.service.permitted());
    // Render both states with synthetic display data. The isolated standalone
    // store must reject even a confirmed account edit from this view.
    session.ui.update(|s, _| {
        s.settings.host = true;
        s.settings.account = false;
        s.reflect_settings();
    });
    session.ui.frame(0.1);
    for english in [true, false] {
        session
            .ui
            .update(move |s, _| s.appearance.english = english);
        session.ui.frame(0.1);
        session.ui.click("account");
        let issues = session.ui.a11y_audit_with(&rune::A11yAuditOptions::all());
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            session.ui.state.layer,
            Some(Layer::Dialog(Dialog::Setting(Field::Account, 1)))
        );
        assert!(session.events.try_recv().is_err());
        session.ui.click("dismiss");
        assert!(session.events.try_recv().is_err());
    }
    session.ui.click("account");
    session.ui.click("confirm");
    session.apply();
    assert!(!AppConfig::load_with_issues().0.setup_completed);
    session.ui.update(|s, _| {
        s.settings.account = true;
        s.reflect_settings();
    });
    session.ui.frame(0.2);
    session.ui.click("settings");
    assert!(session.ui.find("setting-Local").is_none());
    session.ui.click("setting-Account");
    assert!(session.ui.state.layer.is_none());
    assert!(
        matches!(session.events.try_recv(), Ok(Event::Center(op)) if matches!(op.0, Operation::Apply(Change::Setting(Field::Account, 0))))
    );
}

#[test]
fn selecting_a_profile_from_overview_uses_that_row_and_updates_automatic_translation() {
    let mut config = AppConfig::default();
    config.desktop.selection = "icon".into();
    config.save().unwrap();
    let mut book = Book::management().unwrap();
    let data = book
        .apply(Change::Save {
            base: "default".into(),
            origin: store::Origin::New,
            fields: store::Fields {
                name: "Work".into(),
                to: "English".into(),
                ..store::Fields::blank()
            },
        })
        .unwrap();
    let mut session = Session::new(&config);
    session.ui.click("profile");
    session.ui.click("choice-1");
    assert!(session.ui.state.layer.is_none());
    session.apply();
    assert_eq!(session.service.config.active_profile_id, data.entries[1].id);
    assert_eq!(session.service.config.target_lang, "English");
    assert!(session.service.current());
    assert_eq!(session.ui.state.state.active, 1);
    session.ui.click("apps");
    session.ui.click("default-on");
    session.apply();
    assert!(!session.service.config.desktop.allows("fixture"));
    assert_eq!(session.ui.state.state.status(), Status::NoApps);
    session.ui.click("default-on");
    assert!(session.events.try_recv().is_err());
    session.ui.click("confirm");
    session.apply();
    assert_eq!(session.service.config.desktop.trigger("fixture"), "icon");
}
