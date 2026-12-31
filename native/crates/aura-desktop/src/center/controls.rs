use super::{icons::*, style::*, *};
use rune::{Align, Color, Cursor, El, HasPopup, Icon, ScrollSpec, Side, col, el, icon, row};

pub(super) fn hit(
    p: &Style,
    id: impl Into<String>,
    name: impl Into<String>,
    action: impl Fn(&mut Center, &mut Tx) + 'static,
) -> El {
    row()
        .key(id.into())
        .role("button")
        .label(name.into())
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.accent)
        .hit()
        .cursor(Cursor::Pointer)
        .center_y()
        .radius(RADIUS)
        .hover(p.hover)
        .press(p.active)
        .on_press(action)
}
pub(super) fn button(
    p: &Style,
    id: &str,
    name: &str,
    primary: bool,
    action: impl Fn(&mut Center, &mut Tx) + 'static,
) -> El {
    let b = hit(p, id, name, action).center().h(CONTROL).px(14.).gap(8.);
    if primary {
        b.fill(p.primary)
            .hover(p.primary_hover)
            .press(p.primary_pressed)
            .focus_ring(2., 2., p.accent)
            .child(label(name, 14., 600., Color::WHITE))
    } else {
        b.border(1., p.edge).child(label(name, 14., 500., p.ink))
    }
}
pub(super) fn switch(
    p: &Style,
    id: impl Into<String>,
    name: &str,
    on: bool,
    action: impl Fn(&mut Center, &mut Tx) + 'static,
) -> El {
    let mut track = row()
        .size(35., 20.)
        .radius(10.)
        .px(3.)
        .center_y()
        .fill(if on { p.indicator } else { p.edge });
    if on {
        track = track.child(gap())
    }
    track = track.child(el().size(14., 14.).radius(7.).fill(Color::WHITE));
    hit(p, id, name, action)
        .role("switch")
        .checked(on)
        .size(51., CONTROL)
        .center()
        .child(track)
}
pub(super) fn group(p: &Style, name: &str) -> El {
    row()
        .w_full()
        .h(GROUP)
        .center_y()
        .child(label(name, 15., 650., p.ink))
}
pub(super) fn field(p: &Style, symbol: &'static Icon, name: &str, value: El) -> El {
    row()
        .w_full()
        .h(p.row)
        .center_y()
        .gap(12.)
        .child(icon(symbol, 18.).color(p.subtle))
        .child(label(name, 14., 450., p.dim))
        .child(gap())
        .child(value)
}
pub(super) fn scroll(id: &'static str) -> El {
    col()
        .key(id)
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default())
}
pub(super) fn link(p: &Style, id: &str, name: &str, destination: Page) -> El {
    hit(p, id, name, move |s, tx| s.go(destination, tx))
        .h(32.)
        .px(8.)
        .gap(6.)
        .child(label(name, 13., 500., p.accent))
        .child(icon(&RIGHT, 15.).color(p.accent))
}
pub(super) fn selector(s: &Center, p: &Style, menu: Menu, value: &str) -> El {
    let open = s.layer == Some(Layer::Menu(menu));
    hit(p, menu.anchor(), value, move |s, tx| s.open_menu(menu, tx))
        .description(s.tr(menu.label()))
        .expanded(open)
        .has_popup(HasPopup::Menu)
        .h(CONTROL)
        .px(10.)
        .gap(10.)
        .fill(if open { p.active } else { p.field })
        .border(1., if open { p.accent } else { p.edge })
        .child(label(value, 14., 500., p.ink))
        .child(icon(&DOWN, 15.).color(p.dim))
}
pub(super) fn choices(s: &Center, p: &Style, menu: Menu) -> El {
    let names = match menu {
        Menu::Theme => Theme::ALL.map(Theme::label).to_vec(),
        Menu::Pause => PAUSES.to_vec(),
        Menu::Selection => TRIGGERS.to_vec(),
        Menu::Shortcut => KEYS.to_vec(),
        Menu::Profile => PROFILES.iter().map(|v| v.name).collect(),
    };
    let mut list = col()
        .key("choices")
        .role("menu")
        .label(s.tr(menu.label()))
        .anchored(menu.anchor(), Side::Bottom, Align::End, 5.)
        .w(match menu {
            Menu::Profile => 270.,
            Menu::Selection => 228.,
            _ => 184.,
        })
        .fill(p.popup)
        .border(1., p.edge)
        .radius(7.)
        .padding(5.)
        .gap(1.)
        .shadow(5., 16., p.shadow)
        .modal_tx(true, Center::dismiss)
        .key_layer(|_: &mut Center, ev, tx| match ev.key {
            Key::Down => {
                tx.focus_next_in("choices", true);
                true
            }
            Key::Up => {
                tx.focus_previous_in("choices", true);
                true
            }
            _ => false,
        });
    for (index, key) in names.into_iter().enumerate() {
        let current = s.selected(menu) == Some(index);
        let mut item = hit(p, format!("choice-{index}"), s.tr(key), move |s, tx| {
            s.choose(menu, index, tx)
        })
        .w_full()
        .h(36.)
        .px(9.)
        .gap(8.);
        item = if menu == Menu::Pause {
            item.role("menuitem")
        } else {
            item.role("menuitemradio").checked(current)
        };
        if current {
            item = item.fill(p.active)
        }
        item = item
            .child(label(
                s.tr(key),
                14.,
                500.,
                if current { p.active_ink } else { p.ink },
            ))
            .child(gap());
        if menu == Menu::Profile {
            let direction = s.direction(&PROFILES[index]);
            item = item
                .label(format!("{} {direction}", s.tr(key)))
                .child(label(direction, 12., 400., p.dim));
        }
        if menu != Menu::Pause {
            item = item.child(if current {
                icon(&CHECK, 16.).color(p.accent)
            } else {
                el().size(16., 16.)
            });
        }
        list = list.child(item);
    }
    list
}

pub(super) fn dialog(s: &Center, p: &Style, dialog: Dialog) -> El {
    let (title, detail, confirm) = match dialog {
        Dialog::Clipboard => (
            "启用复制后翻译",
            "正式启用后，Aura 会自动读取允许应用中的复制内容并交给对应方案翻译。此次预览仅模拟开关。",
            Some("确认启用"),
        ),
        Dialog::Help => (
            "键盘操作",
            "Ctrl + 1–5　切换页面\nCtrl + F　搜索应用\nTab / Shift + Tab　移动焦点\n↑ / ↓　选择菜单项\nEnter　确认选择\nEsc　关闭菜单或对话框",
            None,
        ),
        Dialog::Reset => (
            "还原示例设置？",
            "当前预览中的方案、触发方式和应用权限将重置。保留界面语言和主题。",
            Some("还原示例"),
        ),
        Dialog::Sample => ("浮窗预览", "", None),
    };
    let mut box_ = col()
        .key("dialog")
        .role("dialog")
        .label(s.tr(title))
        .modal_tx(true, Center::dismiss)
        .w(430.)
        .padding(22.)
        .gap(18.)
        .fill(p.popup)
        .radius(8.)
        .border(1., p.edge)
        .shadow(8., 24., p.shadow);
    if dialog == Dialog::Sample {
        let profile = &PROFILES[s.state.active];
        box_ = box_
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(super::view::logo(22.))
                    .child(label("Aura", 15., 650., p.ink))
                    .child(gap())
                    .child(label(s.tr("浮窗预览"), 13., 450., p.subtle)),
            )
            .child(
                label(profile.result, 17., 450., p.ink)
                    .font(rune::TextStyle::new(17., 450.).lh(28.))
                    .w_full()
                    .wrap()
                    .selection_color(p.selection)
                    .selectable(true),
            )
    } else {
        box_ = box_
            .child(label(s.tr(title), 17., 650., p.ink))
            .child(label(s.tr(detail), 14., 400., p.dim).w_full().wrap())
    }
    let mut bar = row().w_full().center_y().gap(8.);
    if dialog == Dialog::Sample {
        bar = bar.child(label(
            format!(
                "{}  ·  {}",
                s.direction(&PROFILES[s.state.active]),
                s.tr(PROFILES[s.state.active].name)
            ),
            13.,
            450.,
            p.dim,
        ))
    }
    bar = bar.child(gap()).child(button(
        p,
        "dismiss",
        s.tr(if confirm.is_some() {
            "取消"
        } else {
            "完成"
        }),
        false,
        Center::dismiss,
    ));
    if let Some(key) = confirm {
        bar = bar.child(button(p, "confirm", s.tr(key), true, move |s, tx| {
            if s.layer != Some(Layer::Dialog(dialog)) {
                return;
            }
            match dialog {
                Dialog::Clipboard => s.state.clipboard = true,
                Dialog::Reset => {
                    s.state = Preview::default();
                    s.browsing = 0;
                    s.history = 0;
                    s.search = TextEdit::default();
                }
                _ => return,
            }
            s.dismiss(tx)
        }))
    }
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .fill(Color::srgba(0x090e155f))
        .center()
        .child(box_.child(bar))
}
