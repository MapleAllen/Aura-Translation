use super::*;
use std::sync::mpsc;

fn setup() -> (Editor, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let c = AppConfig::default();
    let seed = Seed {
        active: c.active_profile_id.clone(),
        choices: vec![Choice::new(&c, "Test".into())],
        placement: None,
        pinned: false,
        saved: Ok(None),
        allow_save: false,
        records: true,
    };
    (Editor::new(seed, Preferences::default(), tx), rx)
}

#[test]
fn empty_draft_never_submits() {
    let (mut s, rx) = setup();
    s.submit(None);
    assert!(rx.try_recv().is_err());
}

fn runtime() -> (rune::Runtime<Editor>, mpsc::Receiver<Event>) {
    let (s, rx) = setup();
    let opts = crate::Options::parse(["--editor".to_owned()].into_iter()).unwrap();
    let mut rt = application(s.seed, opts, s.send).headless_runtime(INITIAL, rune::Env::default());
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    rt.frame(0.);
    (rt, rx)
}
fn manual(english: bool) -> (rune::Runtime<Editor>, mpsc::Receiver<Event>) {
    let (s, rx) = setup();
    let mut opts = crate::Options::parse(["--listen".into()].into_iter()).unwrap();
    opts.prefs.english = english;
    opts.prefs.dark = !english;
    let mut rt =
        application(s.seed, opts, s.send).headless_runtime(input::MIN, rune::Env::default());
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    rt.window_focus(true);
    rt.frame(0.);
    rt.update(|s, tx| s.ready(tx));
    rt.frame(0.01);
    (rt, rx)
}

#[test]
fn manual_input_waits_for_ime_commit_and_blocks_double_submission() {
    use rune::{Ime, Mods};
    let (mut rt, rx) = manual(false);
    assert!(rt.ime_area().is_some());
    let enter = KeyEvent {
        key: InputKey::Enter,
        mods: Mods::NONE,
    };
    let send = KeyEvent {
        key: InputKey::Enter,
        mods: Mods {
            cmd: true,
            ctrl: true,
            ..Mods::NONE
        },
    };
    rt.key(send.clone());
    rt.paste("Hello");
    rt.key(enter);
    rt.frame(0.02);
    assert_eq!(rt.state.input.text, "Hello\n");
    rt.ime(Ime::Preedit("zhong".into(), Some((5, 5)), vec![]));
    rt.frame(0.03);
    rt.update(|s, tx| {
        assert!(!s.key(&send, tx));
        assert!(!s.key(
            &KeyEvent {
                key: InputKey::Escape,
                mods: Mods::NONE
            },
            tx
        ));
        assert!(matches!(s.close_request(tx), CloseResponse::Defer));
    });
    assert!(rx.try_recv().is_err());
    rt.ime(Ime::Commit("中".into()));
    rt.frame(0.04);
    rt.key(send.clone());
    rt.key(send);
    rt.frame(0.05);
    let Command::Manual(draft, route, _) = command(&rx) else {
        panic!()
    };
    assert_eq!(draft.text, "Hello\n中");
    assert_eq!(draft.profile, route.active_profile_id);
    assert!(rx.try_recv().is_err());
    rt.update(|s, tx| {
        assert!(matches!(s.close_request(tx), CloseResponse::Defer));
        s.submitted(Err("账号翻译已暂停".into()), tx);
        assert!(s.error && s.dirty());
    });
    rt.frame(0.06);
    assert_eq!(rt.state.input.text, draft.text);
    click(&mut rt, "send");
    assert!(matches!(command(&rx), Command::Manual(..)));
    rt.update(|s, tx| {
        s.submitted(Ok(()), tx);
        assert!(!s.dirty());
        s.focus_input(tx);
    });
    assert_eq!(rt.state.input.text, draft.text);
    assert!(rx.try_recv().is_err());
}

#[test]
fn manual_input_keeps_unsent_text_on_close_and_uses_the_active_profile_on_restore() {
    let (mut rt, rx) = manual(false);
    rt.paste("未发送");
    rt.frame(0.02);
    rt.update(|s, tx| {
        assert!(matches!(s.close_request(tx), CloseResponse::Close));
        s.closed(tx);
        assert!(s.dirty());
        s.ready(tx);
    });
    assert!(matches!(command(&rx), Command::Closed));
    assert_eq!(rt.state.input.text, "未发送");
    click(&mut rt, "save");
    let Command::Save(epoch, Some(d)) = command(&rx) else {
        panic!()
    };
    rt.update(|s, tx| {
        s.saved(epoch, Ok(()), tx);
        let cfg = AppConfig {
            active_profile_id: "active".into(),
            target_lang: "English".into(),
            ..Default::default()
        };
        s.configure(
            vec![s.choice().clone(), Choice::new(&cfg, "Active".into())],
            "active".into(),
            true,
        );
        s.input.replace_text_recorded("other");
        s.request(Next::Restore(d.clone()), tx);
        assert!(matches!(s.page, Page::Unsaved(_)));
    });
    click(&mut rt, "discard");
    assert_eq!(rt.state.input.text, d.text);
    assert_eq!(rt.state.draft().profile, "active");
    assert_eq!(rt.state.to, "English");
    assert!(rx.try_recv().is_err());
}

#[test]
fn compact_input_fits_long_drafts_and_dialogs_in_both_languages() {
    for english in [true, false] {
        let (mut rt, rx) = manual(english);
        assert!(rt.find("manual-input").is_some() && rt.find("result-scroll").is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(rt.state.tr("手动输入")))
        );
        assert!(rt.find_by_role("textbox", rt.state.tr("原文")).is_ok());
        rt.update(|s, _| {
            s.input.replace_text("文本 text\n".repeat(4500));
            s.seed.allow_save = true;
            s.seed.saved = Ok(Some(s.draft()));
        });
        rt.frame(0.05);
        assert!(rt.scroll_max_f64("source-scroll").unwrap().1 > 1000.);
        assert!(!rt.state.can_send());
        rt.update(|s, _| s.save(true, None));
        assert!(rx.try_recv().is_err() && rt.state.error);
        let check = |rt: &rune::Runtime<Editor>, keys: &[&str]| {
            for key in keys {
                let ([x, y, w, h], _) = rt.presented(key).unwrap();
                assert!(
                    x >= 0. && y >= 0. && x + w <= input::MIN.0 && y + h <= input::MIN.1,
                    "{key}: {x} {y} {w} {h}"
                );
            }
            let issues = rt.a11y_audit_with(&rune::A11yAuditOptions::all());
            assert!(issues.is_empty(), "{issues:?}");
        };
        check(
            &rt,
            &["send", "save", "draft", "clear-input", "close-input"],
        );
        click(&mut rt, "draft");
        rt.frame(0.4);
        check(&rt, &["cancel-dialog", "remove-draft", "restore-draft"]);
        click(&mut rt, "cancel-dialog");
        rt.update(|s, tx| s.request_exit(tx));
        rt.frame(0.45);
        rt.frame(0.8);
        check(&rt, &["cancel-dialog", "discard", "save-and-continue"]);
        assert!(rx.try_recv().is_err());
    }
}
fn click(rt: &mut rune::Runtime<Editor>, key: &str) {
    rt.frame(0.25);
    let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
    rt.frame(0.05);
}
fn entry() -> Arc<Entry> {
    Arc::new(Entry {
        id: "one".into(),
        source_text: "行舟".into(),
        translated_text: "Sailing".into(),
        error_message: None,
        source_lang: "Chinese".into(),
        target_lang: "English".into(),
        provider: aura_runtime::config::Provider::DeepSeek,
        model: "demo".into(),
        api_base_url: "https://example.invalid".into(),
        profile_id: Some("default".into()),
        stdio_binding: None,
        usage: None,
        status: aura_runtime::history::TranslationHistoryStatus::Success,
        created_at_ms: 42,
    })
}
fn done() -> Result<StreamCompletion, String> {
    Ok(StreamCompletion {
        translated_text: "翻译结果".into(),
        cancelled: false,
        usage: None,
    })
}
fn command(rx: &mpsc::Receiver<Event>) -> Command {
    let Event::Editor(c) = rx.try_recv().expect("missing editor command") else {
        panic!("wrong surface")
    };
    *c
}
#[test]
fn stream_updates_preserve_draft_selection_and_undo_stack() {
    let (mut rt, rx) = runtime();
    rt.update(|s, _| {
        s.input.insert("Once");
        s.submit(None);
        s.input.replace_text_recorded("现在正在编辑");
        s.input.set_selection(0, 6);
    });
    let Command::Submit(q) = command(&rx) else {
        panic!()
    };
    assert_eq!(q.draft.text, "Once");
    let before = rt.state.input.clone();
    rt.update(|s, tx| {
        s.chunk(q.key, Arc::new(Mutex::new("翻译".into())));
        s.submit(None);
        s.complete(q.key, "Chinese".into(), done(), false, tx);
    });
    assert_eq!(rt.state.input.text, before.text);
    assert_eq!(
        (rt.state.input.anchor, rt.state.input.focus),
        (before.anchor, before.focus)
    );
    assert!(rt.state.dirty());
    assert!(rx.try_recv().is_err());
    rt.state.input.undo();
    assert_eq!(rt.state.input.text, "Once");
    rt.state.input.redo();
    assert_eq!(rt.state.input.text, before.text);
}
#[test]
fn close_and_reopen_reuse_id_but_reject_retired_window_events() {
    let (mut rt, rx) = runtime();
    rt.update(|s, _| {
        s.input.insert("old");
        s.submit(None);
    });
    let Command::Submit(mut old) = command(&rx) else {
        panic!()
    };
    rt.update(|s, tx| {
        s.closed(tx);
        s.input.replace_text("new");
        s.submit(None);
        s.chunk(old.key, Arc::new(Mutex::new("late".into())));
        s.complete(old.key, "Chinese".into(), done(), false, tx);
    });
    assert!(old.signal.cancelled() && !old.registration.claim_history());
    assert!(matches!(command(&rx), Command::Cancel(_)));
    assert!(matches!(command(&rx), Command::Closed));
    let Command::Submit(new) = command(&rx) else {
        panic!()
    };
    assert_eq!(new.key.request, old.key.request);
    assert_ne!(new.key.window, old.key.window);
    assert!(rt.state.running.as_ref().unwrap().text.is_empty());
    assert!(rt.state.answer.is_none());
    assert_eq!(rt.state.input.text, "new");
}
#[test]
fn ime_candidate_enter_escape_and_ctrl_enter_do_not_submit_or_close() {
    let (mut rt, rx) = runtime();
    rt.update(|s, tx| {
        use rune::{Ime, Mods};
        s.input.insert("已有原文");
        s.input
            .ime(&Ime::Preedit("zhong".into(), Some((5, 5)), vec![]));
        for key in [InputKey::Enter, InputKey::Escape, InputKey::Backspace] {
            assert!(!s.key(
                &KeyEvent {
                    key,
                    mods: Mods::NONE
                },
                tx
            ));
        }
        let submit = KeyEvent {
            key: InputKey::Enter,
            mods: Mods {
                cmd: true,
                ctrl: true,
                ..Mods::NONE
            },
        };
        assert!(!s.key(&submit, tx));
        assert!(matches!(s.close_request(tx), CloseResponse::Defer));
        assert!(matches!(s.page, Page::Edit));
        assert!(rx.try_recv().is_err());
        s.input.ime(&Ime::Commit("中".into()));
        assert!(s.key(&submit, tx));
        assert!(s.key(&submit, tx));
    });
    let Command::Submit(q) = command(&rx) else {
        panic!()
    };
    assert_eq!(q.draft.text, "已有原文中");
    assert!(rx.try_recv().is_err());
}
#[test]
fn history_load_is_passive_and_replay_is_a_single_explicit_send() {
    let (mut rt, rx) = runtime();
    let e = entry();
    rt.update(|s, tx| s.request(Next::Load(e.clone()), tx));
    rt.frame(0.01);
    assert_eq!(rt.state.input.text, "行舟");
    assert_eq!(rt.state.answer.as_ref().unwrap().text, "Sailing");
    assert!(rx.try_recv().is_err());
    rt.update(|s, _| s.page = Page::Details(e.clone()));
    rt.frame(0.02);
    click(&mut rt, "original");
    assert!(matches!(rt.state.page, Page::Replay(_)));
    assert!(rx.try_recv().is_err());
    click(&mut rt, "confirm-replay");
    for n in 1..5 {
        rt.frame(0.05 + n as f64 * 0.01);
    }
    let Command::Submit(q) = command(&rx) else {
        panic!()
    };
    assert!(q.replay.unwrap().original);
    assert!(rx.try_recv().is_err());
}
#[test]
fn failed_save_or_cancel_retains_unsent_input() {
    let (mut rt, rx) = runtime();
    rt.update(|s, tx| {
        s.input.insert("保留我");
        assert!(matches!(s.close_request(tx), CloseResponse::Defer));
        s.back(tx);
        assert!(s.dirty());
        s.request_exit(tx);
        assert!(matches!(s.page, Page::Unsaved(Next::Quit)));
        s.save(true, Some(Next::Quit));
        s.saved(s.epoch, Err("failure".into()), tx);
    });
    assert!(matches!(command(&rx), Command::Save(..)));
    assert!(rx.try_recv().is_err());
    assert_eq!(rt.state.input.text, "保留我");
    assert!(rt.state.error && rt.state.dirty());
}
#[test]
fn headless_cpu_both_panes_scroll_and_buttons_are_accessible() {
    let (mut rt, _) = runtime();
    rt.update(|s, _| {
        s.input
            .replace_text("输入测试 Chinese and English\n".repeat(650));
        s.answer = Some(Answer {
            draft: s.draft(),
            model: "demo".into(),
            target: "Chinese".into(),
            text: "output\n".repeat(600),
            usage: None,
        });
    });
    rt.frame(0.03);
    for id in ["source-scroll", "result-scroll"] {
        assert!(rt.scroll_max_f64(id).unwrap().1 > 1000.);
        let ([x, y, w, h], _) = rt.presented(id).unwrap();
        assert!(
            w > 200. && h > 170. && x + w <= INITIAL.0 && y + h < INITIAL.1,
            "{id} {x} {y} {w} {h}"
        );
    }
    assert!(rt.find_by_role("button", "复制译文").is_ok());
    assert!(rt.find_by_role("textbox", "原文").is_ok());
    let rect = rt.presented("send").unwrap().0;
    rt.update(|_, tx| tx.scroll_to("result-scroll", 0., 300.));
    rt.frame(0.04);
    assert!(rt.scroll_offset_f64("result-scroll").unwrap().1 > 0.);
    assert_eq!(rt.presented("send").unwrap().0, rect);
}
#[test]
fn language_picker_and_search_do_not_trigger_translation() {
    let (mut rt, rx) = runtime();
    click(&mut rt, "to");
    click(&mut rt, "lang-2");
    assert_eq!(rt.state.to, "English");
    click(&mut rt, "history");
    let Command::History(seq, HistoryAction::List) = command(&rx) else {
        panic!()
    };
    rt.update(|s, _| s.listed(seq, Ok(vec![(*entry()).clone()])));
    rt.frame(0.06);
    assert!(rt.find("entry-0").is_some());
    rt.update(|s, _| s.query.insert("missing"));
    rt.frame(0.07);
    assert!(rt.find("entry-0").is_none());
    rt.update(|s, _| s.query.replace_text("SAILING"));
    rt.frame(0.08);
    assert!(rt.find("entry-0").is_some());
    assert!(rx.try_recv().is_err());
}

#[test]
fn rune_routes_composition_before_shortcuts_and_plain_enter_inserts_a_line() {
    use rune::{Ime, Mods};
    let (mut rt, rx) = runtime();
    rt.window_focus(true);
    rt.update(|_, tx| tx.focus("source", false));
    rt.frame(0.01);
    assert!(
        rt.ime_area().is_some(),
        "focus: {:?}, window: {}, source: {:?}",
        rt.state.input.focused,
        rt.window_focused(),
        rt.presented("source")
    );
    rt.paste("原文");
    rt.frame(0.012);
    assert_eq!(rt.state.input.text, "原文");
    rt.key(KeyEvent {
        key: InputKey::Enter,
        mods: Mods::NONE,
    });
    rt.frame(0.012);
    assert_eq!(rt.state.input.text, "原文\n");
    for key in [InputKey::Enter, InputKey::Escape] {
        rt.ime(Ime::Preedit("zhong".into(), Some((5, 5)), vec![]));
        rt.frame(0.02);
        assert!(rt.state.composing());
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        rt.frame(0.02);
        assert!(matches!(rt.state.page, Page::Edit));
        assert!(rx.try_recv().is_err());
        rt.ime(Ime::Preedit(String::new(), None, vec![]));
    }
    rt.ime(Ime::Commit("中".into()));
    rt.frame(0.03);
    rt.key(KeyEvent {
        key: InputKey::Enter,
        mods: Mods {
            cmd: true,
            ctrl: true,
            ..Mods::NONE
        },
    });
    rt.frame(0.04);
    let Command::Submit(q) = command(&rx) else {
        panic!()
    };
    assert!(q.draft.text.ends_with('中'));
    assert!(rx.try_recv().is_err());
}

#[test]
fn replay_requires_handling_dirty_draft_and_a_second_press_cannot_cancel_it() {
    let (mut rt, rx) = runtime();
    let replay = Replay {
        entry: entry(),
        original: false,
    };
    rt.update(|s, _| {
        s.input.insert("my draft");
        s.page = Page::Replay(replay.clone());
    });
    rt.frame(0.01);
    click(&mut rt, "confirm-replay");
    assert!(matches!(rt.state.page, Page::Unsaved(Next::Replay(..))));
    assert!(rx.try_recv().is_err());
    click(&mut rt, "save-and-continue");
    let Command::Save(epoch, Some(d)) = command(&rx) else {
        panic!()
    };
    assert_eq!(d.text, "my draft");
    rt.update(|s, tx| {
        s.saved(epoch, Ok(()), tx);
        s.request(Next::Replay(replay.clone()), tx);
    });
    let Command::Submit(sub) = command(&rx) else {
        panic!()
    };
    assert_eq!(sub.draft.text, replay.entry.source_text);
    assert!(sub.registration.while_active(|| ()).is_some());
    assert_eq!(rt.state.seed.saved.as_ref().unwrap().as_ref(), Some(&d));
    assert!(rx.try_recv().is_err());
}

#[test]
fn filter_and_destructive_confirmations_do_not_send_or_drop_the_draft() {
    let (mut rt, rx) = runtime();
    rt.update(|s, _| s.input.insert("keep"));
    click(&mut rt, "history");
    let Command::History(id, HistoryAction::List) = command(&rx) else {
        panic!()
    };
    rt.update(|s, _| s.listed(id, Ok(vec![(*entry()).clone()])));
    rt.frame(0.07);
    click(&mut rt, "filter-pair");
    assert!(
        rt.state.pair_filter.is_some(),
        "pair filter missed; {:?}",
        rt.presented("filter-pair")
    );
    click(&mut rt, "filter-state");
    assert!(
        matches!(rt.state.page, Page::History),
        "history view changed"
    );
    assert!(
        rt.find("entry-0").is_some(),
        "filter {:?}/{:?}, history {}, query {:?}",
        rt.state.pair_filter,
        rt.state.status_filter,
        rt.state.history.len(),
        rt.state.query.text
    );
    click(&mut rt, "filter-state");
    assert!(rt.find("entry-0").is_none());
    click(&mut rt, "filter-state");
    click(&mut rt, "entry-0");
    click(&mut rt, "delete");
    assert!(rx.try_recv().is_err());
    click(&mut rt, "confirm-delete");
    let Command::History(id, HistoryAction::Delete(removed)) = command(&rx) else {
        panic!()
    };
    assert_eq!(removed, "one");
    rt.update(|s, _| {
        s.listed(
            id,
            Ok(vec![Entry {
                id: "two".into(),
                ..(*entry()).clone()
            }]),
        )
    });
    rt.frame(0.08);
    click(&mut rt, "clear-history");
    click(&mut rt, "cancel-dialog");
    assert!(rx.try_recv().is_err());
    click(&mut rt, "clear-history");
    click(&mut rt, "confirm-clear");
    assert!(matches!(
        command(&rx),
        Command::History(_, HistoryAction::Clear)
    ));
    assert_eq!(rt.state.input.text, "keep");
    assert!(rx.try_recv().is_err());
}

#[test]
fn minimum_english_layout_keeps_core_actions_inside_the_window() {
    let (mut s, _) = setup();
    s.prefs.english = true;
    s.prefs.dark = true;
    s.input.insert("Hello");
    s.seed.choices[0].name = "超长方案名称".repeat(6);
    s.seed.saved = Ok(Some(s.draft()));
    let mut rt = rune::Runtime::new(s, view::render, MIN, rune::Env::default());
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    rt.frame(0.);
    for id in [
        "history",
        "source",
        "from",
        "to",
        "save",
        "new",
        "draft",
        "profile",
        "copy-output",
        "send",
    ] {
        let [x, y, w, h] = rt.presented(id).unwrap().0;
        assert!(
            x >= 0. && y >= 0. && w > 8. && h > 12. && x + w <= MIN.0 && y + h <= MIN.1,
            "{id} {x} {y} {w} {h}"
        );
    }
    rt.update(|s, _| s.page = Page::Details(entry()));
    rt.frame(0.02);
    let [x, _, w, _] = rt.presented("current").unwrap().0;
    assert!(x + w <= MIN.0, "current {x} {w}");
}

#[test]
fn invalid_urls_and_provider_errors_are_not_exposed_to_the_view() {
    let mut e = (*entry()).clone();
    e.api_base_url = "https://example.invalid/v1?token=synthetic".into();
    e.provider = aura_runtime::config::Provider::Compatible;
    e.error_message = Some("provider data".into());
    let sanitized = preview(e);
    assert!(sanitized.api_base_url.is_empty() && sanitized.error_message.is_none());
}

#[test]
fn source_and_output_copy_route_only_the_requested_text_without_clipboard_access() {
    let (mut rt, rx) = runtime();
    rt.update(|s, tx| s.request(Next::Load(entry()), tx));
    click(&mut rt, "copy-source");
    assert!(matches!(command(&rx), Command::Copy(1, value) if value=="行舟"));
    click(&mut rt, "copy-output");
    assert!(matches!(command(&rx), Command::Copy(1, value) if value=="Sailing"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn discard_restores_the_saved_text_and_cancel_does_not_replace_the_edit() {
    let (mut rt, rx) = runtime();
    rt.update(|s, _| {
        s.input.insert("first");
        s.save(true, None);
    });
    let Command::Save(epoch, _) = command(&rx) else {
        panic!()
    };
    rt.update(|s, tx| {
        s.saved(epoch, Ok(()), tx);
        s.input.replace_text_recorded("changed");
        s.request(Next::New, tx);
    });
    click(&mut rt, "cancel-dialog");
    assert_eq!(rt.state.input.text, "changed");
    click(&mut rt, "undo");
    assert_eq!(rt.state.input.text, "first");
    click(&mut rt, "redo");
    assert_eq!(rt.state.input.text, "changed");
    click(&mut rt, "new");
    click(&mut rt, "discard");
    assert_eq!(rt.state.input.text, "");
    click(&mut rt, "draft");
    click(&mut rt, "restore-draft");
    assert_eq!(rt.state.input.text, "first");
    assert!(!rt.state.dirty());
    assert!(rx.try_recv().is_err());
}
