//! Menu identity, focus and choice dispatch. Managed settings share the same
//! validation and confirmation paths as the corresponding preference controls.
use super::{Center, Layer, Pause, Theme, Tx, preferences::Field, rules};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    #[cfg(feature = "standalone")]
    Connection(super::connection::List),
    Pause,
    Profile,
    Selection,
    Shortcut,
    Theme,
    From,
    To,
    Filter,
    Trigger(usize),
    Binding(usize),
    Setting(Field),
    RecordStatus,
    LanguagePair,
}

impl Menu {
    pub(super) fn anchor(self) -> String {
        match self {
            #[cfg(feature = "standalone")]
            Self::Connection(list) => list.anchor(),
            Self::Pause => "pause",
            Self::Profile => "profile",
            Self::Selection => "selection",
            Self::Shortcut => "shortcut",
            Self::Theme => "theme",
            Self::From => "from",
            Self::To => "to",
            Self::Filter => "app-filter",
            Self::Trigger(i) => return format!("trigger-{i}"),
            Self::Binding(i) => return format!("binding-{i}"),
            Self::Setting(f) => return f.anchor(),
            Self::RecordStatus => "history-status",
            Self::LanguagePair => "history-pair",
        }
        .into()
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            #[cfg(feature = "standalone")]
            Self::Connection(list) => list.label(),
            Self::Pause => "暂停自动翻译",
            Self::Profile => "当前方案",
            Self::Selection => "划词翻译",
            Self::Shortcut => "快捷键",
            Self::Theme => "主题",
            Self::From => "原文语言",
            Self::To => "首选语言",
            Self::Filter => "筛选应用",
            Self::Trigger(_) => "应用划词方式",
            Self::Binding(_) => "应用翻译方案",
            Self::Setting(f) => f.label(),
            Self::RecordStatus => "状态",
            Self::LanguagePair => "语言对",
        }
    }
}

impl Center {
    pub(super) fn open_menu(&mut self, menu: Menu, tx: &mut Tx) {
        if self.composing() || self.saving.is_some() {
            return;
        }
        self.layer = Some(Layer::Menu(menu));
        let selected = self.selected(menu).unwrap_or(0);
        tx.focus(format!("choice-{selected}"), tx.focus_visible());
        tx.instant();
    }

    pub(super) fn selected(&self, menu: Menu) -> Option<usize> {
        match menu {
            #[cfg(feature = "standalone")]
            Menu::Connection(list) => self.connection.as_ref()?.selected(list),
            Menu::Profile => Some(self.state.active),
            Menu::Selection => Some(self.state.selection),
            Menu::Shortcut if self.managed => self.settings.selected(Field::Shortcut),
            Menu::Shortcut => Some(self.state.shortcut),
            Menu::Theme => Theme::ALL.iter().position(|v| *v == self.appearance.theme),
            Menu::Pause => None,
            Menu::From | Menu::To => self
                .language_options(menu)
                .iter()
                .position(|(code, _)| *code == self.draft.language(menu)),
            Menu::Filter => Some(self.filter),
            Menu::Setting(f) => self.settings.selected(f),
            Menu::RecordStatus => Some(self.recent.status),
            Menu::LanguagePair => Some(self.recent.pair),
            Menu::Trigger(i) => rules::TRIGGERS
                .iter()
                .position(|&key| key == self.state.rules.items[i].rule.trigger),
            Menu::Binding(i) => {
                let id = &self.state.rules.items[i].rule.profile;
                if id.is_empty() {
                    Some(0)
                } else {
                    self.entries.iter().position(|p| &p.id == id).map(|v| v + 1)
                }
            }
        }
    }

    pub(super) fn choose(&mut self, menu: Menu, index: usize, tx: &mut Tx) {
        if self.layer != Some(Layer::Menu(menu)) {
            return;
        }
        self.dismiss(tx);
        match menu {
            #[cfg(feature = "standalone")]
            Menu::Connection(list) => {
                if let Some(form) = &mut self.connection {
                    form.choose(list, index);
                    self.notice = None;
                }
            }
            Menu::Theme if self.managed => self.change_setting(Field::Theme, index, tx),
            Menu::Pause if self.managed => self.change_setting(Field::Pause, index, tx),
            Menu::Shortcut if self.managed => self.change_setting(Field::Shortcut, index, tx),
            Menu::Selection if self.managed => self.change_setting(Field::Selection, index, tx),
            Menu::Setting(f) => self.change_setting(f, index, tx),
            Menu::Pause => {
                self.state.pause = match index {
                    0 | 1 => {
                        let minutes = [5, 30][index];
                        tx.wake_after(Duration::from_secs(60));
                        Pause::Until {
                            deadline: Instant::now() + Duration::from_secs(minutes * 60),
                            minutes,
                        }
                    }
                    _ => Pause::Indefinite,
                };
            }
            Menu::Profile => self.activate(index, tx),
            Menu::From | Menu::To => {
                let code = self.language_options(menu)[index].0;
                self.draft.set_language(menu, code);
                self.notice = None;
            }
            Menu::Selection => self.state.selection = index,
            Menu::Shortcut => self.state.shortcut = index,
            Menu::Theme => self.appearance.theme = Theme::ALL[index],
            Menu::RecordStatus | Menu::LanguagePair => {
                if menu == Menu::RecordStatus {
                    self.recent.status = index;
                } else {
                    self.recent.pair = index;
                }
                self.filter_history(tx);
            }
            Menu::Filter => {
                self.filter = index;
                tx.scroll_to("app-list", 0., 0.);
            }
            Menu::Trigger(i) => self.edit_rule(rules::Edit::Trigger(i, index), tx),
            Menu::Binding(i) => self.edit_rule(rules::Edit::Profile(i, index.checked_sub(1)), tx),
        }
    }
}
