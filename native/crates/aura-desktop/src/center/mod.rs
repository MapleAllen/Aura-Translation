//! Stage 4A/B: Rune management surfaces. The visual trial deliberately has
//! no transport, desktop permissions, account, settings paths or event sender.
mod controls;
mod icons;
mod overview;
mod pages;
mod style;
#[cfg(test)]
mod tests;
mod view;

use rune::{App, AppSpec, CpuFirst, Key, KeyEvent, TextEdit, Titlebar, Tx};
use std::time::{Duration, Instant};

const INITIAL: (f32, f32) = (1040., 716.);
const MIN: (f32, f32) = (740., 530.);
const MARK: &[u8] = include_bytes!("../../../../../static/aura-mark.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Overview,
    Profiles,
    Apps,
    History,
    Settings,
}
impl Page {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::Profiles,
        Self::Apps,
        Self::History,
        Self::Settings,
    ];
    fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Profiles => "profiles",
            Self::Apps => "apps",
            Self::History => "history",
            Self::Settings => "settings",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "概览",
            Self::Profiles => "方案",
            Self::Apps => "应用",
            Self::History => "历史",
            Self::Settings => "设置",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Profiles => "翻译方案",
            Self::Apps => "应用管理",
            Self::History => "历史记录",
            _ => self.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Theme {
    Dark,
    Light,
    System,
}
impl Theme {
    const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];
    fn label(self) -> &'static str {
        match self {
            Self::Dark => "深色",
            Self::Light => "浅色",
            Self::System => "跟随系统",
        }
    }
}

// Only inputs for this isolated trial are accepted. Keep the live launch
// modes and their arguments out of the preview entirely.
#[derive(Clone, Copy)]
struct Appearance {
    theme: Theme,
    english: bool,
}
impl Appearance {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut theme = None;
        let mut english = false;
        for arg in args {
            match arg.as_str() {
                "--en" if !english => english = true,
                "--dark" if theme.is_none() => theme = Some(Theme::Dark),
                "--light" if theme.is_none() => theme = Some(Theme::Light),
                "--system" if theme.is_none() => theme = Some(Theme::System),
                _ => return Err("Invalid management preview option".into()),
            }
        }
        Ok(Self {
            theme: theme.unwrap_or(Theme::Dark),
            english,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Pause,
    Profile,
    Selection,
    Shortcut,
    Theme,
}
impl Menu {
    fn anchor(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Profile => "profile",
            Self::Selection => "selection",
            Self::Shortcut => "shortcut",
            Self::Theme => "theme",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Pause => "暂停自动翻译",
            Self::Profile => "当前方案",
            Self::Selection => "划词翻译",
            Self::Shortcut => "快捷键",
            Self::Theme => "主题",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialog {
    Sample,
    Clipboard,
    Help,
    Reset,
}
impl Dialog {
    fn anchor(self) -> &'static str {
        match self {
            Self::Sample => "sample",
            Self::Clipboard => "clipboard",
            Self::Help => "help",
            Self::Reset => "reset",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    Menu(Menu),
    Dialog(Dialog),
}
#[derive(Debug, PartialEq, Eq)]
enum Pause {
    Off,
    Until { deadline: Instant, minutes: u64 },
    Indefinite,
}
impl Pause {
    fn refresh(&mut self, now: Instant, tx: &mut Tx) -> bool {
        let Self::Until { deadline, minutes } = self else {
            return false;
        };
        let left = deadline.saturating_duration_since(now);
        if left.is_zero() {
            *self = Self::Off;
            return true;
        }
        // Sleep until the displayed minute changes. Recompute from the
        // deadline so a suspended window never counts down missed ticks.
        let next = (left - Duration::from_nanos(1)).as_secs() / 60 + 1;
        tx.wake_after(left - Duration::from_secs((next - 1) * 60));
        let changed = next != *minutes;
        *minutes = next;
        changed
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Ready,
    Paused,
    Off,
    NoApps,
    ServicePaused,
}

struct Profile {
    name: &'static str,
    from: &'static str,
    to: &'static str,
    instruction: &'static str,
    original: &'static str,
    result: &'static str,
}
const PROFILES: [Profile; 3] = [
    Profile {
        name: "日常阅读",
        from: "英语",
        to: "中文",
        instruction: "用自然、简洁的表达，保留原文的语气。",
        original: "The first light of morning filtered through the pines, turning the mist above the lake a soft gold.",
        result: "晨光穿过松林，给湖面上的薄雾染上了一层淡淡的金色。",
    },
    Profile {
        name: "学术论文",
        from: "中文",
        to: "英语",
        instruction: "使用正式书面语，保留引用和公式。",
        original: "研究结果表明，睡眠质量与长期记忆密切相关。",
        result: "The findings suggest a close association between sleep quality and long-term memory.",
    },
    Profile {
        name: "软件开发",
        from: "日语",
        to: "中文",
        instruction: "保留代码片段、文件名和命令行参数。",
        original: "変更を保存した後、アプリを再起動してください。",
        result: "请保存更改后重新启动应用。",
    },
];
const APPS: [&str; 6] = [
    "Google Chrome",
    "Microsoft Edge",
    "Microsoft Word",
    "Visual Studio Code",
    "Obsidian",
    "Slack",
];
const TRIGGERS: [&str; 4] = ["点击图标翻译", "按住 Alt 划词", "选中即译", "关闭"];
const KEYS: [&str; 3] = [crate::triggers::KEYS[0], crate::triggers::KEYS[1], "未设置"];
const PAUSES: [&str; 3] = ["5 分钟", "30 分钟", "直到恢复"];

/// One in-memory set of choices shared by every page. Browsing a profile
/// never activates it. A pause temporarily masks the configured triggers.
struct Preview {
    active: usize,
    selection: usize,
    shortcut: usize,
    clipboard: bool,
    allowed: [bool; APPS.len()],
    pause: Pause,
    service_paused: bool,
}
impl Default for Preview {
    fn default() -> Self {
        Self {
            active: 0,
            selection: 0,
            shortcut: 0,
            clipboard: false,
            allowed: [true, true, true, true, false, false],
            pause: Pause::Off,
            service_paused: false,
        }
    }
}
impl Preview {
    fn status(&self) -> Status {
        if self.service_paused {
            Status::ServicePaused
        } else if self.pause != Pause::Off {
            Status::Paused
        } else if self.selection == TRIGGERS.len() - 1 && !self.clipboard {
            Status::Off
        } else if !self.allowed.contains(&true) {
            Status::NoApps
        } else {
            Status::Ready
        }
    }
}

struct Center {
    appearance: Appearance,
    state: Preview,
    page: Page,
    layer: Option<Layer>,
    browsing: usize,
    history: usize,
    search: TextEdit,
}
impl Center {
    fn new(appearance: Appearance) -> Self {
        Self {
            appearance,
            state: Preview::default(),
            page: Page::Overview,
            layer: None,
            browsing: 0,
            history: 0,
            search: TextEdit::default(),
        }
    }
    fn tr(&self, key: &'static str) -> &'static str {
        crate::i18n::text(
            if self.appearance.english {
                "en"
            } else {
                "zh-CN"
            },
            key,
        )
    }
    fn direction(&self, p: &Profile) -> String {
        format!("{}  →  {}", self.tr(p.from), self.tr(p.to))
    }
    fn go(&mut self, page: Page, tx: &mut Tx) {
        if self.layer.is_some() {
            return;
        }
        self.page = page;
        tx.focus(page.id(), tx.focus_visible());
        tx.instant();
    }
    fn open_menu(&mut self, menu: Menu, tx: &mut Tx) {
        self.layer = Some(Layer::Menu(menu));
        let selected = self.selected(menu).unwrap_or(0);
        tx.focus(format!("choice-{selected}"), tx.focus_visible());
        tx.instant();
    }
    fn dialog(&mut self, dialog: Dialog, tx: &mut Tx) {
        self.layer = Some(Layer::Dialog(dialog));
        tx.focus("dismiss", tx.focus_visible());
        tx.instant();
    }
    fn dismiss(&mut self, tx: &mut Tx) {
        if let Some(layer) = self.layer.take() {
            tx.focus(
                match layer {
                    Layer::Menu(m) => m.anchor(),
                    Layer::Dialog(d) => d.anchor(),
                },
                tx.focus_visible(),
            );
            tx.instant();
        }
    }
    fn selected(&self, menu: Menu) -> Option<usize> {
        match menu {
            Menu::Profile => Some(self.state.active),
            Menu::Selection => Some(self.state.selection),
            Menu::Shortcut => Some(self.state.shortcut),
            Menu::Theme => Theme::ALL.iter().position(|v| *v == self.appearance.theme),
            Menu::Pause => None,
        }
    }
    fn choose(&mut self, menu: Menu, index: usize, tx: &mut Tx) {
        if self.layer != Some(Layer::Menu(menu)) {
            return;
        }
        self.dismiss(tx);
        match menu {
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
            Menu::Profile => {
                self.state.active = index;
                self.browsing = index;
            }
            Menu::Selection => self.state.selection = index,
            Menu::Shortcut => self.state.shortcut = index,
            Menu::Theme => self.appearance.theme = Theme::ALL[index],
        }
    }
    fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if (self.page == Page::Apps && self.search.is_composing())
            || event.mods.alt
            || event.mods.shift
        {
            return false;
        }
        if self.layer.is_some() {
            return false;
        }
        if let Some(page) = Page::ALL
            .into_iter()
            .enumerate()
            .find_map(|(i, p)| event.is_command((b'1' + i as u8) as char).then_some(p))
        {
            self.go(page, tx);
            return true;
        }
        if self.page == Page::Apps && event.is_command('f') {
            tx.focus("search", true);
            return true;
        }
        if event.key == Key::Escape && self.page == Page::Apps && !self.search.text.is_empty() {
            self.search = TextEdit::default();
            tx.focus("search", false);
            return true;
        }
        false
    }
    fn poll(&mut self, _: f64, tx: &mut Tx) -> bool {
        self.state.pause.refresh(Instant::now(), tx)
    }
}

fn application(appearance: Appearance) -> App<Center> {
    let mut spec = AppSpec::without_init("Aura Translation · Preview", INITIAL, view::render);
    spec.min_size = Some(MIN);
    spec.poll = Some(Center::poll);
    spec.with_state(Center::new(appearance))
        .args(vec![])
        .titlebar(Titlebar::new(style::HEADER))
        .cpu_first(CpuFirst::Only)
        .on_key_capture(Center::key)
        .on_ready(|_| eprintln!("AURA_CENTER_READY"))
}
#[cfg(feature = "standalone")]
pub fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    let appearance = Appearance::parse(args)?;
    rune::set_app_icon(MARK)?;
    rune::orderly_exit();
    application(appearance)
        .try_run()
        .map_err(|_| "Management preview failed".into())
}
