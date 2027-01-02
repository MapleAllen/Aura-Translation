//! The desktop worker owns both the settings transaction and the runtime.
//! The secondary Rune window only sends explicit edits and history row indices.
use super::{preferences::Field, store::Change, *};
use crate::triggers::Binding;
use crate::{Event, Options, editor, service::Service};
use aura_runtime::{
    ReplayDestination,
    request::{CancelSignal, RegisteredTranslation},
    translate::StreamCompletion,
};
use std::sync::{Arc, mpsc::Sender};
#[cfg(test)]
mod tests;

pub(crate) struct Message(Operation);
enum Operation {
    #[cfg(feature = "standalone-package")]
    Update(
        Option<Box<aura_runtime::updates::Offer>>,
        CancelSignal,
        u64,
        bool,
    ),
    #[cfg(feature = "standalone")]
    InspectService(String),
    #[cfg(feature = "standalone")]
    Check(Box<connection::Submission>, bool, CancelSignal, u64),
    Apply(Change),
    Replay(usize, bool, RegisteredTranslation, CancelSignal),
    Copy(String),
    Closed {
        failed: bool,
    },
    Quit,
}
impl Message {
    #[cfg(feature = "standalone-package")]
    pub(super) fn update(
        offer: Option<Box<aura_runtime::updates::Offer>>,
        signal: CancelSignal,
        id: u64,
        automatic: bool,
    ) -> Event {
        Self::event(Operation::Update(offer, signal, id, automatic))
    }
    #[cfg(feature = "standalone")]
    pub(super) fn inspect_service(id: String) -> Event {
        Self::event(Operation::InspectService(id))
    }
    #[cfg(feature = "standalone")]
    pub(super) fn check(
        submission: connection::Submission,
        sample: bool,
        signal: CancelSignal,
        id: u64,
    ) -> Event {
        Self::event(Operation::Check(Box::new(submission), sample, signal, id))
    }
    fn event(op: Operation) -> Event {
        Event::Center(Box::new(Self(op)))
    }
    pub(super) fn change(change: Change) -> Event {
        Self::event(Operation::Apply(change))
    }
    pub(super) fn replay(
        i: usize,
        confirmed: bool,
        r: RegisteredTranslation,
        signal: CancelSignal,
    ) -> Event {
        Self::event(Operation::Replay(i, confirmed, r, signal))
    }
    pub(super) fn copy(text: String) -> Event {
        Self::event(Operation::Copy(text))
    }
    pub(super) fn quit() -> Event {
        Self::event(Operation::Quit)
    }
}

#[derive(PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    Copied,
    Settings,
    Appearance,
    Closed { failed: bool },
    Quit,
}
pub(crate) struct Link {
    book: Book,
    window: rune::AppHandle<Center>,
    send: Sender<Event>,
    #[cfg(feature = "dsh-companion")]
    authorization: u64,
}
impl Link {
    pub fn attach(
        app: &mut App<editor::Editor>,
        book: Book,
        opts: Options,
        send: Sender<Event>,
    ) -> Self {
        let appearance = Appearance {
            theme: if opts.prefs.system {
                Theme::System
            } else if opts.prefs.dark {
                Theme::Dark
            } else {
                Theme::Light
            },
            english: opts.prefs.english,
        };
        let mut state = Center::new(appearance, Source::Live(send.clone()), book.snapshot());
        state.listening = !opts.manage;
        state.local_session = !opts.remote && !state.settings.host;
        let center = build(state)
            .windowless()
            .release_gpu_when_closed()
            .on_close(|s, _| {
                #[cfg(feature = "standalone-package")]
                s.update.cancel();
                #[cfg(feature = "standalone")]
                {
                    s.connection = None;
                }
                if s.page == Page::History {
                    s.leave_history();
                }
                s.page = Page::Overview;
                s.layer = None;
                s.notice = None;
                s.search = Default::default();
                if let Source::Live(send) = &s.source {
                    let _ = send.send(Message::event(Operation::Closed { failed: false }));
                }
            })
            .on_open_failed(|s, _, _| {
                if let Source::Live(send) = &s.source {
                    let _ = send.send(Message::event(Operation::Closed { failed: true }));
                }
            });
        let (window, _) = app.window(rune::WindowSpec::from_app("management", center));
        Self {
            book,
            window,
            send,
            #[cfg(feature = "dsh-companion")]
            authorization: 0,
        }
    }
    pub fn open(&self) {
        self.window.open();
    }
    #[cfg(feature = "standalone-package")]
    pub fn automatic_update(&self) {
        self.window.update(|s, _| {
            if s.settings.auto_update && s.update.version().is_none() {
                s.start_update(true);
            }
        });
    }
    #[cfg(feature = "standalone-package")]
    pub fn install_failed(&self, msg: &'static str) {
        self.window.update(move |s, _| {
            s.saving = None;
            s.notice = Some((msg, true));
        });
    }
    pub fn request_exit(&self) {
        self.window.update(|s, tx| {
            #[cfg(feature = "standalone")]
            if let Some(f) = &mut s.connection {
                f.pending = None;
            }
            if s.dirty() {
                s.layer = None;
                s.leave(Next::Quit, tx);
            } else if s.saving.is_none() && !s.composing() {
                s.quit();
            }
        });
    }
    pub fn conflicts(&self, prefs: crate::Preferences) {
        self.window.update(move |s, _| {
            s.conflict = prefs.conflict;
            s.input_conflict = prefs.input_conflict;
        });
    }
    pub fn clipboard_failed(&self) {
        self.window
            .update(|s, _| s.notice = Some(("无法监听剪贴板，请重新开启复制后翻译。", true)));
    }
    #[cfg(feature = "dsh-companion")]
    pub fn authorization(&mut self, service: &Service) {
        self.authorization += 1;
        let epoch = self.authorization;
        self.window.update(|s, _| s.host_error = false);
        if service.permitted() {
            let send = self.send.clone();
            if service
                .runtime
                .probe_host(service.config.clone(), move |ok| {
                    let _ = send.send(Event::Probed(epoch, ok));
                })
                .is_err()
            {
                self.probed(epoch, false);
            }
        }
    }
    #[cfg(feature = "dsh-companion")]
    pub fn probed(&self, epoch: u64, ok: bool) {
        if epoch == self.authorization {
            self.window.update(move |s, _| s.host_error = !ok);
        }
    }
    pub fn tray(&mut self, id: &str, prefs: crate::Preferences, service: &mut Service) -> Effect {
        let (field, value) = match id {
            "pause" => (Field::Pause, if prefs.paused { 3 } else { 2 }),
            "light" | "dark" => (Field::Theme, usize::from(id == "light")),
            "lang" => (Field::Language, usize::from(!prefs.english)),
            _ => return Effect::None,
        };
        let (result, effect) = self.apply(service, Change::Setting(field, value));
        if result.is_err() {
            self.open();
        }
        self.window.update(move |s, _| match result {
            Ok(data) => {
                s.settings = data.settings;
                s.reflect_settings();
                s.reflect_appearance(field);
                s.notice = data.warning.map(|msg| (msg, true));
            }
            Err(msg) => s.notice = Some((msg, true)),
        });
        effect
    }
    fn apply(&mut self, service: &mut Service, change: Change) -> (store::Outcome, Effect) {
        #[cfg(feature = "standalone-package")]
        let reset_updates = matches!(change, Change::Setting(Field::AutoUpdate, 0))
            || matches!(
                &change,
                Change::Connection(submission) if !submission.inactive && !submission.storage_only()
            );
        let (result, effect) = match change {
            #[cfg(feature = "standalone-package")]
            Change::Setting(Field::Login, _) => (self.book.apply(change), Effect::None),
            Change::Setting(Field::Theme | Field::Language, _) => (
                service.save_appearance(&mut self.book, |book| book.apply(change)),
                Effect::Appearance,
            ),
            Change::History(archive::Action::Copy(_)) => (self.book.apply(change), Effect::Copied),
            Change::History(_) | Change::Apps(rules::Request::Add(_) | rules::Request::Refresh) => {
                (self.book.apply(change), Effect::None)
            }
            _ => {
                let result = self.book.apply(change);
                service.synchronize(&self.book);
                (result, Effect::Settings)
            }
        };
        let effect = if result.is_ok() { effect } else { Effect::None };
        #[cfg(feature = "standalone-package")]
        if result.is_ok() && reset_updates {
            self.window.update(|s, _| s.update = Default::default());
        }
        (result, effect)
    }
    pub fn handle(
        &mut self,
        message: Message,
        service: &mut Service,
        mut register: impl FnMut(Binding, &str) -> Result<(), ()>,
    ) -> Effect {
        let change = match message.0 {
            #[cfg(feature = "standalone-package")]
            Operation::Update(offer, signal, id, automatic) => {
                let window = self.window.clone();
                let result = self.book.check_revision().and_then(|_| {
                    if !preferences::login_available()
                        || (automatic && (!service.config.desktop.check_updates || offer.is_some()))
                    {
                        return Err("无法检查更新，请稍后重试。");
                    }
                    service.runtime.update(
                        env!("AURA_VERSION"),
                        service.config.desktop.proxy.clone(),
                        offer.map(|v| *v),
                        signal,
                        move |response| {
                            window.update(move |s, _| s.update.finish(id, response));
                        },
                    )
                });
                if let Err(error) = result {
                    self.window
                        .update(move |s, _| s.update.finish(id, Err(error)));
                }
                return Effect::None;
            }
            #[cfg(feature = "standalone")]
            Operation::InspectService(id) => {
                let result = self.book.inspect_service(&id);
                self.window
                    .update(move |s, tx| s.inspected_service(result, tx));
                return Effect::None;
            }
            #[cfg(feature = "standalone")]
            Operation::Check(submission, sample, signal, id) => {
                let window = self.window.clone();
                let action = if sample {
                    connection::Action::Sample
                } else {
                    connection::Action::Discover
                };
                let result =
                    self.book
                        .prepare_connection(*submission, action)
                        .and_then(|(draft, saved)| {
                            service.check_connection(draft, saved, sample, signal, move |result| {
                                window.update(move |s, _| s.checked(id, result));
                            })
                        });
                if let Err(msg) = result {
                    self.window.update(move |s, _| s.checked(id, Err(msg)));
                }
                return Effect::None;
            }
            Operation::Closed { failed } => return Effect::Closed { failed },
            Operation::Quit => return Effect::Quit,
            Operation::Apply(Change::History(archive::Action::Leave)) => {
                self.book.forget_history();
                service.release_history();
                return Effect::None;
            }
            Operation::Apply(change) => change,
            Operation::Copy(text) => {
                let result = rune::clipboard::clipboard_write_formats(
                    rune::ClipboardOffer::new().text(text),
                )
                .map(|_| {
                    let mut data = self.book.snapshot();
                    data.history = Some(Default::default());
                    data
                })
                .map_err(|_| "复制失败");
                self.window.update(move |s, tx| s.saved(result, tx));
                return Effect::Copied;
            }
            Operation::Replay(i, confirmed, registration, signal) => {
                let id = registration.request_id;
                if let Err(err) = start(
                    &self.book,
                    service,
                    i,
                    confirmed,
                    registration,
                    signal,
                    self.send.clone(),
                ) {
                    self.complete(id, Err(err.into()), false);
                }
                return Effect::None;
            }
        };
        let shortcut = match change {
            Change::Shortcut(Field::Shortcut, ref key) => Some((Binding::Selection, key.as_str())),
            Change::Shortcut(Field::InputKey, ref key) => Some((Binding::Input, key.as_str())),
            Change::Setting(Field::Shortcut, i) => preferences::SHORTCUTS
                .get(i)
                .map(|&key| (Binding::Selection, key)),
            Change::Setting(Field::InputKey, i) => crate::triggers::INPUT_KEYS
                .get(i)
                .map(|&key| (Binding::Input, key)),
            _ => None,
        };
        if let Some((binding, key)) = shortcut
            && register(binding, key).is_err()
        {
            aura_runtime::diagnostics::record(aura_runtime::diagnostics::Code::Hotkey);
            self.window
                .update(|s, tx| s.saved(Err("快捷键冲突，请选择其他组合。"), tx));
            return Effect::None;
        }
        let binding = shortcut.map(|(binding, _)| binding);
        let (result, effect) = self.apply(service, change);
        if result.is_err()
            && let Some(binding) = binding
        {
            let old = match binding {
                Binding::Selection => &service.config.hotkey,
                Binding::Input => &service.config.desktop.manual_hotkey,
            };
            let _ = register(binding, old);
        }
        self.window.update(move |s, tx| s.saved(result, tx));
        effect
    }
    pub fn chunk(&self, id: u64, buffer: crate::service::Buffer) {
        self.window.update(move |s, _| {
            let chunk = std::mem::take(&mut *buffer.lock().unwrap());
            if s.recent.running == Some(id)
                && let Some(text) = &mut s.recent.translation
            {
                text.push_str(&chunk);
            }
        });
    }
    pub fn complete(&self, id: u64, result: Result<StreamCompletion, String>, warning: bool) {
        self.window
            .update(move |s, tx| s.replayed(id, result, warning, tx));
    }
}

fn start(
    book: &Book,
    service: &mut Service,
    i: usize,
    confirmed: bool,
    registration: RegisteredTranslation,
    signal: CancelSignal,
    send: Sender<Event>,
) -> Result<(), &'static str> {
    let entry = book.replay(i, confirmed)?;
    let cfg = &service.config;
    if !service.permitted() {
        return Err("请先在概览中允许账号翻译。");
    }
    let submission = editor::Submission {
        key: editor::Key::history(registration.request_id),
        registration,
        signal,
        draft: aura_runtime::editor::Draft {
            profile: cfg.active_profile_id.clone(),
            source: cfg.source_lang.clone(),
            target: cfg.target_lang.clone(),
            text: entry.source_text.clone(),
        },
        approved: ReplayDestination::from_config(cfg),
        replay: Some(editor::Replay {
            entry: Arc::new(editor::preview(entry)),
            original: false,
        }),
    };
    service
        .editor_start(submission, send)
        .map_err(|msg| match msg.as_str() {
            archive::STALE => archive::STALE,
            "仅在本机翻译已阻止此服务" => "仅在本机翻译已阻止此服务",
            _ => "无法重译，请检查当前方案和服务授权。",
        })
}
impl Center {
    pub(super) fn quit(&self) {
        if let Source::Live(send) = &self.source {
            let _ = send.send(Message::quit());
        }
    }
    pub(super) fn replayed(
        &mut self,
        id: u64,
        result: Result<StreamCompletion, String>,
        warning: bool,
        tx: &mut Tx,
    ) {
        if self.recent.running != Some(id) {
            return;
        }
        self.recent.running = None;
        self.recent.translation = None;
        self.notice = match result {
            Ok(done) if !done.cancelled && !done.translated_text.is_empty() => {
                self.host_error = false;
                self.recent.translation = Some(done.translated_text);
                warning.then_some(("译文未能保存到历史记录。", true))
            }
            Err(err) => Some((
                match err.as_str() {
                    archive::STALE => archive::STALE,
                    "请先在概览中允许账号翻译。" => "请先在概览中允许账号翻译。",
                    "仅在本机翻译已阻止此服务" => "仅在本机翻译已阻止此服务",
                    "无法重译，请检查当前方案和服务授权。" => {
                        "无法重译，请检查当前方案和服务授权。"
                    }
                    _ if self.settings.host => "Harness 翻译失败，请检查登录状态、账号余额和网络。",
                    _ => "翻译失败。",
                },
                true,
            )),
            _ => Some(("本次翻译已被取消或替换。", true)),
        };
        if self.notice.is_none() && self.settings.records() && self.layer.is_none() {
            self.history_action(archive::Action::AfterReplay(self.history), tx);
        }
        tx.focus("retranslate", tx.focus_visible());
    }
}
