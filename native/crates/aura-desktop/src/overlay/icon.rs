use super::{ICON, theme::Palette};
use crate::{Event, Preferences};
use rune::{Cursor, Cx, El, Pixels, el};
use std::sync::mpsc::Sender;

pub(super) struct IconState {
    pub token: Option<u64>,
    pub mark: Pixels,
    pub preferences: Preferences,
    pub send: Sender<Event>,
}

pub(super) fn view(s: &IconState, cx: &mut Cx<IconState>) -> El {
    let Some(token) = s.token else { return el() };
    let p = Palette::new(s.preferences.is_dark(cx.system_dark()));
    el().key("selection-icon")
        .role("button")
        .label(s.preferences.text("翻译选区"))
        .size(ICON, ICON)
        .radius(14.)
        .border(1., p.border)
        .fill(p.paper)
        .hover(p.tint)
        .center()
        .hit()
        .cursor(Cursor::Pointer)
        .child(el().size(34., 34.).pixels(&s.mark))
        .on_press(move |s: &mut IconState| {
            if s.token == Some(token) {
                s.token = None;
                let _ = s.send.send(Event::Accept(token));
            }
        })
}
