//! Navigation destinations for evaluating the shell, with shared, in-memory
//! examples only. Full profile editing, history actions and account setup
//! belong to the next acceptance steps.
use super::{controls::*, icons::*, style::*, *};
use rune::{Align, El, col, el, icon, row, text_input};

fn index(p: &Style, entries: El, heading: &str) -> El {
    col()
        .w(if p.compact { 202. } else { 246. })
        .h_full()
        .fill(p.field)
        .px(12.)
        .py(18.)
        .gap(9.)
        .child(row().px(10.).child(label(heading, 13., 550., p.dim)))
        .child(entries)
}
fn item(
    p: &Style,
    key: String,
    name: &str,
    selected: bool,
    action: impl Fn(&mut Center, &mut Tx) + 'static,
) -> El {
    let b = hit(p, key, name, action)
        .w_full()
        .px(12.)
        .gap(8.)
        .checked(selected);
    if selected {
        b.fill(p.active)
            .child(el().absolute(0., 0.).w(2.).h_full().fill(p.indicator))
    } else {
        b
    }
}
fn detail(p: &Style) -> El {
    col().w(0.).grow(1.).h_full().px(p.inset).py(22.).gap(14.)
}
pub(super) fn profiles(s: &Center, p: &Style) -> El {
    let mut entries = scroll("profile-index").gap(4.);
    for (i, v) in PROFILES.iter().enumerate() {
        let browsing = s.browsing == i;
        let mut row = item(
            p,
            format!("profile-{i}"),
            s.tr(v.name),
            browsing,
            move |s, _| s.browsing = i,
        )
        .h(44.)
        .child(label(
            s.tr(v.name),
            14.,
            500.,
            if browsing { p.active_ink } else { p.ink },
        ))
        .child(gap());
        if i == s.state.active {
            row = row
                .description(s.tr("使用中"))
                .child(icon(&CHECK, 16.).color(p.accent))
        }
        entries = entries.child(row);
    }
    let selected = &PROFILES[s.browsing];
    let mut heading = row().w_full().center_y().gap(10.).h(34.).child(label(
        s.tr(selected.name),
        19.,
        650.,
        p.ink,
    ));
    if s.state.active == s.browsing {
        heading = heading.child(label(s.tr("使用中"), 13., 500., p.accent))
    }
    let mut foot = row()
        .center_y()
        .w_full()
        .h(CONTROL)
        .child(label(
            format!(
                "{} · {}",
                s.tr("当前方案"),
                s.tr(PROFILES[s.state.active].name)
            ),
            13.,
            450.,
            p.dim,
        ))
        .child(gap());
    if s.state.active != s.browsing {
        foot = foot.child(button(
            p,
            "activate",
            s.tr("启用此方案"),
            true,
            |s, _| s.state.active = s.browsing,
        ))
    }
    let fields = col()
        .w_full()
        .child(group(p, s.tr("翻译配置")))
        .child(field(
            p,
            &LANGUAGES,
            s.tr("语言方向"),
            label(s.direction(selected), 14., 500., p.ink),
        ))
        .child(line(p))
        .child(field(
            p,
            &SERVICE,
            s.tr("翻译服务"),
            label("DeepSeek Flash", 14., 500., p.ink),
        ))
        .child(el().h(20.))
        .child(group(p, s.tr("自定义提示词")))
        .child(
            label(s.tr(selected.instruction), 14., 400., p.dim)
                .w_full()
                .wrap(),
        );
    row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(index(p, entries, s.tr("全部方案")))
        .child(
            detail(p)
                .child(heading)
                .child(line(p))
                .child(scroll("profile-fields").child(fields))
                .child(line(p))
                .child(foot),
        )
}

pub(super) fn apps(s: &Center, p: &Style) -> El {
    let search = text_input(&s.search, font(14., 400.))
        .key("search")
        .label(s.tr("搜索应用"))
        .placeholder(s.tr("搜索应用"), p.subtle)
        .color(p.ink)
        .caret_color(p.accent)
        .selection_color(p.selection)
        .single_line()
        .h(CONTROL - 2.)
        .align_y(Align::Center)
        .w(0.)
        .grow(1.)
        .on_edit(|s: &mut Center| &mut s.search);
    let n = s.state.allowed.iter().filter(|x| **x).count();
    let toolbar = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            row()
                .w(256.)
                .h(CONTROL)
                .gap(8.)
                .center_y()
                .px(10.)
                .fill(p.field)
                .border(1., p.edge)
                .radius(RADIUS)
                .focus_within_ring(1.5, 0., p.accent)
                .child(icon(&SEARCH, 16.).color(p.dim))
                .child(search),
        )
        .child(gap())
        .child(label(
            format!("{}   {n} / {}", s.tr("已允许"), APPS.len()),
            13.,
            500.,
            p.dim,
        ));
    let table_row = || row().px(12.).gap(10.).w_full().center_y();
    let head = table_row()
        .h(36.)
        .fill(p.field)
        .child(label(s.tr("应用名称"), 13., 500., p.dim).w(0.).grow(1.))
        .child(label(s.tr("翻译方案"), 13., 500., p.dim).w(168.))
        .child(label(s.tr("自动翻译"), 13., 500., p.dim).w(155.));
    let mut table = scroll("app-list");
    let query = s.search.text.trim().to_lowercase();
    let mut any = false;
    for (i, &name) in APPS
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&query))
    {
        any = true;
        let enabled = s.state.allowed[i];
        let value = if enabled {
            s.tr(PROFILES[s.state.active].name)
        } else {
            "—"
        };
        table = table
            .child(
                table_row()
                    .h(p.row)
                    .child(label(name, 14., 500., p.ink).w(0.).grow(1.).truncate())
                    .child(label(value, 14., 400., p.dim).w(168.))
                    .child(
                        row()
                            .center_y()
                            .w(155.)
                            .gap(6.)
                            .child(switch(
                                p,
                                format!("allow-{i}"),
                                name,
                                enabled,
                                move |s, _| s.state.allowed[i] = !s.state.allowed[i],
                            ))
                            .child(label(
                                s.tr(if enabled { "已允许" } else { "已禁止" }),
                                13.,
                                450.,
                                p.dim,
                            )),
                    ),
            )
            .child(line(p));
    }
    if !any {
        table = table.child(row().w_full().h(80.).center().child(label(
            s.tr("没有匹配的应用"),
            14.,
            450.,
            p.dim,
        )))
    }
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(p.inset)
        .py(20.)
        .gap(14.)
        .child(toolbar)
        .child(col().w_full().grow(1.).min_h(0.).child(head).child(table))
}

pub(super) fn history(s: &Center, p: &Style) -> El {
    let mut entries = scroll("history-index").gap(4.);
    for (i, v) in PROFILES.iter().enumerate() {
        let selected = i == s.history;
        entries = entries.child(
            item(
                p,
                format!("record-{i}"),
                &format!("{} {}", v.original, s.tr(v.name)),
                selected,
                move |s, _| s.history = i,
            )
            .h(68.)
            .help(v.original)
            .child(
                col()
                    .w_full()
                    .gap(6.)
                    .child(
                        label(
                            v.original,
                            14.,
                            500.,
                            if selected { p.active_ink } else { p.ink },
                        )
                        .w_full()
                        .truncate(),
                    )
                    .child(label(s.tr(v.name), 12., 400., p.dim)),
            ),
        );
    }
    let v = &PROFILES[s.history];
    let mut body = scroll("entry-body").gap(12.);
    for (name, passage) in [("原文", v.original), ("译文", v.result)] {
        body = body
            .child(label(s.tr(name), 13., 550., p.subtle))
            .child(
                label(passage, 16., 400., p.ink)
                    .w_full()
                    .wrap()
                    .selection_color(p.selection)
                    .selectable(true),
            )
            .child(el().h(12.));
    }
    row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(index(p, entries, s.tr("近期翻译")))
        .child(
            detail(p)
                .child(label(s.direction(v), 18., 650., p.ink))
                .child(label(
                    format!("{}  ·  DeepSeek Flash", s.tr(v.name)),
                    13.,
                    450.,
                    p.dim,
                ))
                .child(line(p))
                .child(body),
        )
}

pub(super) fn settings(s: &Center, p: &Style) -> El {
    let mut themes = row().gap(4.).center_y();
    for theme in Theme::ALL {
        let on = s.appearance.theme == theme;
        themes = themes.child(
            hit(
                p,
                format!("theme-{theme:?}"),
                s.tr(theme.label()),
                move |s, _| s.appearance.theme = theme,
            )
            .checked(on)
            .h(CONTROL)
            .px(12.)
            .fill(if on { p.active } else { p.field })
            .child(label(
                s.tr(theme.label()),
                14.,
                500.,
                if on { p.active_ink } else { p.dim },
            )),
        )
    }
    let mut langs = row().gap(4.).center_y();
    for (english, name) in [(false, "简体中文"), (true, "English")] {
        let on = s.appearance.english == english;
        langs = langs.child(
            hit(p, if english { "en" } else { "zh" }, name, move |s, tx| {
                s.appearance.english = english;
                tx.instant()
            })
            .checked(on)
            .h(CONTROL)
            .px(12.)
            .fill(if on { p.active } else { p.field })
            .child(label(
                name,
                14.,
                500.,
                if on { p.active_ink } else { p.dim },
            )),
        )
    }
    let status = if s.state.service_paused {
        "已暂停"
    } else {
        "已开启"
    };
    let service = row()
        .center_y()
        .gap(7.)
        .child(label(s.tr(status), 13., 450., p.dim))
        .child(switch(
            p,
            "service-toggle",
            s.tr("账号翻译"),
            !s.state.service_paused,
            |s, _| s.state.service_paused = !s.state.service_paused,
        ));
    let notice = s.tr("正式使用时，原文、提示词和相关术语将发送给 DeepSeek，并可能扣减 Harness 账号余额。本次预览不发送请求。");
    let content = col()
        .w_full()
        .px(p.inset)
        .py(22.)
        .child(group(p, s.tr("服务与账号")))
        .child(field(
            p,
            &SERVICE,
            s.tr("翻译服务"),
            label("DeepSeek Harness  ·  DeepSeek Flash", 14., 500., p.ink),
        ))
        .child(line(p))
        .child(field(p, &SHIELD, s.tr("账号翻译"), service))
        .child(label(notice, 13., 400., p.dim).w_full().wrap())
        .child(el().h(28.))
        .child(group(p, s.tr("外观")))
        .child(field(p, &MONITOR, s.tr("主题"), themes))
        .child(line(p))
        .child(field(p, &GLOBE, s.tr("界面语言"), langs));
    scroll("settings-body").child(content)
}
