//! Only an explicit tray/shortcut action opens this keyboard-owning window.
//! Submission hands the result to the same non-activating overlay as selection.
use super::*;
use crate::{center, overlay::theme::Palette, shared::CursorAnchor};
use rune::{
    Color, Cursor, Cx, El, Icon, ScrollSpec, TextStyle, col, el, icon, row, text, text_input,
};

pub(super) const INITIAL: (f32, f32) = (390., 224.);
pub(super) const MIN: (f32, f32) = (360., 194.);
pub(super) const HEADER: f32 = 43.;
const CLOSE: Icon = Icon {
    name: "input-close",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.8" d="M6 6l12 12M6 18 18 6"/>"#,
};
const SAVE: Icon = Icon {
    name: "input-save",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-linejoin="round" stroke-width="1.7" d="M4 3h12l5 5v13H3V3z M8 3v6h8V3M7 21v-8h10v8"/>"#,
};

impl Editor {
    pub(super) fn use_active_profile(&mut self) {
        self.profile = self
            .seed
            .choices
            .iter()
            .position(|p| p.route.active_profile_id == self.seed.active)
            .unwrap_or(0);
        self.from = self.choice().from.clone();
        self.to = self.choice().to.clone();
    }
    pub fn focus_input(&mut self, tx: &mut Tx) {
        if self.compact && matches!(self.page, Page::Edit) && !self.composing() {
            tx.focus("source", false);
            tx.instant();
        }
    }
    pub(super) fn input_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.composing() || event.mods.alt || event.mods.shift {
            return false;
        }
        if self.submitting || matches!(self.page, Page::Saving(..)) {
            return true;
        }
        if event.key == InputKey::Escape {
            if !tx.key_repeat() {
                if matches!(self.page, Page::Edit) {
                    tx.close_window()
                } else {
                    self.back(tx)
                }
            }
        } else if !matches!(self.page, Page::Edit) {
            return false;
        } else if event.key == InputKey::Enter && event.mods.cmd {
            if !tx.key_repeat() {
                self.send_input();
            }
        } else if event.is_command('s') {
            if !tx.key_repeat() {
                self.save(true, None);
            }
        } else if event.is_command('n') {
            if !tx.key_repeat() {
                self.clear_input(tx);
            }
        } else {
            return false;
        }
        true
    }
    fn clear_input(&mut self, tx: &mut Tx) {
        if !self.composing() && !self.submitting {
            self.input.replace_text_recorded("");
            self.notice("", false);
            self.feedback = None;
            self.focus_input(tx);
        }
    }
    fn send_input(&mut self) {
        if self.submitting || !matches!(self.page, Page::Edit) || !self.can_send() {
            return;
        }
        let at = self
            .window
            .lock()
            .unwrap()
            .as_ref()
            .and_then(WindowHandle::placement)
            .map_or(CursorAnchor { x: 0., y: 0. }, |p| CursorAnchor {
                x: p.position.0 as f64,
                y: p.position.1 as f64,
            });
        self.submitting = true;
        self.feedback = None;
        self.notice("", false);
        self.post(Command::Manual(
            self.draft(),
            self.choice().route.clone(),
            at,
        ));
    }
    pub fn submitted(&mut self, result: Result<(), String>, tx: &mut Tx) {
        if !self.submitting {
            return;
        }
        self.submitting = false;
        match result {
            Ok(()) => self.baseline.clone_from(&self.input.text),
            Err(reason) => {
                self.notice(reason, true);
                self.focus_input(tx);
            }
        }
    }
}

fn tool(
    p: &Palette,
    key: &'static str,
    name: &'static str,
    glyph: &'static Icon,
    action: fn(&mut Editor, &mut Tx),
) -> El {
    el().key(key)
        .role("button")
        .label(name)
        .help(name)
        .size(30., 30.)
        .center()
        .radius(5.)
        .hover(p.tint)
        .hit()
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1., p.accent)
        .cursor(Cursor::Pointer)
        .on_press(action)
        .child(icon(glyph, 17.).color(p.dim))
}
pub(super) fn render(s: &Editor, cx: &mut Cx<Editor>) -> El {
    let p = Palette::new(s.prefs.is_dark(cx.system_dark()));
    let mut root = col().key("manual-input").w_full().h_full().fill(p.paper);
    if !matches!(s.page, Page::Edit) {
        return root.child(view::confirm(s, &p).key("input-dialog").px(12.));
    }
    let small = TextStyle::new(13., 500.).lh(19.);
    let count = s.input.text.chars().count();
    let mut bar = row()
        .w_full()
        .h(HEADER)
        .pl(15.)
        .pr(8.)
        .gap(6.)
        .center_y()
        .window_drag()
        .child(center::logo(20.))
        .child(
            text(s.tr("手动输入"))
                .font(TextStyle::new(13., 650.))
                .color(p.ink),
        )
        .child(
            text(&s.choice().name)
                .font(small)
                .color(p.dim)
                .w(0.)
                .grow(1.)
                .truncate(),
        );
    if let Ok(Some(_)) = &s.seed.saved {
        bar = bar.child(tool(
            &p,
            "draft",
            s.tr("草稿"),
            &center::icons::HISTORY,
            |s, tx| {
                if !s.composing() {
                    s.page = Page::Draft;
                    tx.focus("cancel-dialog", true);
                }
            },
        ));
    }
    if count > 0 {
        bar = bar
            .child(tool(&p, "save", s.tr("保存草稿"), &SAVE, |s, _| {
                s.save(true, None)
            }))
            .child(tool(
                &p,
                "clear-input",
                s.tr("清空输入"),
                &center::icons::TRASH,
                Editor::clear_input,
            ));
    }
    bar = bar.child(tool(
        &p,
        "close-input",
        s.tr("关闭翻译窗"),
        &CLOSE,
        |s, tx| {
            if !s.composing() {
                tx.close_window()
            }
        },
    ));
    let input = text_input(&s.input, TextStyle::new(17., 400.).lh(26.))
        .key("source")
        .label(s.tr("原文"))
        .w_full()
        .min_h((cx.window_size().1 - 119.).max(54.))
        .wrap()
        .return_inserts_newline(true)
        .color(p.ink)
        .caret_color(p.accent)
        .selection_color(Color::srgb(if p.dark { 0x315c89 } else { 0xbadaff }))
        .placeholder(s.tr("输入或粘贴原文…"), p.dim)
        .on_edit(|s: &mut Editor| &mut s.input)
        .on_input_change(|s: &mut Editor, _| {
            s.notice("", false);
            s.feedback = None;
        });
    let enabled = s.can_send() && !s.submitting;
    let (hint, error) = if count > 32000 {
        (s.tr("请检查原文长度。").to_string(), true)
    } else if let Some((msg, _)) = s.feedback {
        (s.tr(msg).into(), false)
    } else if !s.status.is_empty() {
        (
            crate::i18n::system_message(s.prefs.language(), &s.status),
            s.error,
        )
    } else {
        let from = if s.from == "auto" && !s.choice().second.is_empty() {
            &s.choice().second
        } else {
            &s.from
        };
        (
            format!(
                "{}  {}  {}",
                view::lang(s, from),
                if from == &s.from { "→" } else { "⇄" },
                view::lang(s, &s.to)
            ),
            false,
        )
    };
    let mut send = row()
        .key("send")
        .role("button")
        .label(s.tr("翻译"))
        .description("Ctrl+Enter")
        .disabled(!enabled)
        .h(34.)
        .px(13.)
        .center()
        .radius(5.)
        .fill(if enabled {
            Color::srgb(0x2173dd)
        } else {
            p.tint
        })
        .child(
            text(s.tr("翻译"))
                .font(TextStyle::new(14., 600.))
                .color(if enabled { Color::WHITE } else { p.dim }),
        );
    if enabled {
        send = send
            .hit()
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .focus_ring(1.5, 1., p.accent)
            .hover(Color::srgb(0x1c68cc))
            .on_press(Editor::send_input);
    }
    let status = text(&hint)
        .role(if error { "alert" } else { "status" })
        .help(hint.clone())
        .font(small)
        .color(if error { p.error } else { p.dim })
        .w(0.)
        .grow(1.);
    let footer = row()
        .key("input-actions")
        .w_full()
        .h(55.)
        .pl(16.)
        .pr(12.)
        .gap(11.)
        .center_y();
    let footer = if error {
        footer.child(status.wrap())
    } else {
        footer.child(status.truncate()).child(
            text("Ctrl+Enter")
                .key("send-shortcut")
                .font(TextStyle::new(12., 400.))
                .color(p.dim),
        )
    };
    root = root
        .child(bar.key("input-header"))
        .child(el().key("input-line").w_full().h(1.).fill(p.border))
        .child(
            col()
                .key("input-body")
                .w_full()
                .min_h(0.)
                .grow(1.)
                .px(16.)
                .py(10.)
                .child(
                    col()
                        .key("source-scroll")
                        .grow(1.)
                        .min_h(0.)
                        .w_full()
                        .scroll(ScrollSpec::default())
                        .child(input),
                ),
        )
        .child(footer.child(send));
    if s.submitting { root.inert() } else { root }
}
