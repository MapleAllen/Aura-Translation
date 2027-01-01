use super::{controls::*, icons::*, style::*, *};
use rune::{El, HasPopup, col, el, icon, row};

fn status_bar(s: &Center, p: &Style) -> El {
    let state = s.state.status();
    let (text, color) = match state {
        Status::Ready if s.managed && !s.listening => ("桌面监听未启动", p.subtle),
        Status::Ready
            if s.managed
                && (s.entries[s.state.active].blocked
                    || s.local_session && !s.entries[s.state.active].local) =>
        {
            ("仅本机策略已阻止", p.warning)
        }
        Status::Ready => ("自动翻译已开启", p.accent),
        Status::Paused => ("自动翻译已暂停", p.warning),
        Status::NoApps => ("未允许任何应用", p.warning),
        Status::Off => ("自动翻译已关闭", p.subtle),
        Status::ServicePaused if s.managed && !s.settings.configured => {
            ("账号翻译未开启", p.subtle)
        }
        Status::ServicePaused => ("账号翻译已暂停", p.warning),
    };
    let mut status = row()
        .key("run-status")
        .role("status")
        .center_y()
        .gap(10.)
        .child(mark(color))
        .child(label(
            s.tr(text),
            if p.compact { 17. } else { 19. },
            650.,
            p.ink,
        ));
    if state == Status::Paused
        && let Pause::Until { minutes, .. } = s.state.pause
    {
        status = status.child(label(
            s.tr("剩余 {0} 分钟").replace("{0}", &minutes.to_string()),
            13.,
            450.,
            p.dim,
        ));
    }
    let action = match state {
        Status::Ready => hit(p, "pause", s.tr("暂停自动翻译"), |s, tx| {
            s.open_menu(Menu::Pause, tx)
        })
        .expanded(s.layer == Some(Layer::Menu(Menu::Pause)))
        .has_popup(HasPopup::Menu)
        .border(1., p.edge)
        .h(CONTROL)
        .px(11.)
        .gap(7.)
        .child(icon(&PAUSE, 15.).color(p.dim))
        .child(label(s.tr("暂停"), 14., 500., p.ink))
        .child(icon(&DOWN, 14.).color(p.dim)),
        Status::Paused => hit(p, "pause", s.tr("恢复自动翻译"), |s, tx| {
            if s.managed {
                s.change_setting(preferences::Field::Pause, 3, tx)
            } else {
                s.state.pause = Pause::Off
            }
        })
        .border(1., p.edge)
        .h(CONTROL)
        .px(11.)
        .gap(7.)
        .child(icon(&PLAY, 15.).color(p.dim))
        .child(label(s.tr("恢复"), 14., 500., p.ink)),
        Status::Off => button(
            p,
            "enable-selection",
            s.tr("启用划词"),
            false,
            |s, tx| {
                if s.managed {
                    s.change_setting(preferences::Field::Selection, 0, tx)
                } else {
                    s.state.selection = 0
                }
            },
        ),
        Status::NoApps => link(p, "choose-apps", s.tr("选择应用"), Page::Apps),
        Status::ServicePaused if s.managed => {
            button(p, "account", s.tr("允许账号翻译"), true, |s, tx| {
                s.change_setting(preferences::Field::Account, 1, tx)
            })
        }
        Status::ServicePaused => link(p, "account", s.tr("服务设置"), Page::Settings),
    };
    let bar = row()
        .h(p.status_height)
        .w_full()
        .center_y()
        .gap(10.)
        .child(status)
        .child(gap())
        .child(action);
    if s.managed {
        return bar;
    }
    bar.child(
        hit(p, "sample", s.tr("预览浮窗"), |s, tx| {
            s.dialog(Dialog::Sample, tx)
        })
        .h(CONTROL)
        .px(14.)
        .gap(8.)
        .child(icon(&BUBBLE, 16.).color(p.accent))
        .child(label(s.tr("预览浮窗"), 14., 600., p.accent)),
    )
}

fn shortcut(s: &Center, p: &Style) -> El {
    let key = if s.managed && !s.settings.hotkey.is_empty() {
        &s.settings.hotkey
    } else {
        s.tr(KEYS[s.state.shortcut])
    };
    let mut keycaps = hit(p, "shortcut", key.replace('+', " "), |s, tx| {
        s.open_menu(Menu::Shortcut, tx)
    })
    .description(s.tr("快捷键翻译"))
    .h(CONTROL)
    .gap(5.)
    .px(9.)
    .expanded(s.layer == Some(Layer::Menu(Menu::Shortcut)))
    .has_popup(HasPopup::Menu);
    for part in key.split('+') {
        keycaps = keycaps.child(
            el().h(24.)
                .px(7.)
                .center()
                .fill(p.field)
                .border(1., p.edge)
                .radius(4.)
                .child(label(part, 12., 500., p.ink).max_w(100.).truncate()),
        )
    }
    keycaps.child(icon(&DOWN, 15.).color(p.dim))
}

pub(super) fn body(s: &Center, p: &Style) -> El {
    #[cfg(feature = "standalone")]
    if let Some(form) = &s.connection {
        return connection::body(s, form, p);
    }
    let d = &s.state;
    let profile = &s.entries[d.active].fields;
    let two = !profile.second.is_empty();
    let from = label(
        s.lang(if two { &profile.second } else { &profile.from }),
        14.,
        500.,
        p.ink,
    );
    let to = label(s.lang(&profile.to), 14., 500., p.ink);
    let direction = row()
        .center_y()
        .gap(10.)
        .pr(10.)
        .child(from)
        .child(label(if two { "⇄" } else { "→" }, 16., 400., p.subtle))
        .child(to);
    let model = &s.entries[d.active].service;
    let service = hit(p, "service", model, |s, tx| {
        #[cfg(feature = "standalone")]
        if s.managed && !s.settings.host {
            return s.open_connection(tx);
        }
        s.go(Page::Settings, tx)
    })
    .description(s.tr("服务与账号"))
    .h(CONTROL)
    .px(8.)
    .gap(9.)
    .child(
        label(model, 13., 450., p.dim)
            .max_w(if p.compact { 280. } else { 410. })
            .truncate(),
    )
    .child(icon(&RIGHT, 16.).color(p.dim));
    let copy = row()
        .center_y()
        .gap(4.)
        .child(label(
            s.tr(if d.clipboard {
                "已开启"
            } else {
                "已关闭"
            }),
            13.,
            400.,
            p.dim,
        ))
        .child(switch(
            p,
            "clipboard",
            s.tr("复制后翻译"),
            d.clipboard,
            |s, tx| {
                if s.managed {
                    s.change_setting(
                        preferences::Field::Clipboard,
                        usize::from(!s.state.clipboard),
                        tx,
                    )
                } else if s.state.clipboard {
                    s.state.clipboard = false
                } else {
                    s.dialog(Dialog::Clipboard, tx)
                }
            },
        ));
    let count = d.rules.allowed();
    let total = d.rules.items.len();
    let allowed = if s.managed && d.rules.default_on && total == count {
        s.tr("默认允许所有应用").into()
    } else if s.managed && d.rules.default_on {
        s.tr("默认允许 · 已禁止 {0} 个应用")
            .replace("{0}", &(total - count).to_string())
    } else {
        s.tr("已允许 {0} / {1} 个应用")
            .replace("{0}", &count.to_string())
            .replace("{1}", &total.to_string())
    };
    let trigger = if d.selection == 1 {
        s.trigger_names()[2].clone()
    } else {
        s.tr(TRIGGERS[d.selection]).into()
    };
    let scope = hit(p, "scope", &allowed, |s, tx| s.go(Page::Apps, tx))
        .h(CONTROL)
        .gap(9.)
        .px(8.)
        .child(label(allowed, 14., 500., p.ink))
        .child(icon(&RIGHT, 16.).color(p.dim));
    let fields = col()
        .w_full()
        .px(p.inset)
        .child(status_bar(s, p))
        .child(line(p))
        .child(el().h(p.before_config))
        .child(group(p, s.tr("翻译配置")).child(gap()).child(link(
            p,
            "manage",
            s.tr("管理翻译方案"),
            Page::Profiles,
        )))
        .child(field(
            p,
            &LAYERS,
            s.tr("当前方案"),
            selector(s, p, Menu::Profile, &profile.name),
        ))
        .child(line(p))
        .child(field(p, &LANGUAGES, s.tr("语言方向"), direction))
        .child(line(p))
        .child(field(p, &SERVICE, s.tr("翻译服务"), service))
        .child(el().h(p.before_triggers))
        .child(group(p, s.tr("触发与范围")))
        .child(field(
            p,
            &SELECT,
            s.tr("划词翻译"),
            selector(s, p, Menu::Selection, &trigger),
        ))
        .child(line(p))
        .child(field(p, &COPY, s.tr("复制后翻译"), copy))
        .child(line(p))
        .child(field(p, &KEYBOARD, s.tr("快捷键翻译"), shortcut(s, p)))
        .child(line(p))
        .child(field(p, &APPS_ICON, s.tr("应用范围"), scope));
    scroll("overview-body").child(fields)
}
