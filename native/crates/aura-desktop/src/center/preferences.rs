//! A closed set of management changes. Service configuration and credentials
//! never travel with the form. Only increased access or data loss needs a dialog.
use super::{controls::*, icons::*, style::*, *};
use aura_runtime::config::AppConfig;
use rune::{El, col, el, row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    #[cfg(feature = "standalone-package")]
    AutoUpdate,
    #[cfg(feature = "standalone-package")]
    Login,
    Scope,
    Keep,
    Days,
    Local,
    Guard,
    Limit,
    Selection,
    Modifier,
    Clipboard,
    Account,
    Theme,
    Language,
    Pause,
    Shortcut,
    InputKey,
}
const SCOPES: [&str; 3] = ["manual", "all", "none"];
const COUNTS: [usize; 3] = [20, 50, 100];
const DAYS: [u64; 4] = [7, 30, 90, 0];
const LIMITS: [usize; 3] = [500, 2000, 5000];
const SELECTION: [&str; 4] = ["icon", "modifier", "instant", "off"];
const MODIFIERS: [&str; 3] = ["Alt", "Ctrl", "Shift"];
const THEMES: [&str; 3] = ["dark", "light", "system"];
pub(super) const SHORTCUTS: [&str; 3] = [KEYS[0], KEYS[1], ""];

pub(super) struct Settings {
    #[cfg(feature = "standalone-package")]
    pub auto_update: bool,
    #[cfg(feature = "standalone-package")]
    login: Option<aura_runtime::autostart::LoginItem>,
    scope: String,
    keep: usize,
    days: u64,
    local: bool,
    guard: bool,
    limit: usize,
    selection: String,
    modifier: String,
    clipboard: bool,
    pub host: bool,
    pub account: bool,
    pub configured: bool,
    theme: usize,
    english: bool,
    pub hotkey: String,
    pub manual_hotkey: String,
    paused_until: u64,
}
impl Settings {
    pub fn trigger<'a>(&'a self, rule: &'a str) -> &'a str {
        aura_runtime::desktop::resolve_trigger(&self.selection, rule)
    }

    pub fn records(&self) -> bool {
        matches!(self.scope.as_str(), "manual" | "all")
    }
    pub fn read(config: &AppConfig) -> Self {
        let d = &config.desktop;
        Self {
            #[cfg(feature = "standalone-package")]
            auto_update: d.check_updates,
            #[cfg(feature = "standalone-package")]
            login: login_available()
                .then(|| aura_runtime::autostart::current().ok())
                .flatten(),
            scope: d.history.clone(),
            keep: d.keep,
            days: d.days,
            local: d.local_only,
            guard: config.aura_guard_enabled,
            limit: d.limit,
            selection: d.selection.clone(),
            modifier: d.modifier.clone(),
            clipboard: config.aura_mode_enabled,
            host: aura_runtime::scope::host_managed(),
            account: config.setup_completed && !d.local_only,
            configured: config.setup_completed,
            theme: THEMES.iter().position(|&v| v == d.theme).unwrap_or(2),
            english: d.language == "en",
            hotkey: config.hotkey.clone(),
            manual_hotkey: d.manual_hotkey.clone(),
            paused_until: d.paused_until,
        }
    }
    pub fn selected(&self, f: Field) -> Option<usize> {
        match f {
            #[cfg(feature = "standalone-package")]
            Field::AutoUpdate => Some(self.auto_update as usize),
            #[cfg(feature = "standalone-package")]
            Field::Login => self.login.map(|v| v.registered as usize),
            Field::Scope => SCOPES.iter().position(|&v| v == self.scope),
            Field::Keep => COUNTS.iter().position(|&v| v == self.keep),
            Field::Days => DAYS.iter().position(|&v| v == self.days),
            Field::Local => Some(self.local as usize),
            Field::Guard => Some(self.guard as usize),
            Field::Limit => LIMITS.iter().position(|&v| v == self.limit),
            Field::Selection => SELECTION.iter().position(|&v| v == self.selection),
            Field::Modifier => MODIFIERS.iter().position(|&v| v == self.modifier),
            Field::Clipboard => Some(self.clipboard as usize),
            Field::Account => Some(self.account as usize),
            Field::Theme => Some(self.theme),
            Field::Language => Some(self.english as usize),
            Field::Pause => None,
            Field::Shortcut => SHORTCUTS.iter().position(|&key| key == self.hotkey),
            Field::InputKey => crate::triggers::INPUT_KEYS
                .iter()
                .position(|&key| key == self.manual_hotkey),
        }
    }
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            #[cfg(feature = "standalone-package")]
            Self::AutoUpdate => "自动检查更新",
            #[cfg(feature = "standalone-package")]
            Self::Login => "开机启动",
            Self::Scope => "保存范围",
            Self::Keep => "最多保留",
            Self::Days => "保留时长",
            Self::Local => "仅在本机翻译",
            Self::Guard => "跳过疑似密码和密钥",
            Self::Limit => "自动翻译长度上限",
            Self::Selection => "划词翻译",
            Self::Modifier => "划词修饰键",
            Self::Clipboard => "复制后翻译",
            Self::Account => "账号翻译",
            Self::Theme => "主题",
            Self::Language => "界面语言",
            Self::Pause => "暂停自动翻译",
            Self::Shortcut => "快捷键翻译",
            Self::InputKey => "手动输入快捷键",
        }
    }
    pub fn anchor(self) -> String {
        match self {
            Self::Theme => return "theme".into(),
            Self::Language => return "language".into(),
            Self::Pause => return "pause".into(),
            Self::Shortcut => return "shortcut".into(),
            _ => {}
        }
        format!("setting-{self:?}")
    }
    pub fn options(self, s: &Center) -> Vec<String> {
        let labels =
            |items: &[&'static str]| items.iter().map(|key| s.tr(key).to_string()).collect();
        match self {
            Self::Scope => labels(&["仅手动翻译", "所有翻译", "不保存"]),
            Self::Keep => COUNTS
                .map(|v| format!("{}{v}{}", s.tr("最近"), s.tr("条")))
                .to_vec(),
            Self::Days => DAYS
                .map(|v| {
                    if v == 0 {
                        s.tr("不限").to_owned()
                    } else {
                        format!("{v}{}", s.tr("天"))
                    }
                })
                .to_vec(),
            Self::Limit => LIMITS.map(|v| format!("{v} {}", s.tr("字符"))).to_vec(),
            Self::Modifier => MODIFIERS.map(str::to_owned).to_vec(),
            Self::Selection => labels(&["点击图标翻译", "按住指定键划词", "选中即译", "关闭"]),
            Self::Account => labels(&["暂停账号翻译", "允许账号翻译"]),
            Self::Shortcut => labels(&[KEYS[0], KEYS[1], KEYS[2], "自定义快捷键…"]),
            Self::InputKey => {
                let [first, second, _] = crate::triggers::INPUT_KEYS;
                labels(&[first, second, "未设置", "自定义快捷键…"])
            }
            _ => labels(&["已关闭", "已开启"]),
        }
    }
    pub fn explanation(self, index: usize) -> &'static str {
        match (self, index) {
            #[cfg(feature = "standalone-package")]
            (Self::AutoUpdate, _) => "启动时及此后每 24 小时连接 GitHub，确认后才下载安装。",
            #[cfg(feature = "standalone-package")]
            (Self::Login, _) => "登录 Windows 时在托盘启动 Aura，使用已保存的翻译设置。",
            (Self::Scope, 2) => "不再保存新翻译和手动草稿。现有历史不会被删除。",
            (Self::Scope, _) => "所选范围的原文和译文将以明文保存在本机，并按保留规则清理。",
            (Self::Keep | Self::Days, _) => {
                "超出限制的记录将隐藏，并在保存新译文或下次启动翻译服务时永久删除。"
            }
            (Self::Local, 0) if cfg!(feature = "standalone-package") => {
                "联网翻译会向所选服务发送原文、提示词和相关术语，可能产生费用。"
            }
            (Self::Local, 0) => {
                "允许使用非本机服务。联网仍需启动时明确授权，可能发送原文、提示词和术语并产生费用。"
            }
            (Self::Guard, 0) => "关闭后，疑似密码或密钥的内容也可能自动发送给翻译服务。",
            (Self::Account, 1) => {
                "原文、提示词和相关术语将通过 DeepSeek Harness 发送给 DeepSeek。翻译、重试和自动翻译可能扣减当前账号余额。可随时关闭。"
            }
            (Self::Clipboard, 1) => {
                "桌面监听开启时，Aura 会读取允许应用的复制内容并自动翻译，可能产生费用。"
            }
            (Self::Selection, 0..=2) => {
                "桌面监听开启时，Aura 可读取允许应用的选区。自动翻译会发送原文，可能产生费用。"
            }
            (Self::Shortcut, _) => "按下快捷键时，Aura 会读取允许应用的选区并使用当前方案翻译。",
            _ => "更改将保存在本机，下次启动原生开发版翻译时生效。",
        }
    }
    pub fn apply(self, index: usize, c: &mut AppConfig) -> Result<(), &'static str> {
        let invalid = "无法保存设置，已保留原值。";
        let d = &mut c.desktop;
        match self {
            #[cfg(feature = "standalone-package")]
            Self::AutoUpdate if index <= 1 && login_available() => d.check_updates = index == 1,
            Self::Scope => d.history = SCOPES.get(index).ok_or(invalid)?.to_string(),
            Self::Keep if d.records(false) => d.keep = *COUNTS.get(index).ok_or(invalid)?,
            Self::Days if d.records(false) => d.days = *DAYS.get(index).ok_or(invalid)?,
            Self::Local if index <= 1 && !aura_runtime::scope::host_managed() => {
                d.local_only = index == 1
            }
            Self::Account if index <= 1 && aura_runtime::scope::host_managed() => {
                d.local_only = index == 0;
                c.setup_completed = true;
            }
            Self::Theme => d.theme = THEMES.get(index).ok_or(invalid)?.to_string(),
            Self::Language if index <= 1 => d.language = ["zh-CN", "en"][index].into(),
            Self::Shortcut => c.hotkey = SHORTCUTS.get(index).ok_or(invalid)?.to_string(),
            Self::InputKey => {
                d.manual_hotkey = crate::triggers::INPUT_KEYS
                    .get(index)
                    .ok_or(invalid)?
                    .to_string()
            }
            Self::Pause => {
                d.paused_until = match index {
                    0 | 1 => aura_runtime::desktop::now() + [300, 1800][index],
                    2 => u64::MAX,
                    3 => 0,
                    _ => return Err(invalid),
                }
            }
            Self::Guard if index <= 1 => c.aura_guard_enabled = index == 1,
            Self::Limit => d.limit = *LIMITS.get(index).ok_or(invalid)?,
            Self::Selection => d.selection = SELECTION.get(index).ok_or(invalid)?.to_string(),
            Self::Modifier => d.modifier = MODIFIERS.get(index).ok_or(invalid)?.to_string(),
            Self::Clipboard if index <= 1 => c.aura_mode_enabled = index == 1,
            _ => return Err(invalid),
        }
        Ok(())
    }
}

impl Center {
    pub(super) fn setting_anchor(&self, f: Field) -> String {
        match (self.page, f) {
            (Page::Overview, Field::Selection) => "selection".into(),
            (Page::Overview, Field::Clipboard) => "clipboard".into(),
            (Page::Overview, Field::Account) if self.state.service_paused => "account".into(),
            (Page::Overview, Field::Account) => "service".into(),
            _ => f.anchor(),
        }
    }
    pub(super) fn reflect_settings(&mut self) {
        let d = &self.settings;
        self.state.selection = d.selected(Field::Selection).unwrap_or(3);
        self.state.shortcut = d.selected(Field::Shortcut).unwrap_or(2);
        self.state.clipboard = d.clipboard;
        self.state.service_paused = d.host && !d.account;
        let left = d.paused_until.saturating_sub(aura_runtime::desktop::now());
        self.state.pause = match left {
            0 => Pause::Off,
            1..=86400 => Pause::Until {
                deadline: Instant::now() + Duration::from_secs(left),
                minutes: left.div_ceil(60),
            },
            _ => Pause::Indefinite,
        };
    }
    pub(super) fn reflect_appearance(&mut self, f: Field) {
        match f {
            Field::Theme => self.appearance.theme = Theme::ALL[self.settings.theme],
            Field::Language => self.appearance.english = self.settings.english,
            _ => {}
        }
    }
    pub(super) fn change_setting(&mut self, f: Field, i: usize, tx: &mut Tx) {
        if !self.managed || self.saving.is_some() || self.composing() || self.layer.is_some() {
            return;
        }
        if matches!(f, Field::Shortcut | Field::InputKey) && i == 3 {
            self.recorded = None;
            return self.dialog(Dialog::Record(f), tx);
        }
        let retry =
            self.conflict && f == Field::Shortcut || self.input_conflict && f == Field::InputKey;
        if self.settings.selected(f) == Some(i) && !retry {
            self.reflect_appearance(f);
            return;
        }
        self.notice = None;
        let confirm = match (f, i) {
            #[cfg(feature = "standalone-package")]
            (Field::AutoUpdate, 1) => true,
            #[cfg(feature = "standalone-package")]
            (Field::Login, 1) => true,
            (Field::Account | Field::Clipboard, 1) | (Field::Guard | Field::Local, 0) => true,
            (Field::Scope, 0) => self.settings.scope == "none",
            (Field::Scope, 1) => true,
            (Field::Keep, n) => COUNTS.get(n).is_some_and(|&v| v < self.settings.keep),
            (Field::Days, n) => DAYS
                .get(n)
                .is_some_and(|&v| v != 0 && (self.settings.days == 0 || v < self.settings.days)),
            (Field::Selection, 0..=2) => self.state.selection == 3 || i == 2,
            (Field::Shortcut, 0..=1) => self.settings.hotkey.is_empty(),
            _ => false,
        };
        if confirm {
            self.dialog(Dialog::Setting(f, i), tx)
        } else {
            self.commit_setting(f, i, tx)
        }
    }
    pub(super) fn commit_recorded(&mut self, f: Field, tx: &mut Tx) {
        let Some(key) = self.recorded.take() else {
            return;
        };
        self.dismiss(tx);
        let (previous, conflict) = if f == Field::Shortcut {
            (&self.settings.hotkey, self.conflict)
        } else {
            (&self.settings.manual_hotkey, self.input_conflict)
        };
        if !conflict && crate::triggers::chord(previous) == crate::triggers::chord(&key) {
            return;
        }
        self.submit(store::Change::Shortcut(f, key), Next::Setting(f), tx);
    }
    pub(super) fn commit_setting(&mut self, f: Field, i: usize, tx: &mut Tx) {
        self.layer = None;
        self.submit(store::Change::Setting(f, i), Next::Setting(f), tx)
    }
}

#[cfg(feature = "standalone-package")]
pub(super) fn login_available() -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    aura_runtime::scope::installed_standalone()
        && *INSTALLED.get_or_init(|| {
            std::env::current_exe().is_ok_and(|p| {
                p.file_name()
                    .is_some_and(|v| v.eq_ignore_ascii_case("aura-translation.exe"))
            })
        })
}

pub(super) fn body(s: &Center, p: &Style) -> El {
    // Leave all trigger controls reachable above the footer even at
    // 740 × 530. Longer validation messages can still use the scroll view.
    let (spacing, heading, height) = if p.compact {
        (4., 24., (p.row - 7.).clamp(34., 42.))
    } else {
        (12., GROUP, (p.row - 8.).clamp(40., 46.))
    };
    let mut panel = col().w_full().px(p.inset).pt(spacing);
    let groups: [(&str, &[Field]); 3] = [
        ("历史设置", &[Field::Scope, Field::Keep, Field::Days]),
        ("隐私与安全", &[Field::Local, Field::Guard, Field::Limit]),
        (
            "触发方式",
            &[
                Field::Selection,
                Field::Modifier,
                Field::Clipboard,
                Field::InputKey,
            ],
        ),
    ];
    for (title, fields) in groups {
        panel = panel.child(group(p, s.tr(title)).h(heading));
        for &f in fields {
            let f = if f == Field::Local && s.settings.host {
                Field::Account
            } else {
                f
            };
            if matches!(f, Field::Keep | Field::Days) && !s.settings.records() {
                continue;
            }
            let index = s.settings.selected(f);
            let value = if matches!(
                f,
                Field::Local | Field::Guard | Field::Clipboard | Field::Account
            ) {
                let on = index == Some(1);
                switch(p, f.anchor(), s.tr(f.label()), on, move |s, tx| {
                    s.change_setting(f, usize::from(!on), tx)
                })
            } else {
                let opts = f.options(s);
                selector(
                    s,
                    p,
                    Menu::Setting(f),
                    index.map_or_else(
                        || {
                            if f == Field::InputKey {
                                s.settings.manual_hotkey.as_str()
                            } else {
                                s.tr("自定义值")
                            }
                        },
                        |i| &opts[i],
                    ),
                )
            };
            let symbol = match f {
                Field::Scope | Field::Keep | Field::Days => &HISTORY,
                Field::Selection | Field::Modifier => &SELECT,
                Field::Clipboard => &COPY,
                Field::InputKey => &KEYBOARD,
                _ => &SHIELD,
            };
            panel = panel
                .child(field(p, symbol, s.tr(f.label()), value).h(height))
                .child(line(p));
        }
        panel = panel.child(el().h(spacing));
    }
    #[cfg(feature = "standalone-package")]
    if !s.settings.host {
        let value = match s.settings.login {
            Some(login) if login.stale || login.blocked => {
                let note = if login.blocked {
                    "Windows 已禁用或未确认此启动项。请在任务管理器的「启动应用」中检查。"
                } else {
                    "启动项仍指向旧安装位置。"
                };
                panel = panel.child(label(s.tr(note), 13., 450., p.warning).w_full().wrap());
                button(
                    p,
                    &Field::Login.anchor(),
                    s.tr("移除启动项"),
                    false,
                    |s, tx| s.change_setting(Field::Login, 0, tx),
                )
            }
            Some(login) => switch(
                p,
                Field::Login.anchor(),
                s.tr("开机启动"),
                login.enabled,
                move |s, tx| s.change_setting(Field::Login, usize::from(!login.enabled), tx),
            ),
            None => label(s.tr("开机启动设置不可用"), 13., 450., p.dim),
        };
        panel = panel
            .child(field(p, &SHIELD, s.tr("开机启动"), value).h(height))
            .child(line(p));
        if login_available() {
            panel = panel.child(updates::body(s, p, height));
        }
    }
    let mut page = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(scroll("settings-body").child(panel));
    if let Some((msg, err)) = s.notice {
        page = page.child(
            row().w_full().px(p.inset).py(8.).child(
                label(s.tr(msg), 13., 500., if err { p.warning } else { p.accent })
                    .role(if err { "alert" } else { "status" })
                    .w_full()
                    .wrap(),
            ),
        );
    }
    page
}
