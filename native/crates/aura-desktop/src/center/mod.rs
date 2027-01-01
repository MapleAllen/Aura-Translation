//! The five-page preview is in memory. The explicit profile editor binds the
//! development store separately and never starts translation or desktop events.
mod apps;
mod archive;
#[cfg(feature = "standalone")]
mod connection;
mod controls;
mod edit;
mod history;
pub(crate) mod icons;
mod live;
mod overview;
mod pages;
mod preferences;
mod profile_view;
pub(crate) mod recovery;
mod rules;
mod store;
mod style;
#[cfg(test)]
mod tests;
#[cfg(feature = "standalone-package")]
mod updates;
mod view;
pub(crate) use view::logo;

use edit::{Draft, Next, Source};
pub(crate) use live::{Effect, Link, Message};
use rune::{App, AppSpec, CloseResponse, CpuFirst, Key, KeyEvent, TextEdit, Titlebar, Tx};
use std::time::{Duration, Instant};
pub(crate) use store::Book;

const INITIAL: (f32, f32) = (1040., 716.);
const MIN: (f32, f32) = (740., 530.);
pub(crate) const MARK: &[u8] = include_bytes!("../../../../../static/aura-mark.png");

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
    #[cfg(any(feature = "standalone", test))]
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
    #[cfg(feature = "standalone")]
    Connection(connection::List),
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
    Setting(preferences::Field),
    RecordStatus,
    LanguagePair,
}
impl Menu {
    fn anchor(self) -> String {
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
    fn label(self) -> &'static str {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialog {
    #[cfg(feature = "standalone-package")]
    Install,
    Record(preferences::Field),
    #[cfg(feature = "standalone")]
    Connection(connection::Action),
    Sample,
    Clipboard,
    Help,
    Reset,
    Unsaved(Next),
    Delete,
    Activate,
    Rule(rules::Edit),
    Setting(preferences::Field, usize),
    History(archive::Action),
    Reroute(usize),
}
impl Dialog {
    fn anchor(self) -> &'static str {
        match self {
            #[cfg(feature = "standalone-package")]
            Self::Install => "install-update",
            Self::Record(_) => "shortcut",
            #[cfg(feature = "standalone")]
            Self::Connection(_) => "connection-save",
            Self::Sample => "sample",
            Self::Clipboard => "clipboard",
            Self::Help => "help",
            Self::Reset => "reset",
            Self::Unsaved(_) => "profile-name",
            Self::Delete => "delete",
            Self::Activate => "activate",
            Self::Rule(_) => "search",
            Self::Setting(..) => "settings",
            Self::History(archive::Action::Delete(_)) => "delete-record",
            Self::History(archive::Action::Repair) => "repair-history",
            Self::History(_) => "clear-history",
            Self::Reroute(_) => "retranslate",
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
        from: "English",
        to: "Chinese",
        instruction: "用自然、简洁的表达，保留原文的语气。",
        original: "The first light of morning filtered through the pines, turning the mist above the lake a soft gold.",
        result: "晨光穿过松林，给湖面上的薄雾染上了一层淡淡的金色。",
    },
    Profile {
        name: "学术论文",
        from: "Chinese",
        to: "English",
        instruction: "使用正式书面语，保留引用和公式。",
        original: "研究结果表明，睡眠质量与长期记忆密切相关。",
        result: "The findings suggest a close association between sleep quality and long-term memory.",
    },
    Profile {
        name: "软件开发",
        from: "Japanese",
        to: "Chinese",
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
    managed: bool,
    active: usize,
    selection: usize,
    shortcut: usize,
    clipboard: bool,
    rules: rules::Summary,
    pause: Pause,
    service_paused: bool,
}
impl Default for Preview {
    fn default() -> Self {
        Self {
            managed: false,
            active: 0,
            selection: 0,
            shortcut: 0,
            clipboard: false,
            rules: rules::Summary::default(),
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
        } else if (!self.managed || !self.rules.default_on) && self.rules.allowed() == 0 {
            Status::NoApps
        } else {
            Status::Ready
        }
    }
}

struct Center {
    #[cfg(feature = "standalone-package")]
    update: updates::State,
    #[cfg(feature = "standalone")]
    connection: Option<Box<connection::Form>>,
    appearance: Appearance,
    state: Preview,
    page: Page,
    layer: Option<Layer>,
    recorded: Option<String>,
    browsing: usize,
    entries: Vec<store::Entry>,
    draft: Draft,
    glossary: bool,
    source: Source,
    saving: Option<Next>,
    notice: Option<(&'static str, bool)>,
    history: usize,
    recent: history::Recent,
    managed: bool,
    listening: bool,
    local_session: bool,
    conflict: bool,
    input_conflict: bool,
    host_error: bool,
    request: u64,
    registry: aura_runtime::request::CancellationRegistry,
    settings: preferences::Settings,
    search: TextEdit,
    filter: usize,
}
impl Center {
    fn has_update(&self) -> bool {
        #[cfg(feature = "standalone-package")]
        return self.update.version().is_some();
        #[cfg(not(feature = "standalone-package"))]
        false
    }
    fn new(appearance: Appearance, source: Source, data: store::Snapshot) -> Self {
        let page = if !matches!(source, Source::Examples(_)) && !data.managed {
            Page::Profiles
        } else {
            Page::Overview
        };
        let mut center = Self {
            #[cfg(feature = "standalone-package")]
            update: Default::default(),
            #[cfg(feature = "standalone")]
            connection: None,
            appearance,
            state: Preview {
                managed: data.managed,
                active: data.active,
                rules: data.rules,
                ..Preview::default()
            },
            page,
            layer: None,
            recorded: None,
            browsing: data.selected,
            draft: Draft::existing(&data.entries[data.selected].fields),
            glossary: false,
            entries: data.entries,
            source,
            saving: None,
            notice: None,
            history: 0,
            recent: history::Recent::default(),
            managed: data.managed,
            listening: false,
            local_session: false,
            conflict: false,
            input_conflict: false,
            host_error: false,
            request: 0,
            registry: Default::default(),
            settings: data.settings,
            search: TextEdit::default(),
            filter: 0,
        };
        if center.managed {
            center.reflect_settings();
        }
        center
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
    fn go(&mut self, page: Page, tx: &mut Tx) {
        #[cfg(feature = "standalone")]
        if self.connection.is_some() && page == self.page {
            return self.leave(Next::Stay, tx);
        }
        if self.layer.is_some() || !self.has_page(page) || self.page == page {
            return;
        }
        self.leave(Next::Page(page), tx)
    }
    fn has_page(&self, page: Page) -> bool {
        !self.persistent() || matches!(page, Page::Profiles | Page::Apps) || self.managed
    }
    fn open_menu(&mut self, menu: Menu, tx: &mut Tx) {
        if self.composing() || self.saving.is_some() {
            return;
        }
        self.layer = Some(Layer::Menu(menu));
        let selected = self.selected(menu).unwrap_or(0);
        tx.focus(format!("choice-{selected}"), tx.focus_visible());
        tx.instant();
    }
    fn dialog(&mut self, dialog: Dialog, tx: &mut Tx) {
        if self.composing() || self.saving.is_some() {
            return;
        }
        self.layer = Some(Layer::Dialog(dialog));
        tx.focus("dismiss", tx.focus_visible());
        tx.instant();
    }
    fn dismiss(&mut self, tx: &mut Tx) {
        if let Some(layer) = self.layer.take() {
            if matches!(layer, Layer::Dialog(Dialog::Rule(_))) {
                self.notice = None;
            }
            tx.focus(
                match layer {
                    Layer::Menu(m) => m.anchor(),
                    Layer::Dialog(Dialog::Rule(edit)) => edit.anchor(),
                    Layer::Dialog(Dialog::Setting(f, _) | Dialog::Record(f)) => {
                        self.setting_anchor(f)
                    }
                    Layer::Dialog(d) => d.anchor().into(),
                },
                tx.focus_visible(),
            );
            tx.instant();
        }
    }
    fn selected(&self, menu: Menu) -> Option<usize> {
        match menu {
            #[cfg(feature = "standalone")]
            Menu::Connection(list) => self.connection.as_ref()?.selected(list),
            Menu::Profile => Some(self.state.active),
            Menu::Selection => Some(self.state.selection),
            Menu::Shortcut if self.managed => self.settings.selected(preferences::Field::Shortcut),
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
    fn choose(&mut self, menu: Menu, index: usize, tx: &mut Tx) {
        if self.layer != Some(Layer::Menu(menu)) {
            return;
        }
        self.dismiss(tx);
        if self.managed {
            use preferences::Field;
            let field = match menu {
                Menu::Theme => Some(Field::Theme),
                Menu::Pause => Some(Field::Pause),
                Menu::Shortcut => Some(Field::Shortcut),
                Menu::Selection => Some(Field::Selection),
                _ => None,
            };
            if let Some(field) = field {
                self.change_setting(field, index, tx);
                return;
            }
        }
        match menu {
            #[cfg(feature = "standalone")]
            Menu::Connection(list) => {
                if let Some(form) = &mut self.connection {
                    form.choose(list, index);
                    self.notice = None;
                }
            }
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
                self.activate(index, tx);
            }
            Menu::From | Menu::To => {
                let code = self.language_options(menu)[index].0;
                self.draft.set_language(menu, code);
                self.notice = None;
            }
            Menu::Selection => self.state.selection = index,
            Menu::Shortcut => self.state.shortcut = index,
            Menu::Theme => self.appearance.theme = Theme::ALL[index],
            Menu::Setting(f) => self.change_setting(f, index, tx),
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
    fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.saving.is_some() {
            return true;
        }
        if matches!(self.layer, Some(Layer::Dialog(Dialog::Record(_)))) {
            if matches!(event.key, Key::Escape | Key::Tab | Key::Enter) {
                return false;
            }
            if !tx.key_repeat() {
                self.recorded = crate::triggers::capture(event);
            }
            return true;
        }
        if self.composing() || event.mods.alt || event.mods.shift {
            return false;
        }
        if self.layer.is_some() {
            return false;
        }
        #[cfg(feature = "standalone")]
        if self.connection.is_some() {
            if event.key == Key::Escape {
                self.leave(Next::Stay, tx);
                return true;
            }
            if event.is_command('s') {
                self.connection_action(connection::Action::Save(Next::Stay), tx);
                return true;
            }
        }
        if self.page == Page::Profiles {
            if event.is_command('s') {
                if self.dirty() {
                    self.save(Next::Stay, tx)
                }
                return true;
            }
            if event.is_command('n') {
                self.leave(Next::New, tx);
                return true;
            }
            if event.key == Key::Escape && self.dirty() {
                self.leave(Next::Stay, tx);
                return true;
            }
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
        if self.page == Page::History {
            if event.is_command('f') {
                tx.focus("history-search", true);
                return true;
            }
            if event.key == Key::Escape && !self.recent.query.text.is_empty() {
                self.recent.query = TextEdit::default();
                self.filter_history(tx);
                tx.focus("history-search", false);
                return true;
            }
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

#[cfg(any(feature = "standalone", test))]
fn application(appearance: Appearance) -> App<Center> {
    build(Center::new_examples(appearance))
}
fn build(center: Center) -> App<Center> {
    let title = if cfg!(feature = "dsh-package") {
        "Aura Translation · DeepSeek Harness"
    } else if cfg!(feature = "standalone-package") {
        "Aura Translation"
    } else if center.managed {
        "Aura Translation · Management (Native Dev)"
    } else if center.persistent() {
        "Aura Translation · Profiles & Apps (Native Dev)"
    } else {
        "Aura Translation · Preview"
    };
    let mut spec = AppSpec::without_init(title, INITIAL, view::render);
    spec.min_size = Some(MIN);
    spec.poll = Some(Center::poll);
    spec.with_state(center)
        .args(vec![])
        .titlebar(Titlebar::new(style::HEADER))
        .cpu_first(CpuFirst::Only)
        .on_key_capture(Center::key)
        .on_close_request(Center::close_request)
        .on_ready(|_| eprintln!("AURA_CENTER_READY"))
}
#[cfg(feature = "standalone")]
pub enum Mode {
    Preview,
    Profiles,
}
#[cfg(feature = "standalone")]
pub fn run(args: impl Iterator<Item = String>, mode: Mode) -> Result<(), String> {
    let appearance = Appearance::parse(args)?;
    rune::set_app_icon(MARK)?;
    rune::orderly_exit();
    if !matches!(mode, Mode::Preview) {
        let _lock = crate::Instance::claim()
            .map_err(crate::startup::message)?
            .ok_or("Aura is already running.")?;
        aura_runtime::RuntimeScope::NativeDev.bind()?;
        let mut book = store::Book::open().map_err(crate::startup::message)?;
        let (send, rx) = std::sync::mpsc::channel();
        let app = build(Center::new(
            appearance,
            Source::Development(send.clone()),
            book.snapshot(),
        ));
        let handle = app.handle();
        let worker = std::thread::Builder::new()
            .name("aura-management".into())
            .spawn(move || {
                while let Ok(Some(change)) = rx.recv() {
                    if matches!(change, store::Change::History(archive::Action::Leave)) {
                        book.forget_history();
                        continue;
                    }
                    let result = book.apply(change);
                    handle.update(move |s, tx| s.saved(result, tx));
                }
            })
            .map_err(|_| "Cannot start profile storage")?;
        let result = app.try_run();
        let _ = send.send(None);
        worker.join().map_err(|_| "Profile storage stopped")?;
        return result.map_err(|_| "Profile management failed".into());
    }
    application(appearance)
        .try_run()
        .map_err(|_| "Management preview failed".into())
}
