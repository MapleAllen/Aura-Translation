//! CPU-only development measurement. This mode accepts a loopback port only.
//! No keystrokes are synthesized outside the Rune application.
use super::*;
use crate::workload::mark;
use rune::AppHandle;
use std::{sync::mpsc, thread};

pub(crate) fn source() -> String {
    "The light moves across the water. 松林上空，夜色泛起绿光。\n".repeat(440)
}

pub(super) fn observe(app: App<Editor>) -> App<Editor> {
    app.on_frame_drawn(|rt| {
        let y = rt.scroll_offset_f64("source-scroll").map_or(0., |v| v.1);
        mark("draw", y.max(0.) as u64);
    })
}

// Sync only to a UI state update; paint acknowledgments are measurement data.
fn step(
    app: &AppHandle<Editor>,
    f: impl FnOnce(&mut Editor, &mut Tx) -> bool + Send + 'static,
) -> Result<(), ()> {
    let (tx, rx) = mpsc::sync_channel(1);
    app.update(move |s, t| {
        let _ = tx.send(f(s, t));
        t.instant()
    });
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| ())?
        .then_some(())
        .ok_or(())
}

fn run(app: &AppHandle<Editor>) -> Result<(), ()> {
    thread::sleep(Duration::from_millis(1400));
    step(app, |s, tx| {
        if !s.input.text.is_empty() {
            return false;
        }
        // Keep the measured window visible without activating it. Windows can
        // defer all drawing for an occluded background window.
        s.pin();
        s.input.insert(&source());
        tx.focus("source", false);
        mark("long", s.input.text.chars().count() as u64);
        true
    })?;
    thread::sleep(Duration::from_millis(800));
    step(app, |s, _| {
        if s.input.text != source() {
            return false;
        }
        mark("submit", 1);
        s.submit(None);
        s.running.is_some()
    })?;
    let start = Instant::now();
    for i in 0..120u64 {
        // One outstanding update at a time bounds any backlog on slower CPUs.
        step(app, move |s, tx| {
            if i % 10 == 0 {
                s.input.set_caret(s.input.text.len());
                s.input.insert("改");
            }
            tx.scroll_to("source-scroll", 0., (60 - i.abs_diff(60)) as f32 * 48.);
            mark("edit", i);
            tx.after_presented(move |_: &mut Editor, outcome, _| {
                mark(
                    if outcome.is_presented() {
                        "ack"
                    } else {
                        "error"
                    },
                    i,
                );
            });
            true
        })?;
        thread::sleep(Duration::from_millis(30 * (i + 1)).saturating_sub(start.elapsed()));
    }
    mark("edited", 120);
    thread::sleep(Duration::from_secs(2));
    step(app, |s, tx| {
        let valid = s.input.text == source() + &"改".repeat(12)
            && s.dirty()
            && s.answer
                .as_ref()
                .is_some_and(|a| a.text == "本机流式译文。\n".repeat(360));
        if valid {
            s.history(HistoryAction::List, tx)
        }
        valid
    })?;
    thread::sleep(Duration::from_millis(650));
    step(app, |s, tx| {
        if s.history.len() != 1 || s.history[0].source_text != source() {
            return false;
        }
        let replay = Replay {
            entry: s.history[0].clone(),
            original: true,
        };
        s.select(Picker::Profile, 1);
        s.page = Page::Replay(replay.clone());
        s.request(Next::Replay(replay.clone()), tx);
        if !matches!(s.page, Page::Unsaved(Next::Replay(_))) {
            return false;
        }
        s.save(true, Some(Next::Replay(replay.clone())));
        s.request(Next::Replay(replay), tx);
        mark("replay", 2);
        true
    })?;
    thread::sleep(Duration::from_millis(1200));
    step(app, |s, _| {
        if s.running.is_some() || !s.answer.as_ref().is_some_and(|a| a.text == "重译成功") {
            return false;
        }
        if !s.seed.saved.as_ref().is_ok_and(|v| {
            v.as_ref()
                .is_some_and(|d| d.text.ends_with(&"改".repeat(12)))
        }) {
            return false;
        }
        let Some(w) = s.window.lock().unwrap().clone() else {
            return false;
        };
        let Some(b) = w.placement() else { return false };
        w.set_position((b.position.0 + 24, b.position.1 + 18));
        w.resize_instant((802., 516.));
        mark("resize", s.epoch);
        true
    })?;
    thread::sleep(Duration::from_millis(650));
    step(app, |s, tx| {
        s.input.insert("草稿");
        if !matches!(s.close_request(tx), CloseResponse::Defer)
            || !matches!(s.page, Page::Unsaved(Next::Close))
        {
            return false;
        }
        s.save(true, Some(Next::Close));
        mark("close", s.epoch);
        true
    })?;
    thread::sleep(Duration::from_millis(700));
    if app.is_visible() {
        return Err(());
    }
    step(app, |s, _| {
        if s.epoch != 2 {
            return false;
        }
        let _ = s.send.send(Event::Menu("editor".into()));
        true
    })?;
    thread::sleep(Duration::from_millis(900));
    if !app.is_visible() || app.gpu_adapter_info().is_some() {
        return Err(());
    }
    step(app, |s, _| {
        s.epoch == 2
            && s.pinned
            && s.input.text.contains("草稿")
            && s.running.is_none()
            && s.seed.placement.is_some_and(|p| {
                p.pinned && (p.width - 802.).abs() < 2. && (p.height - 516.).abs() < 2.
            })
            && s.seed
                .saved
                .as_ref()
                .is_ok_and(|v| v.as_ref().is_some_and(|d| d.text == s.input.text))
    })?;
    mark("restored", 2);
    Ok(())
}
pub(crate) fn start(app: AppHandle<Editor>) {
    thread::spawn(move || {
        if run(&app).is_err() {
            mark("error", 0);
        }
        app.quit();
    });
}
