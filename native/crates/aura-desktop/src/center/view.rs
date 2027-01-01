use super::{controls::*, icons::*, style::*, *};
use rune::{Current, Cx, El, HasPopup, Pixels, col, el, icon, row};

pub(crate) fn logo(size: f32) -> El {
    static LOGO: std::sync::OnceLock<Pixels> = std::sync::OnceLock::new();
    let mark = LOGO.get_or_init(|| {
        let (w, h, data) = rune::image::png_rgba_bytes(MARK).expect("bundled Aura mark");
        Pixels::from_rgba(w, h, data)
    });
    el().size(size, size).pixels(mark)
}

fn rail(s: &Center, p: &Style) -> El {
    let mut nav = col()
        .key("rail")
        .role("navigation")
        .label(s.tr("设置类别"))
        .w(RAIL)
        .h_full()
        .fill(p.rail)
        .child(
            el().size(RAIL, HEADER)
                .window_drag()
                .center()
                .child(logo(31.)),
        )
        .child(gap());
    for page in Page::ALL {
        if !s.has_page(page) {
            continue;
        }
        let symbol = match page {
            Page::Overview => &GRID,
            Page::Profiles => &LAYERS,
            Page::Apps => &APPS_ICON,
            Page::History => &HISTORY,
            Page::Settings => &SETTINGS,
        };
        let active = page == s.page;
        let color = if active { p.ink } else { p.subtle };
        let mut item = hit(p, page.id(), s.tr(page.label()), move |s, tx| {
            s.go(page, tx)
        })
        .size(RAIL, 56.)
        .radius(0.)
        .center()
        .checked(active)
        .help(s.tr(page.title()));
        if active {
            item = item
                .current(Current::Page)
                .fill(p.active)
                .child(el().absolute(0., 0.).size(3., 56.).fill(p.indicator));
        }
        nav = nav
            .child(
                item.child(
                    col()
                        .center()
                        .gap(4.)
                        .child(icon(symbol, 21.).color(color))
                        .child(label(
                            s.tr(page.label()),
                            12.,
                            if active { 650. } else { 450. },
                            color,
                        )),
                ),
            )
            .child(el().h(6.));
    }
    nav.child(gap()).child(
        el().w_full().h(HEADER).center().child(
            hit(p, "help", s.tr("键盘操作"), |s, tx| {
                s.dialog(Dialog::Help, tx)
            })
            .size(36., 36.)
            .center()
            .help(s.tr("键盘操作"))
            .child(icon(&HELP, 19.).color(p.dim)),
        ),
    )
}

fn title(s: &Center, p: &Style, trailing: f32) -> El {
    let separator = || el().w(1.).h(18.).fill(p.edge);
    let appearance = match s.appearance.theme {
        Theme::Dark => &MOON,
        Theme::Light => &SUN,
        Theme::System => &MONITOR,
    };
    let (language, language_hint) = if s.appearance.english {
        ("中文", "简体中文")
    } else {
        ("EN", "English")
    };
    row()
        .key("titlebar")
        .w_full()
        .h(HEADER)
        .pl(p.inset)
        .pr(trailing + 13.)
        .gap(12.)
        .fill(p.bar)
        .center_y()
        .window_drag()
        .child(label(s.tr(s.page.title()), 19., 650., p.ink))
        .child(separator())
        .child(label("Aura Translation", 14., 450., p.dim))
        .child(gap())
        .child(
            row()
                .center_y()
                .gap(2.)
                .child(
                    hit(p, "language", language, |s, tx| {
                        if s.managed {
                            s.change_setting(
                                preferences::Field::Language,
                                usize::from(!s.appearance.english),
                                tx,
                            );
                        } else {
                            s.appearance.english = !s.appearance.english;
                        }
                        tx.instant()
                    })
                    .help(language_hint)
                    .h(CONTROL)
                    .px(8.)
                    .gap(7.)
                    .child(icon(&GLOBE, 17.).color(p.dim))
                    .child(label(language, 13., 500., p.dim)),
                )
                .child(
                    hit(p, "theme", s.tr("主题"), |s, tx| {
                        s.open_menu(Menu::Theme, tx)
                    })
                    .help(s.tr("主题"))
                    .has_popup(HasPopup::Menu)
                    .expanded(s.layer == Some(Layer::Menu(Menu::Theme)))
                    .size(34., 34.)
                    .center()
                    .child(icon(appearance, 18.).color(p.dim)),
                ),
        )
        .child(separator())
}

fn footer(s: &Center, p: &Style) -> El {
    if s.persistent() {
        #[cfg(feature = "standalone")]
        let legacy = s.entries[s.state.active]
            .connection
            .as_ref()
            .is_some_and(connection::Config::legacy);
        #[cfg(not(feature = "standalone"))]
        let legacy = false;
        let note = if s.page == Page::Overview
            && let Some((msg, true)) = s.notice
        {
            (msg, true)
        } else if s.input_conflict {
            ("手动输入快捷键已被占用。", true)
        } else if s.conflict {
            ("快捷键冲突，请选择其他组合。", true)
        } else if s.host_error {
            ("请在 DeepSeek Harness 登录账号，并确认账号服务可用。", true)
        } else if legacy {
            ("检测到旧版明文密钥。请在概览 → 翻译服务中确认迁移。", true)
        } else if !s.managed {
            ("开发版 · 本机保存，未启动翻译或桌面监听。", false)
        } else if !s.listening {
            ("管理模式 · 未启动桌面监听，仅可使用本机服务。", false)
        } else if s.settings.host {
            ("账号和计费由 DeepSeek Harness 管理。", false)
        } else if s.local_session {
            ("本次运行仅允许本机翻译。", false)
        } else if s.has_update() {
            ("有新版本", false)
        } else if cfg!(feature = "standalone-package") {
            ("Aura Translation", false)
        } else {
            ("原生开发版", false)
        };
        return row()
            .w_full()
            .h(FOOTER)
            .px(p.inset)
            .gap(8.)
            .fill(p.bar)
            .center_y()
            .child(icon(&SHIELD, 15.).color(p.accent))
            .child(
                label(
                    s.tr(note.0),
                    12.,
                    450.,
                    if note.1 { p.warning } else { p.dim },
                )
                .role(if note.1 { "alert" } else { "status" })
                .w(0.)
                .grow(1.)
                .truncate(),
            )
            .child(label(
                match s.page {
                    Page::Apps | Page::History => "Ctrl+F",
                    Page::Profiles => "Ctrl+N  /  Ctrl+S",
                    _ => "Ctrl+1–5",
                },
                12.,
                450.,
                p.subtle,
            ));
    }
    row()
        .w_full()
        .h(FOOTER)
        .pl(p.inset)
        .pr(p.inset - 8.)
        .center_y()
        .gap(8.)
        .fill(p.bar)
        .child(icon(&SHIELD, 15.).color(p.accent))
        .child(label(s.tr("预览模式"), 12., 550., p.dim))
        .child(
            label(
                s.tr("仅使用示例数据，未连接账号或监听桌面。"),
                12.,
                400.,
                p.subtle,
            )
            .w(0.)
            .grow(1.)
            .single_line(),
        )
        .child(
            hit(p, "reset", s.tr("还原示例"), |s, tx| {
                s.dialog(Dialog::Reset, tx)
            })
            .px(8.)
            .h(28.)
            .gap(6.)
            .child(icon(&RESET, 14.).color(p.dim))
            .child(label(s.tr("还原示例"), 12., 500., p.dim)),
        )
}

pub(super) fn render(s: &Center, cx: &mut Cx<Center>) -> El {
    let dark = match s.appearance.theme {
        Theme::System => cx.system_dark(),
        Theme::Dark => true,
        Theme::Light => false,
    };
    let p = Style::new(dark, cx.window_size());
    cx.caption_color(p.ink);
    let body = match s.page {
        #[cfg(feature = "standalone")]
        Page::Overview | Page::Profiles if let Some(form) = &s.connection => {
            connection::body(s, form, &p)
        }
        Page::Overview => overview::body(s, &p),
        Page::Profiles => pages::profiles(s, &p),
        Page::Apps => apps::body(s, &p),
        Page::History => history::body(s, &p),
        Page::Settings if s.managed => preferences::body(s, &p),
        Page::Settings => pages::settings(s, &p),
    };
    let mut root = row()
        .key("center")
        .w_full()
        .h_full()
        .fill(p.canvas)
        .child(rail(s, &p));
    root = root.child(
        col()
            .w(0.)
            .grow(1.)
            .h_full()
            .child(title(s, &p, cx.chrome_insets().trailing))
            .child(body)
            .child(footer(s, &p)),
    );
    if s.saving.is_some() {
        return root.inert();
    }
    if let Some(layer) = s.layer {
        root = root.child(match layer {
            Layer::Menu(menu) => choices(s, &p, menu),
            Layer::Dialog(kind) => dialog(s, &p, kind),
        });
    }
    root
}
