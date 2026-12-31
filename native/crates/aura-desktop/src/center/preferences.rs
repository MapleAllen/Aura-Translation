//! A closed set of management changes. Service configuration and credentials
//! never travel with the form. Each confirmation commits one preference.
use super::{controls::*, icons::*, style::*, *};
use aura_runtime::config::AppConfig;
use rune::{El, col, el, row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Scope,
    Keep,
    Days,
    Local,
    Guard,
    Limit,
    Selection,
    Modifier,
    Clipboard,
}
const SCOPES: [&str; 3] = ["manual", "all", "none"];
const COUNTS: [usize; 3] = [20, 50, 100];
const DAYS: [u64; 4] = [7, 30, 90, 0];
const LIMITS: [usize; 3] = [500, 2000, 5000];
const SELECTION: [&str; 4] = ["icon", "modifier", "instant", "off"];
const MODIFIERS: [&str; 3] = ["Alt", "Ctrl", "Shift"];

pub(super) struct Settings {
    scope: String,
    keep: usize,
    days: u64,
    local: bool,
    guard: bool,
    limit: usize,
    selection: String,
    modifier: String,
    clipboard: bool,
}
impl Settings {
    pub fn read(config: &AppConfig) -> Self {
        let d = &config.desktop;
        Self {
            scope: d.history.clone(),
            keep: d.keep,
            days: d.days,
            local: d.local_only,
            guard: config.aura_guard_enabled,
            limit: d.limit,
            selection: d.selection.clone(),
            modifier: d.modifier.clone(),
            clipboard: config.aura_mode_enabled,
        }
    }
    pub fn selected(&self, f: Field) -> Option<usize> {
        match f {
            Field::Scope => SCOPES.iter().position(|&v| v == self.scope),
            Field::Keep => COUNTS.iter().position(|&v| v == self.keep),
            Field::Days => DAYS.iter().position(|&v| v == self.days),
            Field::Local => Some(self.local as usize),
            Field::Guard => Some(self.guard as usize),
            Field::Limit => LIMITS.iter().position(|&v| v == self.limit),
            Field::Selection => SELECTION.iter().position(|&v| v == self.selection),
            Field::Modifier => MODIFIERS.iter().position(|&v| v == self.modifier),
            Field::Clipboard => Some(self.clipboard as usize),
        }
    }
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scope => "保存范围",
            Self::Keep => "最多保留",
            Self::Days => "保留时长",
            Self::Local => "仅在本机翻译",
            Self::Guard => "跳过疑似密码和密钥",
            Self::Limit => "自动翻译长度上限",
            Self::Selection => "划词翻译",
            Self::Modifier => "划词修饰键",
            Self::Clipboard => "复制后翻译",
        }
    }
    pub fn anchor(self) -> String {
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
            _ => labels(&["已关闭", "已开启"]),
        }
    }
    pub fn explanation(self, index: usize) -> &'static str {
        match (self, index) {
            (Self::Scope, 2) => "不再保存新翻译和手动草稿。现有历史不会被删除。",
            (Self::Scope, _) => {
                "所选范围的原文和译文将以明文保存在本机。下次启动翻译服务时按保留规则清理。"
            }
            (Self::Keep | Self::Days, _) => {
                "超出限制的记录将从列表隐藏，并在下次启动翻译服务时永久删除。"
            }
            (Self::Local, 0) => {
                "允许使用非本机服务。联网仍需启动时明确授权，可能发送原文、提示词和术语并产生费用。"
            }
            (Self::Guard, 0) => "关闭后，疑似密码或密钥的内容也可能自动发送给翻译服务。",
            (Self::Clipboard, 1) => {
                "启用后，下次运行桌面监听时将读取允许应用的复制内容并交给相应方案翻译。"
            }
            (Self::Selection, 0..=2) => {
                "下次运行桌面监听时可读取允许应用的选区。自动翻译可能会发送原文并产生费用。"
            }
            _ => "更改将保存在本机，下次启动原生开发版翻译时生效。",
        }
    }
    pub fn apply(self, index: usize, c: &mut AppConfig) -> Result<(), &'static str> {
        let invalid = "无法保存设置，已保留原值。";
        let d = &mut c.desktop;
        match self {
            Self::Scope => d.history = SCOPES.get(index).ok_or(invalid)?.to_string(),
            Self::Keep if d.records(false) => d.keep = *COUNTS.get(index).ok_or(invalid)?,
            Self::Days if d.records(false) => d.days = *DAYS.get(index).ok_or(invalid)?,
            Self::Local if index <= 1 => d.local_only = index == 1,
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
    pub(super) fn change_setting(&mut self, f: Field, i: usize, tx: &mut Tx) {
        if self.page != Page::Settings || self.settings.selected(f) == Some(i) {
            return;
        }
        self.notice = None;
        self.dialog(Dialog::Setting(f, i), tx)
    }
    pub(super) fn commit_setting(&mut self, f: Field, i: usize, tx: &mut Tx) {
        self.layer = None;
        self.submit(store::Change::Setting(f, i), Next::Setting(f), tx)
    }
}

pub(super) fn body(s: &Center, p: &Style) -> El {
    // Leave all three trigger controls reachable above the footer even at
    // 740 × 530. Longer validation messages can still use the scroll view.
    let (spacing, heading, height) = if p.compact {
        (6., 26., (p.row - 4.).clamp(36., 44.))
    } else {
        (12., GROUP, (p.row - 8.).clamp(40., 46.))
    };
    let mut panel = col().w_full().px(p.inset).pt(spacing);
    let groups: [(&str, &[Field]); 3] = [
        ("历史设置", &[Field::Scope, Field::Keep, Field::Days]),
        ("隐私与安全", &[Field::Local, Field::Guard, Field::Limit]),
        (
            "触发方式",
            &[Field::Selection, Field::Modifier, Field::Clipboard],
        ),
    ];
    for (title, fields) in groups {
        panel = panel.child(group(p, s.tr(title)).h(heading));
        for &f in fields {
            if matches!(f, Field::Keep | Field::Days)
                && !matches!(s.settings.scope.as_str(), "manual" | "all")
            {
                continue;
            }
            let index = s.settings.selected(f);
            let value = if matches!(f, Field::Local | Field::Guard | Field::Clipboard) {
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
                    index.map_or(s.tr("自定义值"), |i| &opts[i]),
                )
            };
            let symbol = match f {
                Field::Scope | Field::Keep | Field::Days => &HISTORY,
                Field::Selection | Field::Modifier => &SELECT,
                Field::Clipboard => &COPY,
                _ => &SHIELD,
            };
            panel = panel
                .child(field(p, symbol, s.tr(f.label()), value).h(height))
                .child(line(p));
        }
        panel = panel.child(el().h(spacing));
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
