//! Fixed-size, non-activating canvas. Only the content inside the card animates.
mod placement;

use crate::{editor::Editor, telemetry as t};
use rune::{
    App, AppHandle, Color, Cx, El, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions,
    OverlaySpec, RendererKind, TextStyle, Tx, el, text,
};
use serde_json::json;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const WIDTH: f32 = 398.;
const PAD: f32 = 14.;
const CARD_WIDTH: f32 = WIDTH - 2. * PAD;
const HEADER: f32 = 54.;
const LINE: f32 = 24.;
const LINES: [&str; 6] = [
    "松林上空，夜色泛起绿光。",
    "A ribbon of light crosses the sky.",
    "月光映在远处的湖面上。",
    "Pale ripples travel north.",
    "微风轻轻吹过山谷。",
    "The last stars fade at dawn.",
];
const HEIGHT: f32 = 2. * PAD + HEADER + LINES.len() as f32 * LINE;
const CHAR_MS: u64 = 36;
const GROW_MS: u64 = 200;

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    line: usize,
    prefix: &'static str,
    chars: usize,
    fraction: f32,
}

impl Frame {
    // Map a single clock sample to both visible text and card bounds. A busy UI
    // skips obsolete samples rather than playing back a queue of stale sizes.
    fn at(ms: u64) -> Self {
        let wanted = (ms / CHAR_MS) as usize + 1;
        let mut previous = 0;
        for (line, &value) in LINES.iter().enumerate() {
            let len = value.chars().count();
            if wanted <= previous + len || line == LINES.len() - 1 {
                let count = (wanted - previous).min(len);
                let end = value
                    .char_indices()
                    .nth(count)
                    .map_or(value.len(), |(b, _)| b);
                let x = if line == 0 {
                    1.
                } else {
                    ((ms - previous as u64 * CHAR_MS) as f32 / GROW_MS as f32).min(1.)
                };
                return Self {
                    line,
                    prefix: &value[..end],
                    chars: previous + count,
                    fraction: x * x * (3. - 2. * x),
                };
            }
            previous += len;
        }
        unreachable!("the last line always matches")
    }

    fn height(self) -> f32 {
        HEADER + (self.line as f32 + self.fraction) * LINE
    }
    fn complete(self) -> bool {
        self.line == LINES.len() - 1 && self.prefix == LINES[self.line] && self.fraction == 1.
    }
}

struct Stream {
    started: Instant,
    done: mpsc::SyncSender<()>,
}

pub struct Bubble {
    cycle: usize,
    frame: Frame,
    clicks: usize,
    handle: Option<OverlayHandle<Self>>,
    stream: Option<Stream>,
}

fn poll(state: &mut Bubble, _: f64, tx: &mut Tx) -> bool {
    let Some(stream) = state.stream.as_ref() else {
        return false;
    };
    let ms = stream.started.elapsed().as_millis() as u64;
    let next = Frame::at(ms);
    if next.complete() {
        let _ = stream.done.try_send(());
        state.stream = None;
    } else {
        let wait = CHAR_MS - ms % CHAR_MS;
        // Only request intermediate frames while the lower edge is moving.
        tx.wake_after(Duration::from_millis(if next.fraction < 1. {
            wait.min(9)
        } else {
            wait
        }));
    }
    if state.frame == next {
        return false;
    }
    state.frame = next;
    tx.instant();
    true
}

fn view(state: &Bubble, cx: &mut Cx<Bubble>) -> El {
    let f = state.frame;
    let theme = rune::tok::theme(false);
    let label = TextStyle::new(14., 500.).lh(21.);
    let height = f.height();
    // A hidden view can be prepared before the native renderer has attached.
    if state.handle.is_some() && cx.render_tier().is_some() {
        t::view(cx, "overlay", f.chars);
        let (w, h) = cx.window_size();
        t::log(
            "card",
            json!({"cycle":state.cycle,"chars":f.chars,"rows":f.line+1,
            "fraction":f.fraction,"height":height,"prefix":f.prefix.chars().count(),
            "canvas":[w,h],"complete":f.complete()}),
        );
        if (w - WIDTH).abs() > 1.1 || (h - HEIGHT).abs() > 1.1 {
            t::fail("native canvas size changed");
        }
    }
    // Only the flat face and the controls participate in Regions. In particular
    // the shadow, transparent margins and the reserved space below are not hits.
    let mut card = el()
        .key("card")
        .absolute(PAD, PAD)
        .size(CARD_WIDTH, height)
        .radius(14.)
        .fill(theme.card)
        .border(1., theme.card_border)
        .shadow(3., 10., theme.shadow)
        .child(el().absolute(0., 14.).size(CARD_WIDTH, height - 28.).hit())
        .child(el().absolute(14., 0.).size(CARD_WIDTH - 28., height).hit())
        .child(
            text("Aura Translation")
                .absolute(14., 13.)
                .font(TextStyle::new(15., 700.))
                .color(theme.text),
        )
        .child(
            el().key("hit")
                .absolute(242., 10.)
                .size(74., 28.)
                .hit()
                .radius(8.)
                .fill(Color {
                    r: 0.79,
                    g: 0.94,
                    b: 0.91,
                    a: 1.,
                })
                .center()
                .child(
                    text(format!("点按 {}", state.clicks))
                        .font(label)
                        .color(theme.text),
                )
                .on_press(|s: &mut Bubble| {
                    s.clicks += 1;
                    t::log(
                        "bubble_click",
                        json!({"cycle":s.cycle,"count":s.clicks,"chars":s.frame.chars}),
                    );
                }),
        )
        .child(
            el().key("dismiss")
                .absolute(326., 10.)
                .size(30., 28.)
                .hit()
                .radius(8.)
                .fill(theme.bg)
                .center()
                .child(text("×").font(TextStyle::new(17., 500.)).color(theme.text))
                .on_press(|s: &mut Bubble| {
                    s.stream = None;
                    t::log(
                        "bubble_close",
                        json!({"cycle":s.cycle,"chars":s.frame.chars}),
                    );
                    if let Some(h) = &s.handle {
                        h.hide();
                    }
                }),
        );
    for (i, &full) in LINES.iter().enumerate().take(f.line + 1) {
        let (content, amount) = if i == f.line {
            (f.prefix, f.fraction)
        } else {
            (full, 1.)
        };
        // Reveal the new baseline as the bottom edge advances. Older baselines
        // and both button rectangles are independent of the changing height.
        let mut color = theme.text;
        color.a *= amount;
        let y = 44. + i as f32 * LINE;
        card = card.child(
            el().absolute(14., y)
                .size(CARD_WIDTH - 28., LINE * amount)
                .clip_rounded(0.)
                .child(text(content).absolute(0., 0.).font(label).color(color)),
        );
    }
    el().w_full().h_full().child(card)
}

pub fn attach(app: &mut App<Editor>, cpu: bool) -> OverlayHandle<Bubble> {
    let spec = OverlaySpec::new("Aura spike · overlay", (WIDTH, HEIGHT), view)
        .renderer(if cpu {
            RendererKind::Cpu
        } else {
            RendererKind::Gpu
        })
        .options(OverlayOptions {
            input: OverlayInput::Regions,
            keys: KeyPolicy::None,
            follow_pointer: false,
            prewarm: false,
            ..Default::default()
        })
        .poll(poll)
        .on_created(|o| {
            t::log(
                "surface_created",
                json!({"capabilities":format!("{:?}",o.capabilities)}),
            )
        })
        .release_gpu_when_hidden();
    app.overlay(
        spec,
        Bubble {
            cycle: 0,
            frame: Frame::at(0),
            clicks: 0,
            handle: None,
            stream: None,
        },
    )
}

fn animate(
    app: &AppHandle<Editor>,
    h: &OverlayHandle<Bubble>,
    cycle: usize,
    manual: bool,
    cpu: bool,
) -> bool {
    let (done, complete) = mpsc::sync_channel(1);
    let target = h.clone();
    app.update_if(move |_, _| {
        let Some((display, rect)) = placement::snapshot(cycle, manual) else {
            t::fail("no display under the pointer");
            return false;
        };
        // All placement requests are made once, before show, on the UI thread.
        target.set_display(display);
        target.set_placement(Some(rect));
        let own = target.clone();
        target.update(move |s, tx| {
            s.cycle = cycle;
            s.frame = Frame::at(0);
            s.clicks = 0;
            s.handle = Some(own);
            s.stream = Some(Stream {
                started: Instant::now(),
                done,
            });
            tx.instant();
            tx.wake_after(Duration::from_millis(CHAR_MS));
        });
        t::log(
            "overlay_request",
            json!({"cycle":cycle,"canvas":[WIDTH,HEIGHT],
            "total":LINES.iter().map(|l|l.chars().count()).sum::<usize>()}),
        );
        target.show();
        // The presentation callback can arrive late on Windows. Never use it
        // as the stream's clock or as a gate for the following characters.
        target.after_presented(move |_, outcome, _| {
            t::log(
                "first_present",
                json!({"cycle":cycle,"presented":outcome.is_presented()}),
            );
        });
        false
    });
    match complete.recv_timeout(Duration::from_secs(12)) {
        Ok(()) => {}
        Err(mpsc::RecvTimeoutError::Disconnected) if manual => return false,
        Err(_) => {
            t::fail("timed out waiting for stream");
            return false;
        }
    }
    let (sent, seen) = mpsc::sync_channel(1);
    h.after_committed(move |s, outcome, _| {
        let _ = sent.try_send(outcome.is_committed() && s.cycle == cycle && s.frame.complete());
    });
    let committed = seen.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
    let desc = h.surface_description();
    t::log(
        "overlay_frame",
        json!({"cycle":cycle,"committed":committed,"surface":desc,"error":h.failure()}),
    );
    if !committed || (cpu && !desc.as_deref().is_some_and(|d| d.starts_with("CpuPainter"))) {
        if !manual {
            t::fail("overlay commit or renderer mismatch");
        }
        return false;
    }
    true
}

pub fn run(app: &AppHandle<Editor>, h: OverlayHandle<Bubble>, cpu: bool) {
    for cycle in 0..3 {
        if !animate(app, &h, cycle, false, cpu) {
            break;
        }
        thread::sleep(Duration::from_millis(400));
        h.after_hidden(move |_, _| t::log("hidden_callback", json!({"cycle":cycle})));
        h.hide();
        let start = Instant::now();
        while h.surface_description().is_some() {
            if start.elapsed() >= Duration::from_secs(5) {
                t::fail("surface release timeout");
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        t::log(
            "hidden",
            json!({"cycle":cycle,"surface":h.surface_description()}),
        );
        if cycle < 2 {
            thread::sleep(Duration::from_millis(1650));
        }
    }
}

pub fn manual_driver(
    app: AppHandle<Editor>,
    h: OverlayHandle<Bubble>,
    requests: mpsc::Receiver<()>,
) {
    thread::spawn(move || {
        for (cycle, ()) in requests.iter().enumerate() {
            if h.surface_description().is_some() {
                h.hide();
            }
            thread::sleep(Duration::from_secs(4));
            if animate(&app, &h, cycle, true, true) {
                t::log("manual_click_ready", json!({"cycle":cycle}));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_and_height_come_from_one_monotonic_snapshot() {
        let total = LINES.iter().map(|l| l.chars().count()).sum::<usize>();
        let mut last = Frame::at(0);
        for ms in 1..=(total as u64 + 1) * CHAR_MS {
            let f = Frame::at(ms);
            assert!(f.height() >= last.height() && f.height() <= HEIGHT - 2. * PAD);
            assert!(f.height() - last.height() < 0.2);
            let full_chars = LINES[..f.line]
                .iter()
                .map(|s| s.chars().count())
                .sum::<usize>();
            assert_eq!(f.chars, full_chars + f.prefix.chars().count());
            assert!(LINES[f.line].starts_with(f.prefix));
            assert!((last.chars..=last.chars + 1).contains(&f.chars));
            last = f;
        }
        assert!(last.complete());
        assert_eq!(last.chars, total);
        assert_eq!(last.height(), HEIGHT - 2. * PAD);
    }
}
