use super::theme::Palette;
use crate::{Action, Event, Preferences, session::Panel};
use rune::{Cursor, Cx, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, text};
use std::{
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

const PAD: f32 = 12.;
const LINE: f32 = 28.;
const MAX_LINES: usize = 7;
const EASE: Duration = Duration::from_millis(200);
const FEEDBACK: Duration = Duration::from_millis(1600);

// Stroke paths shared visually with ui/lib/TranslationIcon.svelte.
macro_rules! glyph {
    ($name:ident,$path:literal) => {
        static $name:Icon=Icon{name:stringify!($name),view:24.,
            body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#)};
    }
}
glyph!(
    PIN,
    "M9 3 L21 15 M19 13 L13 16 L11 21 L3 13 L8 11 L11 5 M8 16 L3 21"
);
glyph!(COPY, "M9 9 H21 V21 H9 Z M15 6 V3 H3 V15 H6");
glyph!(CLOSE, "M6 6 L18 18 M6 18 L18 6");
glyph!(MOON, "M20 15 A9 9 0 0 1 9 4 A9 9 0 1 0 20 15 Z");
glyph!(
    SUN,
    "M12 2 V4 M12 20 V22 M2 12 H4 M20 12 H22 M5 5 L6.5 6.5 M17.5 17.5 L19 19 M5 19 L6.5 17.5 M17.5 6.5 L19 5 M17 12 A5 5 0 1 0 7 12 A5 5 0 1 0 17 12"
);

#[derive(Clone, Copy)]
struct Growth {
    from: f32,
    to: f32,
    began: Instant,
}
impl Growth {
    fn new(now: Instant) -> Self {
        Self {
            from: LINE,
            to: LINE,
            began: now,
        }
    }
    fn height(self, now: Instant) -> f32 {
        let x =
            (now.saturating_duration_since(self.began).as_secs_f32() / EASE.as_secs_f32()).min(1.);
        self.from + (self.to - self.from) * x * x * (3. - 2. * x)
    }
    #[cfg(test)]
    fn grow(&mut self, now: Instant, output: &str) {
        let rows = (output.bytes().filter(|&b| b == b'\n').count() + 1).min(MAX_LINES);
        self.measure(now, rows as f32 * LINE)
    }
    fn measure(&mut self, now: Instant, measured: f32) {
        let to = (measured / LINE).round().clamp(1., MAX_LINES as f32) * LINE;
        if self.to != to {
            *self = Self {
                from: self.height(now),
                to,
                began: now,
            };
        }
    }
}

pub(super) struct Bubble {
    pub panel: Option<Panel>,
    pub prefs: Preferences,
    send: Sender<Event>,
    growth: Growth,
    original_h: f32,
    height: f32,
    feedback: Option<(bool, Instant)>,
}

impl Bubble {
    pub fn new(prefs: Preferences, send: Sender<Event>) -> Self {
        Self {
            prefs,
            send,
            panel: None,
            growth: Growth::new(Instant::now()),
            original_h: 22.,
            height: LINE,
            feedback: None,
        }
    }
    pub fn show(&mut self, panel: Panel, tx: &mut Tx) {
        let now = Instant::now();
        if self.panel.as_ref().map(|p| p.token) != Some(panel.token) {
            self.feedback = None;
            self.growth = Growth::new(now);
            self.original_h = 22.;
        }
        self.panel = Some(panel);
        self.advance(now, tx);
        tx.instant();
    }
    pub fn rebind_pinned(&mut self, token: u64, tx: &mut Tx) {
        if let Some(p) = &mut self.panel {
            p.token = token;
            p.done = false;
            self.feedback = None;
            // Retire the previous copy action in the same commit as the ticket.
            tx.instant();
        }
    }
    pub fn feedback(&mut self, id: u64, ok: bool, tx: &mut Tx) {
        if self.panel.as_ref().is_some_and(|p| p.token == id && p.done) {
            self.feedback = Some((ok, Instant::now() + FEEDBACK));
            tx.wake_after(FEEDBACK);
        }
    }
    fn advance(&mut self, now: Instant, tx: &mut Tx) -> bool {
        let next = self.growth.height(now);
        let mut changed = self.height != next;
        self.height = next;
        if next != self.growth.to {
            tx.wake_after(Duration::from_millis(10));
        }
        if let Some((_, end)) = self.feedback {
            if now >= end {
                self.feedback = None;
                changed = true;
            } else {
                tx.wake_after(end - now);
            }
        }
        changed
    }
}

pub(super) fn poll(s: &mut Bubble, _: f64, tx: &mut Tx) -> bool {
    if s.panel.is_none() {
        return false;
    }
    tx.instant();
    s.advance(Instant::now(), tx)
}

fn control(s: &Bubble, panel: &Panel, action: Action, x: f32, p: &Palette) -> El {
    let (label, path) = match action {
        Action::Theme(false) => ("浅色", &SUN),
        Action::Theme(true) => ("深色", &MOON),
        Action::Pin if panel.pinned => ("取消固定", &PIN),
        Action::Pin => ("固定浮窗", &PIN),
        Action::Copy => ("复制译文", &COPY),
        Action::Close => ("关闭浮窗", &CLOSE),
    };
    let active = action == Action::Pin && panel.pinned;
    let id = panel.token;
    let label = s.prefs.text(label);
    el().key(label)
        .label(label)
        .role("button")
        .absolute(x, 7.)
        .size(30., 30.)
        .hit()
        .cursor(Cursor::Pointer)
        .radius(9.)
        .hover(p.tint)
        .fill(if active { p.tint } else { p.paper })
        .child(icon(path, 17.).color(if active { p.accent } else { p.dim }))
        .center()
        .on_press(move |s: &mut Bubble| {
            if s.panel.as_ref().is_some_and(|p| p.token == id) {
                let _ = s.send.send(Event::Control(id, action));
            }
        })
}

pub(super) fn view(s: &Bubble, cx: &mut Cx<Bubble>) -> El {
    let Some(panel) = &s.panel else { return el() };
    if crate::workload::active() {
        crate::workload::mark(
            if cx.renderer_kind() == rune::RendererKind::Cpu && cx.gpu_adapter_info().is_none() {
                "cpu_view"
            } else {
                "error"
            },
            panel.token,
        );
    }
    let p = Palette::new(s.prefs.is_dark(cx.system_dark()));
    let (w, h) = cx.window_size();
    let width = w - 2. * PAD;
    let inner = width - 34.;
    let id = panel.token;
    let original_h = s.original_h;
    let sep = 43. + original_h + 10.;
    let top = sep + 39.;
    // Snap the final viewport to whole baselines, not the animated edge.
    let capacity = ((h - 2. * PAD - top - 15.) / LINE).floor().max(1.);
    let visible = s.height.min(capacity * LINE);
    let height = top + visible + 15.;
    let small = TextStyle::new(12., 600.).lh(18.);
    let mut card = el()
        .key("bubble")
        .absolute(PAD, PAD)
        .size(width, height)
        .radius(14.)
        .border(1., p.border)
        .fill(p.paper)
        .shadow(3., 10., p.shadow)
        .child(el().absolute(0., 14.).size(width, height - 28.).hit())
        .child(el().absolute(14., 0.).size(width - 28., height).hit())
        .child(
            text(s.prefs.text("原文"))
                .font(small)
                .color(p.dim)
                .absolute(17., 13.),
        )
        .child(control(s, panel, Action::Theme(!p.dark), width - 141., &p))
        .child(control(s, panel, Action::Close, width - 39., &p));
    if panel.done || panel.pinned {
        card = card.child(control(s, panel, Action::Pin, width - 107., &p));
    }
    if panel.done {
        card = card.child(control(s, panel, Action::Copy, width - 73., &p));
    }
    if let Some((ok, _)) = s.feedback {
        let message =
            crate::i18n::system_message(s.prefs.language(), if ok { "已复制" } else { "复制失败" });
        card = card.child(
            text(message)
                .font(small)
                .color(if ok { p.accent } else { p.error })
                .absolute(81., 13.),
        );
    }
    if panel.warning && s.feedback.is_none() {
        card = card.child(
            text(s.prefs.text("历史未保存"))
                .font(small)
                .color(p.error)
                .absolute(81., 13.),
        );
    }
    let original = col()
        .key(format!("source-{}", panel.token))
        .absolute(17., 43.)
        .size(inner, original_h)
        .scroll(ScrollSpec::default())
        .child(
            text(panel.source.to_string())
                .w_full()
                .wrap()
                .font(TextStyle::new(14., 400.).lh(22.))
                .on_layout_tx(move |s: &mut Bubble, rect, tx| {
                    if s.panel.as_ref().is_some_and(|p| p.token == id) {
                        s.original_h = rect[3].clamp(22., 44.);
                        tx.instant();
                    }
                })
                .color(p.dim),
        );
    let output = if let Some(error) = &panel.error {
        crate::i18n::system_message(s.prefs.language(), error)
    } else if let Some(attempt) = panel.retry {
        format!("{} {attempt}", s.prefs.text("正在重试翻译"))
    } else if panel.output.is_empty() {
        s.prefs.text("正在翻译…").to_owned()
    } else {
        panel.output.clone()
    };
    let translated = col()
        .key(format!("translation-{}", panel.token))
        .absolute(17., top)
        .size(inner, visible)
        .scroll(ScrollSpec { stick_bottom: true })
        .child(
            text(output)
                .w_full()
                .wrap()
                .font(TextStyle::new(17., 400.).lh(LINE))
                .on_layout_tx(move |s: &mut Bubble, rect, tx| {
                    if s.panel.as_ref().is_some_and(|p| p.token == id) {
                        let now = Instant::now();
                        s.growth.measure(now, rect[3]);
                        if s.growth.to != s.height {
                            tx.wake_after(Duration::from_millis(10));
                        }
                    }
                })
                .color(if panel.output.is_empty() {
                    p.dim
                } else {
                    p.ink
                }),
        );
    card = card
        .child(original)
        .child(el().absolute(17., sep).size(inner, 1.).fill(p.border))
        .child(
            text(s.prefs.text(if s.prefs.mock {
                "模拟译文"
            } else {
                "译文"
            }))
            .absolute(17., sep + 10.)
            .font(small)
            .color(p.accent),
        )
        .child(translated);
    el().w_full().h_full().child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock, shared::CursorAnchor};
    use std::sync::mpsc;

    fn panel() -> Panel {
        Panel {
            token: 5,
            source: "A quiet evening.".into(),
            output: mock::sample("test", true).into(),
            error: None,
            retry: None,
            warning: false,
            pinned: false,
            done: true,
            anchor: CursorAnchor { x: 30., y: 80. },
        }
    }

    fn setup() -> (rune::Runtime<Bubble>, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let mut bubble = Bubble::new(Preferences::default(), tx);
        bubble.height = LINE * MAX_LINES as f32;
        bubble.panel = Some(panel());
        let mut rt = rune::Runtime::new(
            bubble,
            view,
            (super::super::WIDTH, super::super::HEIGHT),
            rune::Env::new(false, 1.0),
        );
        rt.set_renderer_kind(rune::RendererKind::Cpu);
        rt.frame(0.);
        (rt, rx)
    }

    #[test]
    fn long_translation_scrolls_in_the_viewport_without_moving_tools() {
        let (mut rt, _) = setup();
        let key = "translation-5";
        let tools = rt.presented("关闭浮窗").unwrap().0;
        let viewport = rt.presented(key).unwrap().0;
        let limit = rt.scroll_max_f64(key).unwrap().1;
        assert!(
            limit > 0.,
            "long fixture must have actual scrollable content"
        );
        assert!(viewport[3] <= LINE * MAX_LINES as f32);
        assert_eq!(viewport[3] % LINE, 0.);
        let before = rt.scroll_offset_f64(key).unwrap().1;
        let to = if before > 0. { 0. } else { limit as f32 };
        rt.update(|_, tx| tx.scroll_to_instant(key, 0., to));
        rt.frame(0.02);
        assert_ne!(rt.scroll_offset_f64(key).unwrap().1, before);
        assert_eq!(rt.presented("关闭浮窗").unwrap().0, tools);
    }

    #[test]
    fn two_line_source_leaves_a_whole_number_of_translation_rows() {
        let (mut rt, _) = setup();
        rt.update(|s, tx| {
            s.panel.as_mut().unwrap().source = "a\nb\nc\nd".into();
            tx.instant();
        });
        rt.frame(0.02);
        rt.frame(0.04);
        let (output, _) = rt.presented("translation-5").unwrap();
        assert_eq!(output[3], LINE * 6.);
        assert!(rt.scroll_max_f64("source-5").unwrap().1 > 0.);
    }

    #[test]
    fn narrow_glyphs_use_only_one_laid_out_row() {
        let (mut rt, _) = setup();
        rt.update(|s, tx| {
            s.panel.as_mut().unwrap().source = "i".repeat(42).into();
            tx.instant();
        });
        for i in 1..=4 {
            rt.frame(i as f64 * 0.02);
        }
        assert_eq!(rt.presented("source-5").unwrap().0[3], 22.);
        assert_eq!(rt.scroll_max_f64("source-5").unwrap().1, 0.);
    }

    #[test]
    fn toolbar_routes_pin_copy_theme_and_close_with_the_visible_token() {
        let (mut rt, rx) = setup();
        for (name, action) in [
            ("固定浮窗", Action::Pin),
            ("复制译文", Action::Copy),
            ("深色", Action::Theme(true)),
            ("关闭浮窗", Action::Close),
        ] {
            let ([x, y, w, h], _) = rt.presented(name).unwrap();
            rt.pointer_down(x + w / 2., y + h / 2.);
            rt.pointer_up(x + w / 2., y + h / 2.);
            rt.frame(0.02);
            assert!(
                matches!(rx.try_recv(),Ok(Event::Control(5,a)) if a==action),
                "{name}"
            );
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn pinned_close_targets_new_request_during_debounce() {
        let (mut rt, rx) = setup();
        let ([copy_x, copy_y, ..], _) = rt.presented("复制译文").unwrap();
        rt.update(|s, tx| {
            s.panel.as_mut().unwrap().pinned = true;
            s.rebind_pinned(6, tx);
        });
        rt.frame(0.02);
        // A retiring node can still be observable via presented(). It must not
        // be an actionable element or dispatch a stale clipboard write.
        assert!(rt.find("复制译文").is_none());
        rt.pointer_down(copy_x + 10., copy_y + 10.);
        rt.pointer_up(copy_x + 10., copy_y + 10.);
        rt.frame(0.02);
        assert!(rx.try_recv().is_err());
        let ([x, y, ..], _) = rt.presented("关闭浮窗").unwrap();
        rt.pointer_down(x + 10., y + 10.);
        rt.pointer_up(x + 10., y + 10.);
        rt.frame(0.02);
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::Control(6, Action::Close))
        ));
    }

    #[test]
    fn copy_feedback_is_scoped_and_expires_in_both_themes() {
        let (mut rt, _) = setup();
        rt.update(|s, tx| s.feedback(4, true, tx));
        assert!(rt.state.feedback.is_none());
        for ok in [true, false] {
            rt.update(|s, tx| {
                s.prefs.dark = !s.prefs.dark;
                s.feedback(5, ok, tx);
            });
            let (saved, end) = rt.state.feedback.unwrap();
            assert_eq!(saved, ok);
            rt.update(|s, tx| {
                s.advance(end, tx);
            });
            assert!(rt.state.feedback.is_none());
        }
    }

    #[test]
    fn internal_growth_is_monotonic_bounded_and_finishes() {
        let now = Instant::now();
        let mut g = Growth::new(now);
        g.grow(now, &"line\n".repeat(30));
        assert_eq!(g.height(now), LINE);
        let mid = g.height(now + EASE / 2);
        assert!(mid > LINE && mid < g.to);
        assert_eq!(g.height(now + EASE), MAX_LINES as f32 * LINE);
    }
}
