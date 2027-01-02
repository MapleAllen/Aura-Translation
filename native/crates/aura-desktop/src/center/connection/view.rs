use super::*;

fn input(
    p: &Style,
    f: &Form,
    id: &'static str,
    name: &'static str,
    hint: &'static str,
    edit: fn(&mut Form) -> &mut TextEdit,
) -> El {
    let value = match id {
        "address" => &f.address,
        "api-key" => &f.key,
        "arguments" => &f.args,
        "variable" => &f.env,
        "proxy-url" => &f.url,
        _ => &f.model,
    };
    let field = text_input(value, font(14., 450.))
        .key(id)
        .label(name)
        .placeholder(hint, p.subtle)
        .w(0.)
        .grow(1.)
        .px(10.)
        .fill(p.field)
        .color(p.ink)
        .border(1., p.edge)
        .radius(RADIUS)
        .focus_ring(1.5, -1., p.accent)
        .caret_color(p.accent)
        .selection_color(p.selection)
        .on_edit(move |s: &mut Center| edit(s.connection.as_mut().unwrap()))
        .on_input_change(move |s: &mut Center, _| {
            let form = s.connection.as_mut().unwrap();
            if matches!(id, "address" | "arguments" | "variable") {
                form.change_target();
            }
            if id == "api-key" {
                form.remove = false;
            }
            form.sample = None;
            s.notice = None;
        });
    if id == "arguments" {
        field.min_h(60.).py(6.).wrap().return_inserts_newline(true)
    } else {
        field.single_line().align_y(Align::Center).h(CONTROL)
    }
}

pub(crate) fn body(s: &Center, f: &Form, p: &Style) -> El {
    let title = row()
        .w_full()
        .h(52.)
        .center_y()
        .gap(12.)
        .px(p.inset)
        .child(label(s.tr("翻译服务"), 17., 650., p.ink))
        .child(
            label(&s.service_entry().fields.name, 14., 450., p.dim)
                .w(0.)
                .grow(1.)
                .truncate(),
        )
        .child(button(
            p,
            "connection-back",
            s.tr("返回"),
            false,
            |s, tx| s.leave(Next::Stay, tx),
        ));
    let pending = f.pending.is_some();
    let form = fields(s, f, p);
    let form = if pending { form.inert() } else { form };
    col()
        .key("service-form")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(title)
        .child(line(p))
        .child(scroll("service-body").child(form))
        .child(footer(s, f, p))
}

fn fields(s: &Center, f: &Form, p: &Style) -> El {
    let field = |name, control| {
        row()
            .w_full()
            .center_y()
            .gap(10.)
            .child(
                label(s.tr(name), 14., 500., p.dim).w(if s.appearance.english {
                    158.
                } else {
                    105.
                }),
            )
            .child(control)
    };
    let address = if f.kind == 5 {
        "启动命令"
    } else {
        "服务地址"
    };
    let mut form = col()
        .w_full()
        .px(p.inset)
        .py(8.)
        .gap(if p.compact { 9. } else { 14. });
    if f.base.repair_key {
        form = form
            .child(label(PROVIDERS[f.kind], 14., 550., p.ink))
            .child(label(&f.base.address, 14., 450., p.ink).w_full().wrap());
    } else {
        form = form
            .child(field(
                "服务商",
                selector(s, p, Menu::Connection(List::Provider), PROVIDERS[f.kind]),
            ))
            .child(field(
                address,
                input(p, f, "address", s.tr(address), s.tr(address), |f| {
                    &mut f.address
                }),
            ));
    }
    if f.kind == 5 && !f.base.repair_key {
        form = form
            .child(field(
                "参数",
                input(
                    p,
                    f,
                    "arguments",
                    s.tr("参数"),
                    s.tr("每行一个参数"),
                    |f| &mut f.args,
                ),
            ))
            .child(field(
                "环境变量名",
                input(p, f, "variable", s.tr("环境变量名"), "API_KEY", |f| {
                    &mut f.env
                }),
            ));
    }
    if provider(f.kind).supports_key() {
        let same = f.base.repair_key || f.same_target();
        let placeholder = if f.remove {
            "保存时移除密钥"
        } else if same && !f.base.repair_key {
            "留空保留当前密钥"
        } else {
            "请输入新密钥"
        };
        let mut key = field(
            "API Key",
            input(p, f, "api-key", "API Key", s.tr(placeholder), |f| {
                &mut f.key
            }),
        );
        if same {
            key = key.child(button(
                p,
                "remove-key",
                s.tr(if f.remove { "取消" } else { "移除密钥" }),
                false,
                |s, _| {
                    let f = s.connection.as_mut().unwrap();
                    f.remove = !f.remove;
                    f.key = TextEdit::default().secure();
                    f.sample = None;
                    s.notice = None;
                },
            ));
        }
        form = form.child(key);
    }
    if f.base.repair_key {
        return form;
    }
    let model = if f.kind >= 4 {
        "翻译工具"
    } else {
        "模型 ID"
    };
    let mut model_row = field(
        model,
        input(p, f, "model", s.tr(model), s.tr(model), |f| &mut f.model),
    );
    if !f.models.is_empty() {
        model_row = model_row.child(selector(s, p, Menu::Connection(List::Model), s.tr("选择")));
    }
    form = form.child(model_row).child(line(p));
    if !f.inactive {
        form = form.child(field(
            "网络代理",
            selector(s, p, Menu::Connection(List::Proxy), s.tr(PROXIES[f.proxy])),
        ));
    }
    if !f.inactive && f.proxy == 2 {
        form = form
            .child(field(
                "代理地址",
                input(
                    p,
                    f,
                    "proxy-url",
                    s.tr("代理地址"),
                    "http://127.0.0.1:7890",
                    |f| &mut f.url,
                ),
            ))
            .child(
                label(
                    s.tr("请仅使用可信代理。地址保存在本机，不支持在地址中填写凭据。"),
                    13.,
                    400.,
                    p.dim,
                )
                .w_full()
                .wrap(),
            );
    }
    let choice = |list: List| {
        let items = f.options(s, list);
        let selected = f
            .selected(list)
            .map_or(s.tr("保留原值"), |index| items[index].as_str());
        field(
            list.label(),
            selector(s, p, Menu::Connection(list), selected),
        )
    };
    let mut advanced =
        col()
            .key("advanced")
            .w_full()
            .gap(10.)
            .child(label(s.tr("高级设置"), 14., 600., p.ink));
    if f.kind < 4 {
        advanced = advanced.child(choice(List::Stream));
    }
    advanced = advanced.child(choice(List::Timeout));
    if f.inactive {
        advanced = advanced.child(
            label(
                s.tr("此方案沿用全局代理。请在概览 → 翻译服务中修改代理。"),
                13.,
                400.,
                p.dim,
            )
            .w_full()
            .wrap(),
        );
    }
    form.child(advanced)
}

fn footer(s: &Center, f: &Form, p: &Style) -> El {
    let pending = f.pending.is_some();
    let (tip, bad) = s.notice.unwrap_or(if f.base.repair_key {
        (REPAIR, true)
    } else if f.migrates_key() {
        (MIGRATE, true)
    } else if f.base.storage == ApiKeyStorage::PlaintextFallback
        && f.same_target()
        && !f.remove
        && f.key.text.is_empty()
    {
        (
            "明文备用模式：留空将保留现有明文密钥，重新填写后将使用系统凭据库。",
            true,
        )
    } else {
        (
            if f.kind == 5 {
                "参数按明文保存，请勿填写密钥。"
            } else {
                "测试连接只检查模型列表，不发起翻译。"
            },
            false,
        )
    });
    let status = if pending {
        s.tr("正在获取…").to_string()
    } else if let Some(text) = &f.sample {
        format!("{} {}", s.tr(tip), text)
    } else {
        s.tr(tip).into()
    };
    let actions = row().w_full().gap(9.).center_y();
    let actions = if pending {
        actions.child(button(p, "cancel-check", s.tr("取消"), false, |s, _| {
            if let Some(f) = &mut s.connection {
                f.pending = None;
            }
            s.notice = None;
        }))
    } else {
        let actions = if f.base.repair_key {
            actions
        } else {
            actions
                .child(button(
                    p,
                    "discover",
                    s.tr(if f.kind >= 4 {
                        "初始化并发现工具"
                    } else {
                        "测试连接"
                    }),
                    false,
                    |s, tx| s.connection_action(Action::Discover, tx),
                ))
                .child(button(
                    p,
                    "try-sample",
                    s.tr("试译示例"),
                    false,
                    |s, tx| s.connection_action(Action::Sample, tx),
                ))
        };
        actions.child(gap()).child(button(
            p,
            "connection-save",
            s.tr("保存"),
            true,
            |s, tx| s.connection_action(Action::Save(Next::Stay), tx),
        ))
    };
    col()
        .w_full()
        .px(p.inset)
        .py(12.)
        .gap(10.)
        .child(
            label(&status, 13., 500., if bad { p.warning } else { p.dim })
                .w_full()
                .truncate()
                .help(status.clone())
                .role(if bad { "alert" } else { "status" }),
        )
        .child(actions)
}

pub(crate) fn confirm(s: &Center, p: &Style, action: Action) -> El {
    let f = s.connection.as_ref().unwrap();
    let name = s.tr(match action {
        Action::Save(_) => "确认更改",
        Action::Discover => "测试连接",
        Action::Sample => "试译示例",
    });
    let entry = s.service_entry();
    let mut lines = vec![
        entry.fields.name.clone(),
        format!("{} · {}", PROVIDERS[f.kind], f.address.text.trim()),
    ];
    let migration_only = matches!(action, Action::Save(_)) && f.migration_only();
    let repair = f.base.repair_key;
    if f.kind == 5 && !migration_only {
        if !repair {
            lines.push(s.tr("确认后允许启动此程序并传入以下参数。").into());
        }
        for (i, arg) in f.arguments().iter().enumerate() {
            lines.push(format!("{}: {arg:?}", i + 1));
        }
        if !f.env.text.is_empty() {
            lines.push(format!("{}: {}", s.tr("环境变量名"), f.env.text.trim()));
            if !repair {
                lines.push(
                    s.tr(if !f.key.text.is_empty() {
                        "将向此程序传递输入的 API Key。"
                    } else if f.remove || !f.same_target() {
                        "将读取指定的系统环境变量并传递给此程序。"
                    } else {
                        "使用保存的密钥，否则读取同名系统环境变量。"
                    })
                    .into(),
                );
            }
        }
    }
    if f.proxy == 2 && !repair {
        lines.push(format!("{}: {}", s.tr("代理地址"), f.url.text));
    }
    if f.remove && matches!(action, Action::Save(_)) {
        lines.push(s.tr("保存时移除密钥").into());
    }
    if matches!(action, Action::Save(_)) && f.migrates_key() {
        lines.push(s.tr(MIGRATE).into());
    }
    if !repair && !f.same_target() && f.kind != 2 {
        lines.push(s.tr("服务已更改，原密钥不会用于新地址。").into());
    }
    if f.inactive && entry.bound && !migration_only && !repair && matches!(action, Action::Save(_))
    {
        lines.push(
            s.tr("绑定此方案的应用将使用新服务，包括已允许的自动翻译。")
                .into(),
        );
    }
    lines.push(
        s.tr(match action {
            Action::Save(_) if repair => {
                "仅修复原服务的密钥，不会连接服务、启动程序或改变现有授权。"
            }
            Action::Save(_) if migration_only => "仅迁移密钥，不会连接服务或改变现有授权。",
            Action::Save(_) if f.inactive => "仅保存此方案的服务设置。当前方案和全局代理保持不变。",
            Action::Save(_) => "保存后，当前方案的翻译将使用此服务。代理设置对所有方案生效。",
            Action::Discover => "只查询模型或工具列表，不发送原文。",
            Action::Sample => "将发送固定示例 Hello, world!，可能产生费用。",
        })
        .into(),
    );
    let panel = col()
        .key("dialog")
        .role("dialog")
        .label(name)
        .modal_tx(true, Center::dismiss)
        .w(480.)
        .padding(22.)
        .gap(16.)
        .fill(p.popup)
        .radius(8.)
        .border(1., p.edge)
        .shadow(8., 24., p.shadow)
        .child(label(name, 17., 650., p.ink))
        .child(
            col()
                .w_full()
                .max_h(240.)
                .scroll(rune::ScrollSpec::default())
                .child(label(lines.join("\n"), 14., 450., p.dim).w_full().wrap()),
        )
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(gap())
                .child(button(p, "dismiss", s.tr("取消"), false, Center::dismiss))
                .child(button(p, "confirm", name, true, move |s, tx| {
                    if s.layer == Some(Layer::Dialog(Dialog::Connection(action))) {
                        s.connection_action(action, tx);
                    }
                })),
        );
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .fill(Color::srgba(0x090e155f))
        .center()
        .child(panel)
}
