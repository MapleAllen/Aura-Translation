use super::*;
use crate::overlay::theme::Palette;
use rune::{
    Color, Cursor, Cx, El, Icon, ScrollSpec, TextStyle, col, el, icon, row, text, text_input,
};

const UNDO: Icon = Icon {
    name: "undo",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="M8 5 3 10l5 5M3 10h11a7 7 0 0 1 7 7v2"/>"#,
};
const REDO: Icon = Icon {
    name: "redo",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="m16 5 5 5-5 5m5-5H10a7 7 0 0 0-7 7v2"/>"#,
};
const SWAP: Icon = Icon {
    name: "swap",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="M3 8h17l-4-4M21 16H4l4 4"/>"#,
};

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh((size * 1.55).round())
}
fn label(value: impl Into<String>, color: Color) -> El {
    text(value.into()).font(font(13., 500.)).color(color)
}
fn space() -> El {
    el().grow(1.)
}
fn rule(p: &Palette) -> El {
    el().w_full().h(1.).fill(p.border)
}
fn short(value: &str, limit: usize) -> String {
    let mut chars = value.trim().chars();
    let mut out = chars
        .by_ref()
        .take(limit)
        .collect::<String>()
        .replace(['\r', '\n', '\t'], " ");
    if chars.next().is_some() {
        out.push('…')
    }
    out
}
pub(super) fn lang(s: &Editor, code: &str) -> String {
    LANGUAGES
        .iter()
        .find(|(value, _)| *value == code)
        .map_or_else(|| short(code, 16), |(_, name)| s.tr(name).into())
}
fn button(
    p: &Palette,
    id: impl Into<String>,
    title: impl Into<String>,
    enabled: bool,
    action: impl Fn(&mut Editor, &mut Tx) + 'static,
) -> El {
    let title = title.into();
    let b = el()
        .key(id.into())
        .label(title.clone())
        .role("button")
        .disabled(!enabled)
        .focusable(enabled)
        .focus_ring(2., 1., p.accent)
        .center()
        .h(32.)
        .px(11.)
        .radius(8.)
        .child(label(title, if enabled { p.ink } else { p.dim }));
    if enabled {
        b.hit()
            .cursor(Cursor::Pointer)
            .hover(p.tint)
            .on_press(action)
    } else {
        b
    }
}
fn tool(
    p: &Palette,
    id: &'static str,
    title: &'static str,
    path: &'static Icon,
    enabled: bool,
    action: fn(&mut Editor, &mut Tx),
) -> El {
    let color = if enabled { p.ink } else { p.dim };
    let b = el()
        .key(id)
        .label(title)
        .help(title)
        .role("button")
        .disabled(!enabled)
        .focusable(enabled)
        .focus_ring(2., 1., p.accent)
        .center()
        .size(32., 32.)
        .radius(8.)
        .child(icon(path, 18.).color(color));
    if enabled {
        b.hit()
            .cursor(Cursor::Pointer)
            .hover(p.tint)
            .on_press(action)
    } else {
        b.opacity(0.55)
    }
}
fn primary(
    p: &Palette,
    id: &str,
    title: &str,
    enabled: bool,
    action: impl Fn(&mut Editor, &mut Tx) + 'static,
) -> El {
    let b = el()
        .key(id.to_owned())
        .label(title.to_owned())
        .role("button")
        .disabled(!enabled)
        .focusable(enabled)
        .focus_ring(2., 2., p.accent)
        .center()
        .h(38.)
        .px(19.)
        .radius(10.)
        .fill(if enabled {
            Color::srgb(0x2173dd)
        } else {
            p.tint
        })
        .child(
            text(title.to_owned())
                .color(if enabled { Color::WHITE } else { p.dim })
                .font(font(14., 600.)),
        );
    if enabled {
        b.hit()
            .cursor(Cursor::Pointer)
            .hover(Color::srgb(0x1c68cc))
            .on_press(action)
    } else {
        b
    }
}
fn header(s: &Editor, p: &Palette) -> El {
    let mut bar = row().w_full().h(42.).gap(6.).center_y();
    static MARK: std::sync::OnceLock<rune::Pixels> = std::sync::OnceLock::new();
    let logo = MARK.get_or_init(|| {
        let (w, h, data) =
            rune::image::png_rgba_bytes(include_bytes!("../../../../../static/aura-mark.png"))
                .expect("bundled mark");
        rune::Pixels::from_rgba(w, h, data)
    });
    bar = bar
        .child(el().size(28., 28.).pixels(logo))
        .child(text("Aura").font(font(20., 690.)).color(p.ink));
    if matches!(s.page, Page::Edit) {
        let dark = p.dark;
        bar = bar
            .child(space())
            .child(button(
                p,
                "history",
                s.tr("历史记录"),
                s.running.is_none(),
                |s, tx| s.history(HistoryAction::List, tx),
            ))
            .child(
                button(
                    p,
                    "pin",
                    s.tr(if s.pinned { "取消固定" } else { "固定" }),
                    true,
                    |s, _| s.pin(),
                )
                .fill(if s.pinned { p.tint } else { p.paper }),
            )
            .child(button(
                p,
                "theme",
                s.tr(if dark { "浅色" } else { "深色" }),
                true,
                move |s, _| {
                    let _ = s
                        .send
                        .send(Event::Menu(if dark { "light" } else { "dark" }.into()));
                },
            ))
    } else {
        bar = bar.child(space()).child(
            button(
                p,
                "back",
                s.tr("返回"),
                !matches!(s.page, Page::Saving(..)),
                Editor::back,
            )
            .fill(p.tint),
        )
    }
    bar
}

fn pane(p: &Palette) -> El {
    col()
        .w(0.)
        .grow(1.)
        .min_h(0.)
        .h_full()
        .radius(14.)
        .fill(p.paper)
        .border(1., p.border)
        .focus_within_ring(1.5, 0., p.accent)
        .px(15.)
        .py(12.)
        .gap(9.)
}
fn scroll(id: &str, bottom: bool) -> El {
    col()
        .key(id.to_owned())
        .w_full()
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec {
            stick_bottom: bottom,
        })
}
fn edit(s: &Editor, p: &Palette, compact: bool, height: f32) -> El {
    let busy = s.running.is_some();
    let count = s.input.text.chars().count();
    let body = font(17., 400.);
    let language = |id: &str, value: &str, which: Picker| {
        button(
            p,
            id,
            format!("{}   ▾", lang(s, value)),
            !busy,
            move |s, _| s.page = Page::Pick(which),
        )
        .label(format!(
            "{}: {}",
            s.tr(if which == Picker::From {
                "原文语言"
            } else {
                "目标语言"
            }),
            lang(s, value)
        ))
        .fill(p.tint)
    };
    let source_bar = row()
        .w_full()
        .center_y()
        .gap(5.)
        .child(label(s.tr("原文"), p.dim))
        .child(space())
        .child(language("from", &s.from, Picker::From));
    let input = text_input(&s.input, body)
        .key("source")
        .label(s.tr("原文"))
        .w_full()
        .min_h((height - 280.).max(90.))
        .wrap()
        .return_inserts_newline(true)
        .color(p.ink)
        .caret_color(p.accent)
        .placeholder(s.tr("输入或粘贴原文…"), p.dim)
        .on_edit(|s: &mut Editor| &mut s.input);
    let (undo, redo) = s.input.history_len();
    let source = pane(p)
        .child(source_bar)
        .child(rule(p))
        .child(scroll("source-scroll", false).child(col().w_full().min_h(90.).child(input)))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(3.)
                .child(label(
                    format!("{count}{}", s.tr(" 字符")),
                    if count > 32000 { p.error } else { p.dim },
                ))
                .child(space())
                .child(tool(p, "undo", s.tr("撤销"), &UNDO, undo > 0, |s, tx| {
                    if !s.composing() {
                        s.input.undo();
                        tx.focus("source", false)
                    }
                }))
                .child(tool(p, "redo", s.tr("重做"), &REDO, redo > 0, |s, tx| {
                    if !s.composing() {
                        s.input.redo();
                        tx.focus("source", false)
                    }
                }))
                .child(
                    button(p, "copy-source", s.tr("复制"), count > 0, |s, _| {
                        s.post(Command::Copy(s.epoch, s.input.text.clone()))
                    })
                    .label(s.tr("复制原文")),
                ),
        );
    let previous = s.answer.as_ref().is_some_and(|a| {
        a.draft.text != s.input.text
            || a.draft.source != s.from
            || a.draft.target != s.to
            || a.draft.profile != s.choice().route.active_profile_id
            || a.model != s.choice().route.model
    });
    let streamed = s.running.as_ref().filter(|r| !r.text.is_empty());
    let shown = streamed
        .map(|r| r.text.as_str())
        .or_else(|| s.answer.as_ref().map(|a| a.text.as_str()))
        .unwrap_or("");
    let stale = streamed.map_or(!shown.is_empty() && (previous || busy), |r| {
        r.draft.text != s.input.text
    });
    let result_bar = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(label(
            s.tr(if stale { "上次译文" } else { "译文" }),
            p.accent,
        ))
        .child(space())
        .child(tool(
            p,
            "swap",
            s.tr("交换语言"),
            &SWAP,
            !busy && s.from != "auto",
            |s, _| s.swap(),
        ))
        .child(language("to", &s.to, Picker::To));
    let out = if shown.is_empty() {
        text(s.tr(if busy {
            "正在翻译…"
        } else {
            "译文将显示在这里"
        }))
        .font(body)
        .color(p.dim)
    } else {
        text(shown.to_owned())
            .key("translated")
            .label(s.tr("译文内容"))
            .font(body)
            .color(p.ink)
            .selectable(true)
    };
    let meta = if let Some(r) = &s.running {
        r.retry.map_or_else(
            || s.tr("翻译中…").to_owned(),
            |n| format!("{} {n}", s.tr("正在重试翻译")),
        )
    } else if let Some(a) = &s.answer {
        let usage = a
            .usage
            .as_ref()
            .map(|u| format!(" · {} token", u.total_tokens))
            .unwrap_or_default();
        format!(
            "{} · {}{usage}",
            lang(s, &a.target),
            short(&a.model, if compact { 9 } else { 22 })
        )
    } else {
        String::new()
    };
    let result = pane(p)
        .child(result_bar)
        .child(rule(p))
        .child(
            scroll("result-scroll", busy)
                .label(s.tr("译文内容"))
                .focusable(true)
                .focus_ring(1., 1., p.accent)
                .child(col().w_full().child(out.w_full().wrap())),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.)
                .child(label(meta, p.dim).w(0.).grow(1.).single_line())
                .child(button(
                    p,
                    "copy-output",
                    s.tr("复制译文"),
                    !busy && !shown.is_empty(),
                    |s, _| {
                        if let Some(a) = &s.answer {
                            s.post(Command::Copy(s.epoch, a.text.clone()))
                        }
                    },
                )),
        );
    let panels = row()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .gap(12.)
        .child(source)
        .child(result);
    let mut tools = row()
        .center_y()
        .w_full()
        .gap(5.)
        .child(
            button(
                p,
                "profile",
                format!(
                    "{}  ▾",
                    short(&s.choice().name, if compact { 9 } else { 17 })
                ),
                !busy,
                |s, _| s.page = Page::Pick(Picker::Profile),
            )
            .label(s.tr("翻译方案"))
            .fill(p.paper),
        )
        .child(button(p, "new", s.tr("新翻译"), !busy, |s, tx| {
            s.request(Next::New, tx)
        }))
        .child(button(
            p,
            "save",
            s.tr("保存草稿"),
            count > 0 && !busy,
            |s, _| s.save(true, None),
        ));
    if matches!(s.seed.saved, Ok(Some(_))) {
        tools = tools.child(button(p, "draft", s.tr("草稿"), !busy, |s, _| {
            s.page = Page::Draft
        }));
    }
    tools = tools.child(space());
    if !compact {
        tools = tools.child(label("Ctrl + Enter", p.dim))
    }
    tools = tools.child(if busy {
        primary(p, "cancel", s.tr("取消翻译"), true, |s, _| s.cancel())
    } else {
        primary(
            p,
            "send",
            s.tr(if s.answer.is_some() && !previous {
                "重新翻译"
            } else {
                "翻译"
            }),
            s.can_send(),
            |s, _| s.submit(None),
        )
    });
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .gap(12.)
        .child(panels)
        .child(tools)
}

fn picker(s: &Editor, p: &Palette, kind: Picker) -> El {
    let mut list = scroll("options", false).gap(4.);
    let (title, field) = match kind {
        Picker::From => ("原文语言", &s.from),
        Picker::To => ("目标语言", &s.to),
        Picker::Profile => ("翻译方案", &s.from),
    };
    if kind == Picker::Profile {
        for (i, c) in s.seed.choices.iter().enumerate() {
            let title = format!(
                "{}  ·  {}  ·  {}",
                short(&c.name, 22),
                c.route.provider.as_str(),
                short(&c.route.model, 32)
            );
            list = list.child(
                button(p, format!("profile-{i}"), title, true, move |s, tx| {
                    s.select(kind, i);
                    tx.focus("source", false)
                })
                .w_full()
                .h(44.)
                .fill(if s.profile == i { p.tint } else { p.paper }),
            );
        }
    } else {
        for (i, (code, name)) in LANGUAGES.iter().enumerate() {
            if i == 0 && kind == Picker::To {
                continue;
            }
            list = list.child(
                button(p, format!("lang-{i}"), s.tr(name), true, move |s, tx| {
                    s.select(kind, i);
                    tx.focus("source", false)
                })
                .w_full()
                .h(38.)
                .fill(if *code == field { p.tint } else { p.paper }),
            );
        }
    }
    sheet(p, s.tr(title)).child(list)
}
fn sheet(p: &Palette, title: &str) -> El {
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .fill(p.paper)
        .radius(14.)
        .px(20.)
        .py(16.)
        .gap(12.)
        .child(text(title.to_owned()).font(font(18., 650.)).color(p.ink))
}
fn searchable(s: &Editor, e: &Entry, term: &str) -> bool {
    if s.status_filter
        .as_ref()
        .is_some_and(|status| &e.status != status)
        || s.pair_filter
            .as_ref()
            .is_some_and(|(from, to)| *from != e.source_lang || *to != e.target_lang)
    {
        return false;
    }
    term.is_empty()
        || [
            &e.source_text,
            &e.translated_text,
            &e.source_lang,
            &e.target_lang,
            &e.model,
        ]
        .iter()
        .any(|v| v.to_lowercase().contains(term))
        || s.seed.choices.iter().any(|p| {
            Some(&p.route.active_profile_id) == e.profile_id.as_ref()
                && p.name.to_lowercase().contains(term)
        })
        || [lang(s, &e.source_lang), lang(s, &e.target_lang)]
            .iter()
            .any(|v| v.to_lowercase().contains(term))
}
fn history(s: &Editor, p: &Palette) -> El {
    use aura_runtime::history::TranslationHistoryStatus::{Error, Success};
    let term = s.query.text.trim().to_lowercase();
    let search = text_input(&s.query, font(15., 400.))
        .key("search")
        .label(s.tr("搜索原文、译文或方案"))
        .placeholder(s.tr("搜索原文、译文或方案"), p.dim)
        .color(p.ink)
        .caret_color(p.accent)
        .w_full()
        .single_line()
        .on_edit(|s: &mut Editor| &mut s.query);
    let top = row()
        .center_y()
        .w_full()
        .gap(8.)
        .child(
            el().w(0.)
                .grow(1.)
                .px(10.)
                .h(40.)
                .center_y()
                .border(1., p.border)
                .radius(9.)
                .focus_within_ring(1., 0., p.accent)
                .child(search),
        )
        .child(
            button(
                p,
                "filter-state",
                s.tr(match s.status_filter {
                    None => "全部状态",
                    Some(Success) => "成功",
                    Some(Error) => "失败",
                }),
                true,
                |s, _| {
                    s.status_filter = match s.status_filter {
                        None => Some(Success),
                        Some(Success) => Some(Error),
                        Some(Error) => None,
                    }
                },
            )
            .w(if s.prefs.english { 108. } else { 86. })
            .fill(p.tint),
        )
        .child(
            button(
                p,
                "filter-pair",
                s.pair_filter.as_ref().map_or_else(
                    || s.tr("全部语言对").to_owned(),
                    |(from, to)| format!("{} → {}", lang(s, from), lang(s, to)),
                ),
                true,
                |s, _| s.next_pair(),
            )
            .w(if s.prefs.english { 205. } else { 163. })
            .fill(p.tint),
        )
        .child(button(
            p,
            "clear-history",
            s.tr("清空历史"),
            !s.history.is_empty() && !s.loading,
            |s, _| s.page = Page::Clear,
        ));
    let mut list = scroll("entries", false).gap(5.);
    let mut n = 0;
    for entry in s.history.iter().filter(|e| searchable(s, e, &term)) {
        let e = entry.clone();
        let from = short(&e.source_text, 62);
        let to = if e.status == Error {
            s.tr("翻译失败").to_owned()
        } else {
            short(&e.translated_text, 65)
        };
        let detail = format!(
            "{} → {}   ·   {}",
            lang(s, &e.source_lang),
            lang(s, &e.target_lang),
            short(&e.model, 20)
        );
        list = list.child(
            row()
                .key(format!("entry-{n}"))
                .role("button")
                .label(format!("{from}, {detail}"))
                .focusable(true)
                .focus_ring(2., 0., p.accent)
                .hit()
                .cursor(Cursor::Pointer)
                .hover(p.tint)
                .radius(8.)
                .center_y()
                .px(10.)
                .gap(10.)
                .w_full()
                .h(69.)
                .child(
                    col()
                        .w(0.)
                        .grow(1.)
                        .gap(3.)
                        .child(
                            text(from)
                                .font(font(15., 560.))
                                .color(p.ink)
                                .single_line()
                                .w_full(),
                        )
                        .child(label(to, p.dim).single_line().w_full()),
                )
                .child(label(detail, p.accent).single_line().w(190.))
                .on_press(move |s: &mut Editor| s.page = Page::Details(e.clone())),
        );
        n += 1;
    }
    if n == 0 {
        list = list.child(label(
            s.tr(if s.loading {
                "加载中…"
            } else if s.history.is_empty() {
                "暂无翻译历史"
            } else {
                "没有符合当前筛选条件的历史记录。"
            }),
            p.dim,
        ))
    }
    sheet(p, &format!("{}   {n}", s.tr("历史记录")))
        .child(top)
        .child(list)
}
fn details(s: &Editor, p: &Palette, e: &Arc<Entry>) -> El {
    let mut buttons = row().w_full().center_y().gap(4.);
    let item = e.clone();
    buttons = buttons.child(button(p, "delete", s.tr("删除"), true, move |s, _| {
        s.page = Page::Delete(item.clone())
    }));
    let item = e.clone();
    buttons = buttons.child(button(p, "load", s.tr("载入"), true, move |s, tx| {
        s.request(Next::Load(item.clone()), tx)
    }));
    let item = e.clone();
    buttons = buttons
        .child(button(
            p,
            "copy-history",
            s.tr("复制译文"),
            !item.translated_text.is_empty(),
            move |s, _| s.post(Command::Copy(s.epoch, item.translated_text.clone())),
        ))
        .child(space());
    for original in [true, false] {
        let item = e.clone();
        buttons = buttons.child(
            button(
                p,
                if original { "original" } else { "current" },
                s.tr(if original {
                    "原方案重译"
                } else {
                    "当前方案重译"
                }),
                true,
                move |s, _| {
                    s.page = Page::Replay(Replay {
                        entry: item.clone(),
                        original,
                    })
                },
            )
            .fill(p.tint),
        );
    }
    let info = format!(
        "{} → {}    ·    {}    ·    {}{}",
        lang(s, &e.source_lang),
        lang(s, &e.target_lang),
        e.provider.as_str(),
        short(&e.model, 24),
        e.usage
            .as_ref()
            .map(|u| format!("    ·    {} token", u.total_tokens))
            .unwrap_or_default()
    );
    let mut content = scroll("detail-scroll", false).gap(10.);
    for (title, body) in [("原文", &e.source_text), ("译文", &e.translated_text)] {
        content = content.child(label(s.tr(title), p.accent)).child(
            text(body.clone())
                .selectable(true)
                .w_full()
                .wrap()
                .font(font(16., 400.))
                .color(p.ink),
        );
    }
    sheet(p, &info).child(content).child(rule(p)).child(buttons)
}

pub(super) fn confirm(s: &Editor, p: &Palette) -> El {
    let mut actions = row()
        .gap(6.)
        .center_y()
        .w_full()
        .child(space())
        .child(button(p, "cancel-dialog", s.tr("取消"), true, Editor::back));
    let (title, body) = match &s.page {
        Page::Unsaved(next) => {
            let n = next.clone();
            actions = actions.child(button(
                p,
                "discard",
                s.tr("放弃更改"),
                true,
                move |s, tx| {
                    s.input = TextEdit::new(&s.baseline);
                    s.proceed(n.clone(), tx)
                },
            ));
            if s.seed.allow_save || !matches!(next, Next::Quit) {
                let n = next.clone();
                actions = actions.child(primary(
                    p,
                    "save-and-continue",
                    s.tr("保存草稿"),
                    !s.input.text.is_empty(),
                    move |s, _| s.save(true, Some(n.clone())),
                ));
            }
            (
                "放弃未提交的草稿？",
                if s.seed.allow_save {
                    s.tr("保存后可在下次启动时恢复。")
                } else {
                    s.tr("草稿仅保留到退出")
                }
                .to_owned(),
            )
        }
        Page::Draft => {
            actions = actions
                .child(button(
                    p,
                    "remove-draft",
                    s.tr("删除草稿"),
                    true,
                    |s, _| s.save(false, None),
                ))
                .child(primary(
                    p,
                    "restore-draft",
                    s.tr("还原"),
                    true,
                    |s, tx| {
                        if let Ok(Some(d)) = s.seed.saved.clone() {
                            s.request(Next::Restore(d), tx)
                        }
                    },
                ));
            (
                "草稿",
                s.seed
                    .saved
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|d| short(&d.text, 160))
                    .unwrap_or_default(),
            )
        }
        Page::Saving(..) => return sheet(p, s.tr("正在保存…")),
        Page::Delete(e) => {
            let id = e.id.clone();
            actions = actions.child(primary(
                p,
                "confirm-delete",
                s.tr("删除"),
                true,
                move |s, tx| s.history(HistoryAction::Delete(id.clone()), tx),
            ));
            ("删除这条记录？", short(&e.source_text, 110))
        }
        Page::Clear => {
            actions = actions.child(primary(
                p,
                "confirm-clear",
                s.tr("清空历史"),
                true,
                |s, tx| s.history(HistoryAction::Clear, tx),
            ));
            ("清空历史", s.tr("此操作无法撤销。").into())
        }
        Page::Replay(r) => {
            let current = &s.choice().route;
            let replay = r.clone();
            let route = if r.original {
                r.entry.api_base_url.as_str()
            } else {
                current.api_base_url.as_str()
            };
            let mut body = format!(
                "{} {} · {}\n{} {} · {}\n\n{}",
                s.tr("原方案 ·"),
                r.entry.api_base_url,
                r.entry.model,
                s.tr("当前方案 ·"),
                current.api_base_url,
                current.model,
                short(&r.entry.source_text, 96)
            );
            if route.starts_with("stdio:") {
                body.push_str(&format!(
                    "\n{}",
                    s.tr("同一命令可运行不同脚本，请确认所选方案的启动参数。")
                ))
            }
            if s.dirty() {
                body.push_str(&format!("\n{}", s.tr("将替换未提交的草稿。")))
            }
            actions = actions.child(primary(
                p,
                "confirm-replay",
                &format!(
                    "{}{}",
                    s.tr("确认发送到"),
                    s.tr(if r.original {
                        "原方案"
                    } else {
                        "当前方案"
                    })
                ),
                !route.is_empty(),
                move |s, tx| s.request(Next::Replay(replay.clone()), tx),
            ));
            ("确认重译目的地", body)
        }
        _ => unreachable!(),
    };
    sheet(p, s.tr(title))
        .role("dialog")
        .label(s.tr(title))
        .child(
            scroll("dialog-text", false).child(
                text(body)
                    .font(font(15., 400.))
                    .color(p.dim)
                    .w_full()
                    .wrap(),
            ),
        )
        .child(actions)
}

pub(super) fn render(s: &Editor, cx: &mut Cx<Editor>) -> El {
    if crate::workload::active() {
        crate::workload::mark(
            if cx.renderer_kind() == rune::RendererKind::Cpu && cx.gpu_adapter_info().is_none() {
                "cpu_view"
            } else {
                "error"
            },
            s.epoch,
        );
    }
    let p = Palette::new(s.prefs.is_dark(cx.system_dark()));
    let compact = cx.window_size().0 < 830.;
    let body = match &s.page {
        Page::Edit => edit(s, &p, compact, cx.window_size().1),
        Page::Pick(kind) => picker(s, &p, *kind),
        Page::History => history(s, &p),
        Page::Details(e) => details(s, &p, e),
        _ => confirm(s, &p),
    };
    let line = if let Some((msg, _)) = s.feedback {
        s.tr(msg).to_owned()
    } else if !s.status.is_empty() {
        crate::i18n::system_message(s.prefs.language(), &s.status)
    } else if s.from == s.to {
        s.tr("源语言和目标语言必须不同。").into()
    } else if s.dirty() {
        s.tr("草稿已修改").into()
    } else if !s.seed.records {
        s.tr("不记录历史").into()
    } else if !s.seed.allow_save {
        s.tr("仅本次会话").into()
    } else {
        String::new()
    };
    let bottom = row()
        .w_full()
        .center_y()
        .h(22.)
        .gap(10.)
        .child(
            label(
                line,
                if s.error || s.from == s.to {
                    p.error
                } else {
                    p.dim
                },
            )
            .w(0.)
            .grow(1.)
            .single_line(),
        )
        .child(label(
            format!(
                "{}  ·  {}",
                s.choice().route.provider.as_str(),
                short(&s.choice().route.model, 26)
            ),
            p.dim,
        ));
    col()
        .w_full()
        .h_full()
        .px(18.)
        .py(13.)
        .gap(10.)
        .fill(Color::srgb(if p.dark { 0x2b323b } else { 0xf3f5f7 }))
        .child(header(s, &p))
        .child(body)
        .child(bottom)
}
