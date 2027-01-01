//! Real, editable IME field alongside a fixed reply. The workload never sends input.
use crate::{Mode, telemetry as t};
use rune::{
    App, AppHandle, Cx, El, ScrollSpec, TextEdit, TextStyle, WindowHandle, col, el, row, text,
    text_input,
};
use serde_json::json;
use std::{
    sync::{OnceLock, mpsc::SyncSender},
    thread,
    time::{Duration, Instant},
};

static WINDOW: OnceLock<WindowHandle> = OnceLock::new();
const TICKS: usize = 360;
const SCROLL: &str = "source-scroll";

pub struct Editor {
    input: TextEdit,
    reply: String,
    mode: Mode,
    tick: usize,
    trigger: Option<SyncSender<()>>,
}

impl Editor {
    pub fn new(mode: Mode, trigger: Option<SyncSender<()>>) -> Self {
        // No long-document allocation in the tray/overlay memory baseline.
        let source = if mode.editor() {
            let mut s = String::from("中文输入法 · 请在此处输入，按 Enter 确认候选词。\n\n");
            for i in 1..=100 {
                s.push_str(&format!("{i:03}  A ribbon of light glows above the pines.\n松林上空，夜色泛起绿光。细看“译”、小写 il 和数字 01。\n"));
            }
            s
        } else {
            String::new()
        };
        Self {
            input: TextEdit::new(&source),
            reply: "The night sky turns green above the pines.\n松林上空，夜色泛起绿光。".into(),
            mode,
            tick: 0,
            trigger,
        }
    }
}

pub fn view(s: &Editor, cx: &mut Cx<Editor>) -> El {
    if s.mode.scaled() {
        cx.zoom(1.5);
    }
    t::view(cx, "editor", s.tick);
    let theme = rune::tok::theme(false);
    let label = TextStyle::new(13., 500.).lh(20.);
    let body = TextStyle::new(15., 400.).lh(24.);
    let mut top = row().w_full().h(36.).center_y().gap(8.).child(
        text(format!("Aura  /  {}     双语编辑", crate::PROFILE))
            .font(TextStyle::new(18., 700.))
            .color(theme.text)
            .grow(1.),
    );
    if s.trigger.is_some() {
        top = top.child(
            el().key("show")
                .label("延迟四秒显示气泡")
                .role("button")
                .focusable(true)
                .h(32.)
                .px(12.)
                .center()
                .radius(8.)
                .fill(theme.control_off)
                .on_press(|s: &mut Editor| {
                    if let Some(tx) = &s.trigger {
                        let _ = tx.try_send(());
                    }
                })
                .child(text("4 秒后在指针处显示气泡").font(label).color(theme.text)),
        );
    }
    let title = match s.mode {
        Mode::Manual => "可切到记事本选中文字。气泡使用固定样例，不读取选区。",
        Mode::Compare => "C 组 · 保持与 B 组相同的窗口缩放，比较笔画、字距与灰阶。",
        _ => "The pines at dusk     /     自动滚动 · 固定示例文本",
    };
    let input = text_input(&s.input, body)
        .key("source")
        .label("原文")
        .w_full()
        .return_inserts_newline(true)
        .color(theme.text)
        .on_edit(|e: &mut Editor| &mut e.input);
    let source = col()
        .key(SCROLL)
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .w_full()
        .child(col().w_full().px(10.).py(8.).child(input));
    let output = col()
        .key("output")
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec { stick_bottom: true })
        .w_full()
        .child(
            col().w_full().px(10.).py(8.).child(
                text(s.reply.clone())
                    .font(body)
                    .w_full()
                    .selectable(true)
                    .color(theme.text),
            ),
        );
    let panel = |title: &'static str, content: El| {
        col()
            .w(0.)
            .grow(1.)
            .h_full()
            .min_h(0.)
            .px(8.)
            .py(12.)
            .fill(theme.card)
            .radius(12.)
            .border(1., theme.card_border)
            .gap(6.)
            .child(text(title).font(label).color(theme.text_secondary))
            .child(content)
    };
    col()
        .w_full()
        .h_full()
        .px(18.)
        .py(14.)
        .gap(12.)
        .fill(theme.bg)
        .child(top)
        .child(text(title).font(label).color(theme.text_secondary))
        .child(
            row()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .gap(12.)
                .child(panel("英文 / 中文", source))
                .child(panel("译文", output)),
        )
        .child(
            text(format!(
                "Aura Translation    {}    ·    {}     /     {}",
                crate::PROFILE,
                s.mode.name(),
                s.tick
            ))
            .font(label)
            .color(theme.text_secondary),
        )
}

pub fn observe(app: App<Editor>) -> App<Editor> {
    app.on_window(|w| {
        let _ = WINDOW.set(w.clone());
    })
    .on_ready(|_| t::log("window_ready", json!({})))
    .on_open_failed(|_, why, _| {
        t::fail(why);
    })
    .on_frame_presented(|p| {
        t::log(
            "present",
            json!({"seq":p.seq(),"confirmed":p.presented_at().is_some()}),
        )
    })
    .on_frame_drawn(|rt| {
        t::drawn(
            rt.state.tick,
            rt.scroll_offset_f64(SCROLL).map(|v| v.1),
            rt.scroll_max_f64(SCROLL).map(|v| v.1),
            rt.zoom(),
        );
    })
}

fn await_frame(app: &AppHandle<Editor>, from: usize) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        if t::frames() > from {
            return true;
        }
        if let Some(err) = app.window_error() {
            t::fail(&err);
            return false;
        }
        thread::sleep(Duration::from_millis(25));
    }
    t::fail("editor did not draw a frame");
    false
}

pub fn exercise(app: &AppHandle<Editor>, mode: Mode) {
    if !await_frame(app, 0) {
        return;
    }
    thread::sleep(Duration::from_millis(1800));
    let rounds = if mode == Mode::Warp { 2 } else { 1 };
    for round in 0..rounds {
        if round > 0 {
            let n = t::frames();
            app.show();
            app.update(|s, tx| {
                s.tick += 1;
                tx.instant();
            });
            if !await_frame(app, n) {
                return;
            }
            thread::sleep(Duration::from_millis(800));
        }
        t::log("work_start", json!({"round":round,"ticks":TICKS}));
        let start = Instant::now();
        for i in 0..TICKS {
            if matches!(i, 110 | 230)
                && let Some(w) = WINDOW.get()
            {
                w.resize_instant(if i == 110 {
                    (1000., 730.)
                } else {
                    (1120., 820.)
                });
            }
            app.update(move |s, tx| {
                s.tick = round * TICKS + i + 1;
                if i % 4 == 0 {
                    let chunk = [
                        "\n松林上空，",
                        "夜色泛起绿光。",
                        " A ribbon of light",
                        " above the pines.",
                    ];
                    s.reply.push_str(chunk[i / 4 % chunk.len()]);
                }
                let y = (120 - (i % 240).abs_diff(120)) * 20;
                tx.instant();
                tx.scroll_to(SCROLL, 0., y as f32);
            });
            let elapsed = start.elapsed();
            thread::sleep(Duration::from_micros(16_667 * (i + 1) as u64).saturating_sub(elapsed));
        }
        let gpu = app.gpu_adapter_info();
        t::log(
            "work_end",
            json!({"round":round,"adapter":gpu.as_ref().map(|g|&g.name),
            "backend":gpu.as_ref().map(|g|format!("{:?}",g.backend))}),
        );
        if mode == Mode::Warp && !gpu.as_ref().is_some_and(|a| crate::is_warp(a)) {
            t::fail("WARP did not back the live editor");
        }
        thread::sleep(Duration::from_millis(800));
        app.hide();
        thread::sleep(Duration::from_millis(900));
        if app.is_visible() {
            t::fail("editor did not hide");
        }
        t::log("hidden", json!({"cycle":round}));
    }
}
