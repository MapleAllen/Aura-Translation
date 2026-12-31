use super::{controls::*, icons::*, style::*, *};
use rune::{Align, El, col, icon, row, text_input};

fn header(s: &Center, p: &Style) -> El {
    let current = &s.entries[s.browsing];
    let title = if s.draft.creating() {
        s.tr("新建方案")
    } else {
        &current.fields.name
    };
    let mut head = row()
        .w_full()
        .h(CONTROL)
        .center_y()
        .gap(10.)
        .child(label(title, 18., 650., p.ink).truncate().help(title));
    if s.dirty() {
        head = head.child(label(s.tr("未保存"), 13., 500., p.warning));
    } else if s.browsing == s.state.active {
        head = head.child(label(s.tr("使用中"), 13., 500., p.accent));
    }
    if !s.draft.creating() {
        head = head.child(gap()).child(
            hit(p, "duplicate", s.tr("复制方案"), |s, tx| {
                s.leave(Next::Copy, tx)
            })
            .h(CONTROL)
            .px(8.)
            .gap(6.)
            .child(icon(&COPY, 15.).color(p.accent))
            .child(label(s.tr("复制方案"), 13., 500., p.accent)),
        );
        if s.browsing != s.state.active && !s.dirty() {
            head = head.child(
                hit(p, "delete", s.tr("删除方案"), |s, tx| {
                    if s.entries[s.browsing].bound {
                        s.notice = Some((store::BOUND, true))
                    } else {
                        s.dialog(Dialog::Delete, tx)
                    }
                })
                .size(CONTROL, CONTROL)
                .center()
                .help(s.tr("删除方案"))
                .child(icon(&TRASH, 17.).color(p.dim)),
            );
        }
    }
    head
}
fn form(s: &Center, p: &Style) -> El {
    let name = text_input(&s.draft.name, font(14., 450.))
        .key("profile-name")
        .label(s.tr("方案名称"))
        .placeholder(s.tr("方案名称"), p.subtle)
        .single_line()
        .align_y(Align::Center)
        .h(CONTROL)
        .w_full()
        .px(10.)
        .fill(p.field)
        .color(p.ink)
        .border(1., p.edge)
        .radius(RADIUS)
        .focus_ring(1.5, -1., p.accent)
        .caret_color(p.accent)
        .selection_color(p.selection)
        .on_edit(|s: &mut Center| &mut s.draft.name)
        .on_input_change(|s: &mut Center, _| s.notice = None);
    let language = |menu| {
        col()
            .w(0.)
            .grow(1.)
            .gap(6.)
            .child(label(s.menu_name(menu), 13., 500., p.dim))
            .child(selector(s, p, menu, s.lang(s.draft.language(menu))).w_full())
    };
    let languages = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(language(Menu::From))
        .child(col().pt(23.).child(label(
            if s.draft.two_way() { "⇄" } else { "→" },
            17.,
            400.,
            p.subtle,
        )))
        .child(language(Menu::To));
    let smart = row()
        .w_full()
        .h(CONTROL)
        .center_y()
        .child(label(s.tr("智能双向"), 14., 500., p.dim))
        .child(gap())
        .child(switch(
            p,
            "two-way",
            s.tr("智能双向"),
            s.draft.two_way(),
            |s, _| {
                if !s.composing() {
                    s.draft.toggle_two_way();
                    s.notice = None
                }
            },
        ));
    let service = &s.draft_base().service;
    let service = row()
        .w_full()
        .h(30.)
        .gap(14.)
        .center_y()
        .child(label(s.tr("翻译服务"), 14., 500., p.dim))
        .child(gap())
        .child(label(service, 14., 450., p.ink).truncate().help(service));
    let prompt = text_input(&s.draft.prompt, font(14., 400.))
        .key("profile-prompt")
        .label(s.tr("自定义提示词"))
        .placeholder(s.tr("领域、风格与格式要求"), p.subtle)
        .w_full()
        .min_h(if p.compact { 62. } else { 130. })
        .wrap()
        .return_inserts_newline(true)
        .padding(10.)
        .fill(p.field)
        .border(1., p.edge)
        .radius(RADIUS)
        .focus_ring(1.5, -1., p.accent)
        .color(p.ink)
        .caret_color(p.accent)
        .selection_color(p.selection)
        .on_edit(|s: &mut Center| &mut s.draft.prompt)
        .on_input_change(|s: &mut Center, _| s.notice = None);
    let mut fields = col()
        .w_full()
        .gap(if p.compact { 8. } else { 14. })
        .py(2.)
        .child(
            col()
                .w_full()
                .gap(6.)
                .child(label(s.tr("方案名称"), 13., 500., p.dim))
                .child(name),
        )
        .child(languages)
        .child(smart)
        .child(line(p))
        .child(service);
    if s.persistent() && s.draft.creating() {
        fields = fields.child(
            label(s.tr("新方案不复制密钥或 MCP 执行授权。"), 13., 400., p.dim)
                .w_full()
                .wrap(),
        )
    }
    fields.child(
        col()
            .w_full()
            .gap(6.)
            .child(label(s.tr("自定义提示词"), 13., 500., p.dim))
            .child(prompt),
    )
}
fn footer(s: &Center, p: &Style) -> El {
    let active = &s.entries[s.state.active].fields.name;
    let message = if s.saving.is_some() {
        s.tr("保存中…").into()
    } else if s.dirty() {
        s.tr(if s.draft.creating() {
            "保存后可单独启用"
        } else {
            "有未保存的更改"
        })
        .into()
    } else if let Some((msg, false)) = s.notice {
        format!("{}  ·  {} · {active}", s.tr(msg), s.tr("当前方案"))
    } else {
        format!("{} · {active}", s.tr("当前方案"))
    };
    let mut bar = row().w_full().h(CONTROL).gap(8.).center_y().child(
        label(&message, 13., 450., p.dim)
            .w(0.)
            .grow(1.)
            .truncate()
            .help(message),
    );
    if s.dirty() {
        bar = bar
            .child(button(p, "cancel-edit", s.tr("取消"), false, |s, tx| {
                s.leave(Next::Stay, tx)
            }))
            .child(button(p, "save", s.tr("保存"), true, |s, tx| {
                s.save(Next::Stay, tx)
            }));
    } else if s.state.active != s.browsing {
        bar = bar.child(button(
            p,
            "activate",
            s.tr("启用此方案"),
            true,
            |s, tx| s.activate(s.browsing, tx),
        ));
    }
    bar
}
pub(super) fn editor(s: &Center, p: &Style) -> El {
    let inset = if p.compact { 12. } else { 20. };
    let mut body = col()
        .w(0.)
        .grow(1.)
        .h_full()
        .px(p.inset)
        .py(inset)
        .gap(if p.compact { 8. } else { 13. })
        .child(header(s, p))
        .child(line(p))
        .child(scroll("profile-fields").child(form(s, p)))
        .child(line(p));
    if let Some((msg, true)) = s.notice {
        body = body.child(
            label(s.tr(msg), 13., 500., p.warning)
                .role("alert")
                .w_full()
                .wrap(),
        )
    }
    body.child(footer(s, p))
}
