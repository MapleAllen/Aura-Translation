//! Tray commands that change persistent settings go through the same owner as
//! the management window. Only the explicit development modes edit local state.
use super::{Desktop, Management, Options};
use crate::triggers::{Binding, KEYS};
use rune::TrayItem;

pub fn menu(options: Options) -> Vec<TrayItem> {
    let p = options.prefs;
    let exit = TrayItem::action("exit", p.text("退出"));
    if options.fixture.is_some() || options.sdk_idle {
        return vec![exit];
    }
    let mut items = if options.managed() {
        let mut items = vec![TrayItem::action("center", p.text("管理中心"))];
        if !options.manage {
            items.push(TrayItem::action("editor", p.text("手动输入")));
            items.push(TrayItem::action(
                "pause",
                p.text(if p.paused { "恢复" } else { "暂停" }),
            ));
            if p.conflict || p.input_conflict {
                items.push(TrayItem::action("shortcut-conflict", p.text("快捷键冲突")));
            }
        }
        items
    } else {
        development(options)
    };
    if p.display_failed {
        items.insert(
            1,
            TrayItem::action("acknowledge", p.text("无法显示 Aura 窗口")),
        );
    }
    items.extend([TrayItem::Separator, exit]);
    items
}

fn development(options: Options) -> Vec<TrayItem> {
    let p = options.prefs;
    let mut items = vec![TrayItem::action(
        "editor",
        p.text(if options.editor && !options.input {
            "翻译窗口"
        } else {
            "手动输入"
        }),
    )];
    if p.conflict {
        items.push(TrayItem::action("retry-key", p.text("快捷键冲突")));
    }
    if p.mock {
        items.push(TrayItem::check("long", p.text("长模拟译文"), p.long));
    }
    if !options.editor {
        items.extend([
            TrayItem::action("pause", p.text(if p.paused { "恢复" } else { "暂停" })),
            TrayItem::check("clipboard", p.text("复制后翻译"), p.clipboard),
            TrayItem::check(
                "first",
                format!("{} · {}", p.text("快捷键"), KEYS[0]),
                p.shortcut == Some(0),
            ),
            TrayItem::check(
                "second",
                format!("{} · {}", p.text("快捷键"), KEYS[1]),
                p.shortcut == Some(1),
            ),
            TrayItem::action("remove", p.text("移除快捷键")),
        ]);
    }
    items.extend([
        TrayItem::check("theme", p.text("深色"), p.dark),
        TrayItem::action("lang", if p.english { "简体中文" } else { "English" }),
    ]);
    items
}

impl Desktop {
    pub(super) fn display_failed(&mut self) {
        aura_runtime::diagnostics::record(aura_runtime::diagnostics::Code::Window);
        self.options.prefs.display_failed = true;
        self.tray.set_menu(menu(self.options));
    }

    fn shortcut(&mut self, key: &str) {
        let p = &mut self.options.prefs;
        p.conflict = self
            .keys
            .change(&self.windows.app, self.send.clone(), key)
            .is_err();
        if !p.conflict {
            p.shortcut = KEYS.iter().position(|k| *k == key);
        }
        if let Some(center) = &self.center {
            center.conflicts(*p);
        }
        self.tray.set_menu(menu(self.options));
    }
    pub(super) fn sync_shortcuts(&mut self) {
        let permitted = self.service.permitted();
        let key = Binding::Input.saved(&self.service.config, permitted);
        self.options.prefs.input_conflict = self
            .input_key
            .change(&self.windows.app, self.send.clone(), key)
            .is_err();
        let key = Binding::Selection
            .saved(&self.service.config, permitted)
            .to_owned();
        self.shortcut(&key);
    }

    pub(super) fn preference(&mut self, id: &str) {
        if id == "acknowledge" {
            self.options.prefs.display_failed = false;
            self.tray.set_menu(menu(self.options));
            return;
        }
        if self.center.is_some() {
            self.manage(Management::Tray(id));
            return;
        }
        if self.options.editor && !matches!(id, "theme" | "dark" | "light" | "lang") {
            return;
        }
        let p = &mut self.options.prefs;
        match id {
            "theme" => {
                p.system = false;
                p.dark = !p.dark;
            }
            "dark" | "light" => {
                p.system = false;
                p.dark = id == "dark";
            }
            "lang" => p.english = !p.english,
            "long" => p.long = !p.long,
            "pause" => {
                p.paused = !p.paused;
                self.service.config.desktop.paused_until = if p.paused { u64::MAX } else { 0 };
                self.clipboard.reset();
            }
            "clipboard" => {
                p.clipboard = !p.clipboard;
                self.service.config.aura_mode_enabled = p.clipboard;
                self.dismiss(true);
                self.clipboard.reset();
                self.clipboard_changed(false);
            }
            "first" => return self.shortcut(KEYS[0]),
            "second" => return self.shortcut(KEYS[1]),
            "remove" => return self.shortcut(""),
            "retry-key" => return self.shortcut(&self.service.config.hotkey.clone()),
            _ => return,
        }
        if self.options.prefs.paused {
            self.dismiss(true);
        }
        self.tray.set_menu(menu(self.options));
        self.windows.preferences(self.options.prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::menu;
    use crate::Options;
    use rune::TrayItem;

    #[test]
    fn managed_tray_reports_display_failures_until_acknowledged() {
        let mut options = Options::installed(std::iter::empty()).unwrap();
        assert!(options.managed());
        for failed in [false, true, false] {
            options.prefs.display_failed = failed;
            let items = menu(options);
            let count = items.iter().filter(|item| {
                matches!(item, TrayItem::Action { id, enabled: true, .. } if id == "acknowledge")
            }).count();
            assert_eq!(count, usize::from(failed));
        }
    }
}
