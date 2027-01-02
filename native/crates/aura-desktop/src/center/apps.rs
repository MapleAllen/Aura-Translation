//! Rules are applied individually. The persistent window confirms the exact
//! change before sending it to the owner of the application catalog.
use super::{
    controls::*,
    icons::*,
    rules::{Edit, Request},
    style::*,
    *,
};
use rune::{El, FileDialogOptions, col, el, icon, row};

pub(super) const FILTERS: [&str; 4] = ["全部", "已允许", "已禁止", "自定义规则"];

impl Center {
    pub(super) fn trigger_names(&self) -> [String; 5] {
        let modifier = self.state.rules.modifier.as_str();
        let modified = if matches!(modifier, "Ctrl" | "Shift" | "Alt") {
            self.tr("按住 {0} 划词").replace("{0}", modifier)
        } else {
            self.tr("按住指定键划词").to_owned()
        };
        [
            self.tr("跟随全局").into(),
            self.tr("点击图标翻译").into(),
            modified,
            self.tr("选中即译").into(),
            self.tr("不划词").into(),
        ]
    }
    pub(super) fn app_trigger_names(&self, i: usize) -> [String; 5] {
        let mut names = self.trigger_names();
        if self.state.rules.items[i]
            .inherited_after(Edit::Trigger(i, 0))
            .is_some()
        {
            names[0] = self.tr("跟随应用组").into();
        }
        names
    }
    pub(super) fn edit_rule(&mut self, edit: Edit, tx: &mut Tx) {
        if self.page != Page::Apps
            || self.layer.is_some()
            || self.composing()
            || self.saving.is_some()
        {
            return;
        }
        match edit {
            Edit::Trigger(i, n) if self.selected(Menu::Trigger(i)) == Some(n) => return,
            Edit::Profile(i, n)
                if self.selected(Menu::Binding(i)) == Some(n.map_or(0, |v| v + 1)) =>
            {
                return;
            }
            Edit::Profile(_, Some(n)) if self.entries[n].blocked => {
                self.notice = Some(("仅本机策略已阻止", true));
                return;
            }
            _ => {}
        }
        if self.confirm_rule(edit) {
            self.dialog(Dialog::Rule(edit), tx)
        } else {
            self.apply_rule(edit, tx)
        }
    }
    fn confirm_rule(&self, edit: Edit) -> bool {
        if !self.managed {
            return self.persistent();
        }
        // Dropping an exact path can restore the group's permission, service
        // and trigger together. Confirm this like a full rule reset.
        if edit
            .index()
            .is_some_and(|i| self.state.rules.items[i].inherited_after(edit).is_some())
        {
            return true;
        }
        match edit {
            Edit::Default(on) => on,
            Edit::Permission(i, enabled) => {
                !self.state.rules.items[i].enabled && enabled.unwrap_or(self.state.rules.default_on)
            }
            Edit::Reset(_) => true,
            Edit::Trigger(i, n) => {
                // Compare the actual persisted modes, even during a temporary
                // pause. "Follow global" may remove a no-read override.
                if !self.state.rules.selection_on {
                    // Explicit approval also covers a dormant instant override
                    // that will take effect when icon mode is turned on.
                    return rules::TRIGGERS[n] == "instant";
                }
                let old = self
                    .settings
                    .trigger(&self.state.rules.items[i].rule.trigger);
                let new = self.settings.trigger(rules::TRIGGERS[n]);
                old != new && old != "instant" && new != "off"
            }
            Edit::Profile(i, next) => {
                let current = &self.state.rules.items[i].rule.profile;
                let previous = self
                    .entries
                    .iter()
                    .position(|e| &e.id == current)
                    .unwrap_or(self.state.active);
                self.entries[previous].changes_service
                    || self.entries[next.unwrap_or(self.state.active)].changes_service
            }
        }
    }
    pub(super) fn apply_rule(&mut self, edit: Edit, tx: &mut Tx) {
        if self.confirm_rule(edit) && self.layer != Some(Layer::Dialog(Dialog::Rule(edit))) {
            return;
        }
        self.layer = None;
        self.submit(
            store::Change::Apps(Request::Apply(edit)),
            Next::Apps(Some(edit)),
            tx,
        );
    }
    fn discover(&mut self, request: Request, tx: &mut Tx) {
        if self.page == Page::Apps && self.persistent() && !self.composing() && self.layer.is_none()
        {
            self.submit(store::Change::Apps(request), Next::Apps(None), tx);
        }
    }
    fn pick_app(&mut self, tx: &mut Tx) {
        if self.composing() || !self.persistent() {
            return;
        }
        let options = FileDialogOptions {
            title: self.tr("选择应用").into(),
            add_to_recent: false,
            ..Default::default()
        }
        .filter("Windows (*.exe)", &["exe"]);
        tx.open_file(options, |s: &mut Center, result, tx| match result {
            Ok(Some(path)) => s.discover(Request::Add(path), tx),
            Ok(None) => tx.focus("add-app", tx.focus_visible()),
            Err(_) => s.notice = Some(("无法识别应用", true)),
        })
    }
    pub(super) fn apps_saved(&mut self, edit: Option<Edit>, result: store::Outcome, tx: &mut Tx) {
        let mut focus = edit.map_or_else(|| "search".to_string(), Edit::anchor);
        match result {
            Err(msg) => {
                self.notice = Some((msg, true));
                if let Some(edit) = edit
                    && self.confirm_rule(edit)
                {
                    self.dialog(Dialog::Rule(edit), tx);
                    return;
                }
            }
            Ok(data) => {
                self.entries = data.entries;
                self.state.rules = data.rules;
                self.notice = data
                    .warning
                    .map(|msg| (msg, true))
                    .or_else(|| edit.map(|_| ("已保存", false)));
                if let Some(i) = self.state.rules.added {
                    self.search = TextEdit::default();
                    self.filter = 0;
                    focus = format!("allow-{i}");
                    self.notice = Some(("已定位应用，设置规则后保存。", false));
                } else if self.filter != 0 || matches!(edit, Some(Edit::Reset(_))) {
                    focus = "search".into();
                }
            }
        }
        tx.focus(focus, tx.focus_visible());
        tx.instant();
    }
}

pub(super) fn confirmation(s: &Center, p: &Style, edit: Edit) -> El {
    let rules = &s.state.rules;
    let mut content = col().w_full().gap(9.);
    if let Some(i) = edit.index() {
        let item = &rules.items[i];
        content = content
            .child(label(&item.name, 15., 550., p.ink).w_full().truncate())
            .child(label(&item.file, 13., 400., p.dim).w_full().truncate());
    }
    let permission = |on| s.tr(if on { "已允许" } else { "已禁止" });
    let inherited = edit
        .index()
        .and_then(|i| rules.items[i].inherited_after(edit));
    let description = if let Some(rule) = inherited {
        let destination = if rule.profile.is_empty() {
            Some(&s.entries[s.state.active])
        } else {
            s.entries.iter().find(|p| p.id == rule.profile)
        };
        let route = destination.map_or_else(
            || s.tr("方案已移除").to_owned(),
            |p| format!("{} · {} · {}", p.fields.name, s.pair(&p.fields), p.service),
        );
        let allowed = permission(rule.enabled.unwrap_or(rules.default_on));
        content = content.child(
            label(format!("{allowed} · {route}"), 14., 450., p.ink)
                .w_full()
                .wrap(),
        );
        let trigger = s.settings.trigger(&rule.trigger);
        let index = rules::TRIGGERS
            .iter()
            .position(|&t| t == trigger)
            .unwrap_or(4);
        format!(
            "{} · {} · {}",
            s.tr("划词方式"),
            s.tr("跟随应用组"),
            s.trigger_names()[index]
        )
    } else {
        match edit {
            Edit::Default(on) => s.tr(if on { "默认开启" } else { "默认关闭" }).to_string(),
            Edit::Reset(_) => format!(
                "{} · {}",
                s.tr("还原应用规则"),
                permission(rules.default_on)
            ),
            Edit::Permission(_, on) => format!(
                "{} · {}",
                s.tr("自动翻译权限"),
                permission(on.unwrap_or(rules.default_on))
            ),
            Edit::Trigger(_, n) => {
                let names = s.trigger_names();
                let mut mode = names[n].clone();
                if rules::TRIGGERS[n].is_empty()
                    && let Some(index) = rules::TRIGGERS
                        .iter()
                        .position(|&t| t == s.settings.trigger(""))
                {
                    mode.push_str(&format!(" · {}", names[index]));
                }
                format!("{} · {mode}", s.tr("划词方式"))
            }
            Edit::Profile(_, index) => {
                let profile = &s.entries[index.unwrap_or(s.state.active)];
                content = content.child(
                    label(
                        index.map_or_else(
                            || s.tr("跟随当前方案").to_string(),
                            |_| profile.fields.name.clone(),
                        ),
                        14.,
                        550.,
                        p.ink,
                    )
                    .w_full()
                    .truncate(),
                );
                format!("{} · {}", s.pair(&profile.fields), profile.service)
            }
        }
    };
    content = content.child(
        label(&description, 14., 500., p.accent)
            .w_full()
            .truncate()
            .help(description),
    );
    if let Some((msg, true)) = s.notice {
        content = content.child(
            label(s.tr(msg), 13., 500., p.warning)
                .role("alert")
                .w_full()
                .wrap(),
        );
    }
    content
}

fn toolbar(s: &Center, p: &Style) -> El {
    let mut tools = row()
        .w_full()
        .center_y()
        .gap(10.)
        .child(pages::app_search(s, p))
        .child(
            selector(s, p, Menu::Filter, s.tr(FILTERS[s.filter])).w(if p.compact {
                148.
            } else {
                170.
            }),
        )
        .child(gap());
    if s.persistent() {
        let refresh = s.tr("刷新应用");
        tools = tools
            .child(
                hit(p, "refresh-apps", refresh, |s, tx| {
                    s.discover(Request::Refresh, tx)
                })
                .size(CONTROL, CONTROL)
                .center()
                .help(s.tr("列出有可见窗口的应用，不读取选区。"))
                .child(icon(&REFRESH, 17.).color(p.dim)),
            )
            .child(button(
                p,
                "add-app",
                s.tr("选择应用"),
                false,
                Center::pick_app,
            ));
    }
    tools
}

fn policy(s: &Center, p: &Style) -> El {
    let rules = &s.state.rules;
    let default = s.tr(if rules.default_on {
        "默认开启"
    } else {
        "默认关闭"
    });
    let count = s
        .tr("已允许 {0} / {1} 个应用")
        .replace("{0}", &rules.allowed().to_string())
        .replace("{1}", &rules.items.len().to_string());
    row()
        .w_full()
        .h(CONTROL)
        .gap(8.)
        .center_y()
        .child(label(s.tr("自动翻译权限"), 14., 550., p.ink))
        .child(switch(
            p,
            "default-on",
            s.tr("自动翻译权限"),
            rules.default_on,
            |s, tx| s.edit_rule(Edit::Default(!s.state.rules.default_on), tx),
        ))
        .child(label(default, 13., 450., p.dim))
        .child(gap())
        .child(label(count, 13., 450., p.dim))
}

fn table(s: &Center, p: &Style) -> El {
    let apps = &s.state.rules;
    let width = if p.compact { 146. } else { 188. };
    let table_row = || row().w_full().px(8.).gap(8.).center_y();
    let head = table_row()
        .h(36.)
        .fill(p.field)
        .child(label(s.tr("应用名称"), 13., 500., p.dim).w(0.).grow(1.))
        .child(label(s.tr("翻译方案"), 13., 500., p.dim).w(width))
        .child(label(s.tr("划词方式"), 13., 500., p.dim).w(width))
        .child(label(s.tr("自动翻译"), 13., 500., p.dim).w(100.))
        .child(el().w(CONTROL));
    let mut list = scroll("app-list");
    let query = s.search.text.trim().to_lowercase();
    let triggers = s.trigger_names();
    let mut any = false;
    for (i, app) in apps.items.iter().enumerate() {
        if !app.name.to_lowercase().contains(&query) && !app.file.to_lowercase().contains(&query) {
            continue;
        }
        if matches!((s.filter, app.enabled), (1, false) | (2, true))
            || (s.filter == 3 && !app.custom())
        {
            continue;
        }
        any = true;
        let name = &app.name;
        let bound = &app.rule.profile;
        let current = bound.is_empty();
        let profile = if current {
            &s.entries[s.state.active].fields.name
        } else {
            s.entries
                .iter()
                .find(|p| &p.id == bound)
                .map_or(s.tr("方案已移除"), |e| e.fields.name.as_str())
        };
        let trigger = s
            .selected(Menu::Trigger(i))
            .map_or(s.tr("不划词"), |n| triggers[n].as_str());
        let mut title = col()
            .w(0.)
            .grow(1.)
            .gap(1.)
            .child(label(name, 14., 500., p.ink).w_full().truncate().help(name));
        if s.persistent() {
            title = title.child(
                label(&app.file, 12., 400., p.subtle)
                    .w_full()
                    .truncate()
                    .help(&app.file),
            );
        }
        let field = |menu: Menu, value: &str, inherits: bool| {
            let hint = if inherits && matches!(menu, Menu::Binding(_)) {
                format!("{} · {value}", s.tr("跟随当前方案"))
            } else {
                value.to_owned()
            };
            hit(p, menu.anchor(), value, move |s, tx| s.open_menu(menu, tx))
                .w(width)
                .h(CONTROL)
                .px(6.)
                .gap(4.)
                .help(&hint)
                .description(format!("{} · {name} · {hint}", s.menu_name(menu)))
                .has_popup(rune::HasPopup::Menu)
                .expanded(s.layer == Some(Layer::Menu(menu)))
                .child(
                    label(value, 13., 500., if inherits { p.dim } else { p.accent })
                        .w(0.)
                        .grow(1.)
                        .truncate(),
                )
                .child(icon(&DOWN, 14.).color(p.dim))
        };
        let permission = s.tr(if app.enabled {
            "已允许"
        } else {
            "已禁止"
        });
        let toggle = row()
            .center_y()
            .w(100.)
            .gap(2.)
            .child(
                switch(p, format!("allow-{i}"), name, app.enabled, move |s, tx| {
                    let rules = &s.state.rules;
                    let on = !rules.items[i].enabled;
                    s.edit_rule(
                        Edit::Permission(i, (on != rules.default_on).then_some(on)),
                        tx,
                    );
                })
                .description(format!("{} · {permission}", s.tr("自动翻译权限"))),
            )
            .child(label(permission, 12., 450., p.dim));
        let reset = if app.custom() {
            hit(
                p,
                format!("restore-{i}"),
                s.tr("还原应用规则"),
                move |s, tx| s.edit_rule(Edit::Reset(i), tx),
            )
            .description(name)
            .size(CONTROL, CONTROL)
            .center()
            .help(s.tr("还原应用规则"))
            .child(icon(&RESET, 15.).color(p.dim))
        } else {
            el().w(CONTROL)
        };
        list = list
            .child(
                table_row()
                    .h(if p.compact { 50. } else { 58. })
                    .child(title)
                    .child(field(Menu::Binding(i), profile, current))
                    .child(field(
                        Menu::Trigger(i),
                        trigger,
                        app.rule.trigger.is_empty(),
                    ))
                    .child(toggle)
                    .child(reset),
            )
            .child(line(p));
    }
    if !any {
        let text = if apps.items.is_empty() {
            "刷新可见应用，或选择 EXE 添加应用。"
        } else {
            "没有匹配的应用"
        };
        list = list.child(row().w_full().h(88.).center().child(label(
            s.tr(text),
            14.,
            450.,
            p.dim,
        )));
    }
    col().w_full().grow(1.).min_h(0.).child(head).child(list)
}

pub(super) fn body(s: &Center, p: &Style) -> El {
    let mut page = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(p.inset)
        .py(if p.compact { 12. } else { 18. })
        .gap(10.)
        .child(policy(s, p))
        .child(toolbar(s, p))
        .child(table(s, p));
    let rules = &s.state.rules;
    let message = match s.saving {
        Some(Next::Apps(None)) => Some(("正在识别应用…", false)),
        Some(_) => Some(("保存中…", false)),
        _ => s.notice,
    };
    if let Some((msg, error)) = message {
        page = page.child(
            label(
                s.tr(msg),
                13.,
                500.,
                if error { p.warning } else { p.accent },
            )
            .role(if error { "alert" } else { "status" })
            .w_full()
            .wrap(),
        );
    }
    if s.persistent() {
        let hint = if !rules.selection_on && !rules.clipboard {
            "划词和复制翻译均已关闭。"
        } else if !rules.selection_on {
            "全局划词已关闭，应用划词方式暂不生效。"
        } else {
            "应用规则不会开启全局触发或授予联网权限。"
        };
        page = page.child(label(s.tr(hint), 13., 450., p.dim).w_full().wrap());
    }
    page
}
