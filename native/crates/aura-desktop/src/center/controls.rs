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
        .description(s.menu_name(menu))
        .expanded(open)
        .has_popup(HasPopup::Menu)
        .h(CONTROL)
        .px(10.)
        .gap(10.)
        .fill(if open { p.active } else { p.field })
        .border(1., if open { p.accent } else { p.edge })
        .child(label(value, 14., 500., p.ink).max_w(230.).truncate())
        .child(gap())
        .child(icon(&DOWN, 15.).color(p.dim))
}
pub(super) fn choices(s: &Center, p: &Style, menu: Menu) -> El {
    let trigger_names;
    let options;
    let names: Vec<&str> = match menu {
        #[cfg(feature = "standalone")]
        Menu::Connection(list) => {
            options = s.connection.as_ref().unwrap().options(s, list);
            options.iter().map(String::as_str).collect()
        }
        Menu::Theme => Theme::ALL.map(|v| s.tr(v.label())).to_vec(),
        Menu::Pause => PAUSES.map(|v| s.tr(v)).to_vec(),
        Menu::Selection => {
            trigger_names = s.trigger_names();
            vec![
                s.tr(TRIGGERS[0]),
                &trigger_names[2],
                s.tr(TRIGGERS[2]),
                s.tr(TRIGGERS[3]),
            ]
        }
        Menu::Shortcut => {
            let mut choices = KEYS.map(|v| s.tr(v)).to_vec();
            if s.managed {
                choices.push(s.tr("自定义快捷键…"));
            }
            choices
        }
        Menu::Profile => s.entries.iter().map(|v| v.fields.name.as_str()).collect(),
        Menu::Filter => apps::FILTERS.map(|label| s.tr(label)).to_vec(),
        Menu::RecordStatus => history::STATUS.map(|v| s.tr(v)).to_vec(),
        Menu::Setting(_) | Menu::LanguagePair => {
            options = if let Menu::Setting(f) = menu {
                f.options(s)
            } else {
                s.history_pairs()
            };
            options.iter().map(String::as_str).collect()
        }
        Menu::Trigger(i) => {
            trigger_names = s.app_trigger_names(i);
            trigger_names.iter().map(String::as_str).collect()
        }
        Menu::Binding(_) => std::iter::once(s.tr("跟随当前方案"))
            .chain(s.entries.iter().map(|e| e.fields.name.as_str()))
            .collect(),
        Menu::From | Menu::To => s
            .language_options(menu)
            .iter()
            .map(|(_, name)| s.tr(name))
            .collect(),
    };
    let mut list = col()
        .key("choices")
        .role("menu")
        .label(s.menu_name(menu))
        .anchored(menu.anchor(), Side::Bottom, Align::End, 5.)
        .w(match menu {
            Menu::Profile | Menu::Binding(_) => 328.,
            Menu::Selection | Menu::Trigger(_) | Menu::Setting(_) | Menu::LanguagePair => 238.,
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
    if names.len() > 5 {
        list = list.max_h(196.).scroll(ScrollSpec::default());
    }
    let selected = s.selected(menu);
    for (index, key) in names.into_iter().enumerate() {
        let current = selected == Some(index);
        let mut item = hit(p, format!("choice-{index}"), key, move |s, tx| {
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
        item = item.child(
            label(key, 14., 500., if current { p.active_ink } else { p.ink })
                .w(0.)
                .grow(1.)
                .truncate(),
        );
        let profile = match menu {
            Menu::Profile => Some(index),
            Menu::Binding(_) => index.checked_sub(1),
            _ => None,
        };
        if let Some(i) = profile {
            let entry = &s.entries[i];
            let direction = if entry.blocked {
                s.tr("仅本机策略已阻止").into()
            } else {
                s.pair(&entry.fields)
            };
            item = item
                .label(format!("{key} {direction}"))
                .help(key)
                .child(label(
                    direction,
                    12.,
                    400.,
                    if entry.blocked { p.warning } else { p.dim },
                ));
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
    use preferences::Field;
    let (title, detail, confirm) = match dialog {
        #[cfg(feature = "standalone-package")]
        Dialog::Install => (
            "退出并安装",
            "签名已验证。继续将退出 Aura，安装更新并重新启动。",
            Some("退出并安装"),
        ),
        Dialog::Record(f) => (
            f.label(),
            if f == Field::Shortcut {
                f.explanation(0)
            } else {
                "按下组合键可打开手动输入窗口。"
            },
            Some("保存"),
        ),
        #[cfg(feature = "standalone")]
        Dialog::Connection(action) => return connection::confirm(s, p, action),
        #[cfg(feature = "standalone")]
        Dialog::Unsaved(_) if s.connection.is_some() => {
            ("有未保存的更改", "要先保存翻译服务的修改吗？", Some("保存"))
        }
        Dialog::Clipboard => (
            "启用复制后翻译",
            "正式启用后，Aura 会自动读取允许应用中的复制内容并交给对应方案翻译。此次预览仅模拟开关。",
            Some("确认启用"),
        ),
        Dialog::Help if s.managed => (
            "键盘操作",
            "Ctrl + 1–5　切换页面\nCtrl + F　搜索应用或历史\nCtrl + N　新建方案\nCtrl + S　保存方案\nEsc　关闭菜单或对话框",
            None,
        ),
        Dialog::Help if s.persistent() => (
            "键盘操作",
            "Ctrl + 2　翻译方案\nCtrl + 3　应用管理\nCtrl + F　搜索应用\nCtrl + N　新建方案\nCtrl + S　保存方案\nTab / Shift + Tab　移动焦点\nEsc　关闭菜单或对话框",
            None,
        ),
        Dialog::Help => (
            "键盘操作",
            "Ctrl + 1–5　切换页面\nCtrl + F　搜索应用\nCtrl + N　新建方案\nCtrl + S　保存方案\nTab / Shift + Tab　移动焦点\n↑ / ↓　选择菜单项\nEnter　确认选择\nEsc　关闭菜单或对话框",
            None,
        ),
        Dialog::Reset => (
            "还原示例设置？",
            "当前预览中的方案、未保存的修改、触发方式和应用权限将重置。保留界面语言和主题。",
            Some("还原示例"),
        ),
        Dialog::Sample => ("浮窗预览", "", None),
        Dialog::Setting(Field::Account, 1) => (
            "允许使用 Harness 账号翻译？",
            Field::Account.explanation(1),
            Some("允许账号翻译"),
        ),
        Dialog::Setting(Field::Clipboard, 1) => (
            "启用复制后翻译",
            Field::Clipboard.explanation(1),
            Some("确认启用"),
        ),
        Dialog::Setting(Field::Local, 0) => (
            "允许联网翻译？",
            Field::Local.explanation(0),
            Some("允许联网"),
        ),
        Dialog::Setting(Field::Guard, 0) => (
            "关闭敏感内容拦截？",
            Field::Guard.explanation(0),
            Some("停用"),
        ),
        Dialog::Setting(f, i) => (f.label(), f.explanation(i), Some("确认更改")),
        Dialog::Reroute(_) => (
            "翻译服务已更改",
            "将使用当前方案发送这条记录的原文。",
            Some("重新翻译"),
        ),
        Dialog::History(archive::Action::Delete(_)) => {
            ("删除这条记录？", "删除后无法撤销。", Some("确认删除"))
        }
        Dialog::History(archive::Action::Clear) => (
            "清空历史",
            "将永久删除全部历史，包括搜索结果以外和已隐藏的记录。",
            Some("确认清空全部"),
        ),
        Dialog::History(archive::Action::Repair) => (
            "修复历史记录",
            "将备份损坏的历史文件并重建空列表。备份可能包含私人文本，请妥善保管。",
            Some("修复历史记录"),
        ),
        Dialog::History(_) => unreachable!("only destructive history actions require confirmation"),
        Dialog::Rule(edit) => (
            "保存应用规则？",
            match edit {
                rules::Edit::Default(_) => {
                    "更改所有跟随默认权限的应用，包括以后识别的应用。已单独设置的权限保持不变。"
                }
                rules::Edit::Reset(_) => "移除此应用的权限、划词方式和方案覆盖，恢复默认设置。",
                rules::Edit::Profile(..) => {
                    "该应用的自动翻译将使用所选方案和服务。当前方案不会切换。"
                }
                rules::Edit::Permission(..) => {
                    "此权限控制来自该应用的翻译。不会开启全局划词或复制监听。"
                }
                rules::Edit::Trigger(..) => Field::Selection.explanation(0),
            },
            Some("保存"),
        ),
        Dialog::Unsaved(Next::Close) if !s.persistent() => (
            "有未保存的更改",
            "关闭后，所有示例和未保存的修改都会丢弃。",
            Some("放弃并关闭"),
        ),
        Dialog::Unsaved(_) => ("有未保存的更改", "要先保存对方案的修改吗？", Some("保存")),
        Dialog::Activate => (
            "启用此方案？",
            "接下来的翻译将使用此方案及其服务。请先核对服务和语言方向。",
            Some("启用"),
        ),
        Dialog::Delete => (
            "删除此方案？",
            if s.persistent() && !s.settings.host {
                "同时移除此方案保存的系统凭据。"
            } else {
                "删除后无法撤销。"
            },
            Some("确认删除"),
        ),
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
        let profile = &s.entries[s.state.active].fields;
        let result = match profile.to.as_str() {
            "Chinese" if profile.from == "Japanese" => PROFILES[2].result,
            "Chinese" => PROFILES[0].result,
            "English" => PROFILES[1].result,
            "Japanese" => "変更を保存した後、アプリを再起動してください。",
            "Korean" => "변경 사항을 저장한 후 앱을 다시 시작하세요.",
            "French" => "Enregistrez les modifications, puis redémarrez l’application.",
            "German" => "Speichern Sie die Änderungen und starten Sie die App neu.",
            "Spanish" => "Guarda los cambios y reinicia la aplicación.",
            "Russian" => "Сохраните изменения и перезапустите приложение.",
            "Arabic" => "احفظ التغييرات ثم أعد تشغيل التطبيق.",
            "Portuguese" => "Salve as alterações e reinicie o aplicativo.",
            _ => s.tr("浮窗预览"),
        };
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
                label(result, 17., 450., p.ink)
                    .font(rune::TextStyle::new(17., 450.).lh(28.))
                    .w_full()
                    .wrap()
                    .selection_color(p.selection)
                    .selectable(true),
            )
    } else {
        box_ = box_.child(label(s.tr(title), 17., 650., p.ink));
        #[cfg(feature = "standalone-package")]
        if dialog == Dialog::Install
            && let Some(v) = s.update.version()
        {
            box_ = box_.child(label(format!("Aura Translation v{v}"), 15., 550., p.accent));
        }
        if let Dialog::Record(_) = dialog {
            box_ = box_
                .child(
                    label(
                        s.recorded.as_deref().unwrap_or(s.tr("按下组合键…")),
                        18.,
                        600.,
                        p.accent,
                    )
                    .role("status"),
                )
                .child(
                    label(
                        s.tr("使用 Ctrl 或 Alt 加字母、数字或功能键，可同时按 Shift。"),
                        13.,
                        450.,
                        p.dim,
                    )
                    .w_full()
                    .wrap(),
                );
        }
        if let Dialog::Rule(edit) = dialog {
            box_ = box_.child(apps::confirmation(s, p, edit));
        }
        if let Dialog::Setting(f, i) = dialog
            && !matches!(
                f,
                Field::Account | Field::Clipboard | Field::Local | Field::Guard
            )
        {
            box_ = box_.child(label(&f.options(s)[i], 15., 550., p.accent).w_full().wrap());
        }
        if let Dialog::Reroute(_) = dialog {
            let active = &s.entries[s.state.active];
            box_ = box_.child(
                label(
                    format!("{} · {}", active.fields.name, active.service),
                    15.,
                    550.,
                    p.accent,
                )
                .w_full()
                .wrap(),
            );
        }
        if let Dialog::History(archive::Action::Delete(i)) = dialog {
            box_ = box_.child(
                label(&s.recent.view.records[i].source, 14., 500., p.ink)
                    .w_full()
                    .truncate(),
            );
        }
        if matches!(dialog, Dialog::Delete | Dialog::Activate) {
            let entry = &s.entries[s.browsing];
            box_ = box_.child(label(&entry.fields.name, 15., 500., p.ink).w_full().wrap());
            if dialog == Dialog::Activate {
                box_ = box_.child(
                    label(
                        format!("{}   ·   {}", s.pair(&entry.fields), entry.service),
                        14.,
                        450.,
                        p.dim,
                    )
                    .w_full()
                    .truncate(),
                );
            }
        }
        box_ = box_.child(label(s.tr(detail), 14., 400., p.dim).w_full().wrap())
    }
    let mut bar = row().w_full().center_y().gap(8.);
    if dialog == Dialog::Sample {
        bar = bar.child(
            label(
                format!(
                    "{}  ·  {}",
                    s.pair(&s.entries[s.state.active].fields),
                    s.entries[s.state.active].fields.name
                ),
                13.,
                450.,
                p.dim,
            )
            .truncate(),
        )
    }
    if let Dialog::Unsaved(next) = dialog
        && (next != Next::Close || s.persistent())
    {
        bar = bar.child(button(
            p,
            "discard",
            s.tr("放弃更改"),
            false,
            move |s, tx| s.discard(next, tx),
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
    if let Some(key) = confirm
        && (!matches!(dialog, Dialog::Record(_)) || s.recorded.is_some())
    {
        bar = bar.child(button(p, "confirm", s.tr(key), true, move |s, tx| {
            if s.layer != Some(Layer::Dialog(dialog)) {
                return;
            }
            match dialog {
                #[cfg(feature = "standalone-package")]
                Dialog::Install => return s.approve_install(),
                Dialog::Record(f) => return s.commit_recorded(f, tx),
                Dialog::Clipboard => s.state.clipboard = true,
                Dialog::Reset => {
                    s.reset_examples(tx);
                    tx.focus("reset", false);
                    return;
                }
                Dialog::Delete | Dialog::Activate => return s.confirm_profile(dialog, tx),
                Dialog::Rule(edit) => return s.apply_rule(edit, tx),
                Dialog::History(action) => return s.history_action(action, tx),
                Dialog::Reroute(i) => return s.retranslate(i, tx),
                Dialog::Setting(f, i) => return s.commit_setting(f, i, tx),
                Dialog::Unsaved(Next::Close) if !s.persistent() => {
                    return s.discard(Next::Close, tx);
                }
                Dialog::Unsaved(next) => return s.save(next, tx),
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
