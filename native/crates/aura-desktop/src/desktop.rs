//! Single owner for selection tickets, desktop permissions and request lifetime.
mod commands;
mod monitor;
mod tray;
pub use tray::menu;

use crate::center::Link;
use crate::editor;
use crate::triggers::{self, Binding, Clipboard, Shortcut};
use crate::workload::{self, mark};
use crate::{
    Action, Event, Options,
    mock::{self, Stream},
    overlay::Windows,
    selection::{self, Input, Purpose, Reader, Reading, Target},
    session::Session,
};
use aura_runtime::{selection::win32, windows_events::quiet};
use commands::Management;
use rune::Tray;
use std::{
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

struct Desktop {
    center: Option<Link>,
    center_open: bool,
    editor_open: bool,
    clipboard: Clipboard,
    keys: Shortcut,
    input_key: Shortcut,
    immediate: Option<u64>,
    origin: Option<(u64, Purpose)>,
    service: crate::service::Service,
    windows: Windows,
    tray: Tray,
    options: Options,
    send: Sender<Event>,
    reader: Reader,
    session: Session,
    stream: Option<Stream>,
    checking: Option<u64>,
    last_check: Instant,
}

impl Desktop {
    fn dismiss(&mut self, force: bool) {
        if self.session.pending() {
            self.windows.clear_icon();
        }
        self.reader.cancel();
        self.checking = None;
        self.session.dismiss(force);
        if self.session.panel().is_none() {
            self.service.cancel();
            self.stream = None;
            self.windows.clear_panel();
        }
    }

    fn request_read(&mut self, id: u64, target: Target, purpose: Purpose) {
        // The user may have changed the files between offering an icon and
        // accepting it. Refreshes also need permission to sample again.
        if !self.service.current()
            || !self
                .reader
                .request(id, target, purpose, &self.service.config)
        {
            self.dismiss(false);
            return;
        }
        self.checking = (purpose == Purpose::Refresh).then_some(id);
    }

    fn input(&mut self, event: Input) {
        match event {
            Input::Outside => self.dismiss(false),
            Input::Escape => self.dismiss(true),
            Input::Select(target) => {
                let prefs = &self.service.config.desktop;
                let trigger = prefs.trigger(&target.source.id);
                if trigger == "off"
                    || quiet()
                    || (trigger == "modifier" && !win32::modifier(&prefs.modifier))
                {
                    return;
                }
                let id = self.session.begin(target.clone());
                self.immediate = (trigger != "icon").then_some(id);
                self.request_read(id, target, Purpose::Detect);
            }
        }
    }

    fn read(&mut self, read: Reading) {
        if self.options.prefs.paused {
            return;
        }
        let id = read.id;
        match read.purpose {
            Purpose::Detect => {
                if let Some(point) = self.session.offer(id, read.text.ok().as_deref()) {
                    self.last_check = Instant::now();
                    if self.immediate == Some(id) {
                        self.handle(Event::Accept(id));
                    } else {
                        self.windows.offer(id, point);
                    }
                }
            }
            Purpose::Hotkey | Purpose::Clipboard(_) | Purpose::Confirm => {
                if read.purpose != Purpose::Confirm
                    && (self.session.offer(id, read.text.as_deref().ok()).is_none()
                        || self.session.accept(id).is_none())
                {
                    return;
                }
                let source = read.text.ok();
                if !self.session.confirm(id, source.as_deref(), Instant::now()) {
                    return;
                }
                let source = source.expect("confirmed text");
                self.origin = Some((id, read.purpose));
                if quiet()
                    || matches!(read.purpose,Purpose::Clipboard(seq) if !self.options.prefs.clipboard || rune::clipboard::revision()!=Some(seq))
                {
                    self.dismiss(true);
                    return;
                }
                let panel = self.session.panel().expect("confirmed selection");
                if panel.pinned {
                    self.windows.rebind_pinned(id);
                }
                if self.options.prefs.mock {
                    let text = mock::sample(&source, self.options.prefs.long);
                    self.stream = Some(Stream::start(
                        self.send.clone(),
                        id,
                        text,
                        self.options.delay,
                    ));
                } else {
                    let target = self.session.target().unwrap().clone();
                    if let Err(reason) = self.service.start(
                        id,
                        &source,
                        &target,
                        read.purpose,
                        panel.pinned,
                        self.send.clone(),
                    ) {
                        self.handle(Event::Complete(id, Err(reason)));
                    }
                }
                self.last_check = Instant::now();
            }
            Purpose::Refresh => {
                if self.checking == Some(id) {
                    self.checking = None
                }
                if !self.session.still_valid(id, read.text.ok().as_deref()) {
                    self.dismiss(false);
                }
            }
        }
    }

    fn watch(&mut self) {
        if let Some(p) = self.session.loading(Instant::now()) {
            self.windows.present(p);
        }
        let Some(ticket) = self.session.monitored() else {
            return;
        };
        if self.last_check.elapsed() < Duration::from_millis(260) || self.checking.is_some() {
            return;
        }
        self.last_check = Instant::now();
        if !selection::focused(&ticket.target) {
            self.dismiss(false);
        } else if self.origin.is_some_and(|(id, p)| {
            id == ticket.id && matches!(p, Purpose::Clipboard(_) | Purpose::Hotkey)
        }) {
            // Clipboard permission never grants UIA selection access.
        } else {
            self.request_read(ticket.id, ticket.target.clone(), Purpose::Refresh);
        }
    }

    fn clipboard_changed(&mut self, changed: bool) {
        if self.options.editor || self.options.manage {
            return;
        }
        let config = &self.service.config;
        if let Some((target, sequence)) = self.clipboard.observe(
            self.service.permitted() && !self.editor_open && config.clipboard_monitor_enabled(),
            changed,
            || {
                self.service
                    .current()
                    .then(|| triggers::target(config, self.options.source_pid))
                    .flatten()
            },
            rune::clipboard::revision,
        ) {
            self.dismiss(false);
            let id = self.session.begin(target.clone());
            self.request_read(id, target, Purpose::Clipboard(sequence));
        }
    }

    fn handle(&mut self, event: Event) -> bool {
        if (self.options.fixture.is_some() || self.options.sdk_idle)
            && matches!(&event, Event::Menu(id) if id != "exit")
        {
            return true;
        }
        if self.options.fixture.is_some() && matches!(event, Event::Control(..) | Event::Hotkey(..))
        {
            return true;
        }
        match event {
            Event::Center(op) => return self.manage(Management::Window(*op)),
            #[cfg(feature = "dsh-companion")]
            Event::Probed(epoch, ok) => {
                if let Some(link) = &self.center {
                    link.probed(epoch, ok);
                }
            }
            Event::Editor(cmd) => return self.editor(*cmd),
            Event::DisplayFailed(id) => {
                if self.session.panel().is_some_and(|p| p.token == id) {
                    mark("error", id);
                    self.display_failed();
                    self.dismiss(true);
                }
            }
            Event::Started => {
                #[cfg(feature = "dsh-companion")]
                if aura_runtime::host::ready().is_err() {
                    return false;
                }
                // The loopback launcher waits for the event loop, tray and
                // Windows listeners. Keep this separate from DSH stdout.
                if self.options.port.is_some()
                    && self.options.fixture.is_none()
                    && !self.options.editor
                {
                    eprintln!("AURA_MANUAL_READY");
                }
                mark("ready", 0);
                if self.options.manage
                    || self.options.launch == Some("center")
                    || self.options.companion && !self.service.config.setup_completed
                {
                    self.open_center();
                }
                if self.options.launch == Some("editor") {
                    self.open_editor();
                }
                if self.options.editor {
                    self.open_editor();
                    if !crate::PACKAGED && self.options.editor_check {
                        editor::benchmark::start(self.windows.app.clone());
                    }
                }
                if let Some(hold) = self.options.fixture {
                    #[cfg(feature = "dsh-companion")]
                    if self
                        .service
                        .runtime
                        .probe_host(self.service.config.clone(), |ok| {
                            mark(if ok { "probe" } else { "error" }, 0)
                        })
                        .is_err()
                    {
                        return false;
                    }
                    workload::schedule(self.send.clone(), hold);
                }
            }
            Event::Exercise(action) => {
                if self.options.fixture.is_none() {
                    return false;
                }
                self.dismiss(true);
                if action == 5 {
                    self.windows.app.update_if(|_, _| {
                        mark("hidden", 0);
                        false
                    });
                    return true;
                }
                let id = self.session.begin(selection::Target {
                    source: crate::shared::Source::unbound(),
                    point: crate::shared::CursorAnchor { x: 240., y: 60. },
                });
                mark("submit", id);
                let Ok(text) = self.service.exercise(id, self.send.clone()) else {
                    mark("error", id);
                    return false;
                };
                self.session.offer(id, Some(&text));
                self.session.accept(id);
                self.session.confirm(id, Some(&text), Instant::now());
            }
            Event::Wake => {}
            Event::Hotkey(Binding::Input, generation) => {
                if generation == self.input_key.generation
                    && self.service.current()
                    && self.service.permitted()
                    && !self.service.config.desktop.manual_hotkey.is_empty()
                {
                    self.open_editor();
                }
            }
            Event::Hotkey(Binding::Selection, generation) => {
                if !self.editor_open
                    && generation == self.keys.generation
                    && self.service.current()
                    && self.service.permitted()
                    && !self.options.prefs.paused
                    && let Some(target) =
                        triggers::target(&self.service.config, self.options.source_pid)
                {
                    self.dismiss(false);
                    let id = self.session.begin(target.clone());
                    self.request_read(id, target, Purpose::Hotkey);
                }
            }
            Event::Menu(id) if matches!(id.as_str(), "center" | "shortcut-conflict") => {
                self.open_center()
            }
            Event::Menu(id) if id == "editor" && !self.service.permitted() => self.open_center(),
            Event::Menu(id) if id == "editor" && !self.options.manage => self.open_editor(),
            Event::Menu(id) if id == "exit" && self.center_open => {
                let link = self.center.as_ref().unwrap();
                link.open();
                link.request_exit();
            }
            Event::Menu(id) if id == "exit" => return self.exit(),
            Event::Menu(id) => self.preference(&id),
            Event::Read(r) => self.read(r),
            Event::Accept(token) => {
                if let Some(target) = self.session.accept(token) {
                    self.windows.clear_icon();
                    self.request_read(token, target, Purpose::Confirm);
                }
            }
            Event::Chunk(part) => {
                if let Some(p) = self.session.chunk(part) {
                    if p.done {
                        self.stream = None;
                    }
                    self.windows.present(p);
                }
            }
            Event::Delta(id, buffer) => {
                mark("chunk", id);
                let part = std::mem::take(&mut *buffer.lock().unwrap());
                if let Some(p) = self.session.update(id, |p| {
                    p.output.push_str(&part);
                    p.retry = None;
                }) {
                    self.windows.present(p);
                }
            }
            Event::Retry(id, attempt) => {
                if let Some(p) = self.session.update(id, |p| p.retry = Some(attempt)) {
                    self.windows.present(p)
                }
            }
            Event::Complete(id, result) => {
                if !self.session.panel().is_some_and(|p| p.token == id) {
                    return true;
                }
                if workload::active() {
                    let valid = result.as_ref().is_ok_and(|v| {
                        !v.cancelled
                            && v.usage.as_ref().is_some_and(|u| u.total_tokens == 9)
                            && v.translated_text
                                == "原生翻译。".repeat(if id == 1 { 72 } else { 12 })
                    });
                    mark(if valid { "done" } else { "error" }, id);
                }
                let warning = self.service.finish(id, &result);
                if let Some(p) = self.session.update(id, |p| {
                    p.retry = None;
                    match result {
                        Ok(done) if !done.cancelled => {
                            p.output = done.translated_text;
                            p.done = true;
                            p.warning = warning;
                        }
                        Ok(_) => p.error = Some("本次翻译已被取消或替换。".into()),
                        Err(message) => p.error = Some(message),
                    }
                }) {
                    self.windows.present(p)
                }
            }
            Event::Control(id, action) => {
                if !self.session.panel().is_some_and(|p| p.token == id) {
                    return true;
                }
                match action {
                    Action::Edit => {
                        if self
                            .session
                            .panel()
                            .is_some_and(|p| p.manual && (p.done || p.error.is_some()))
                        {
                            self.open_editor();
                        }
                    }
                    Action::Theme(dark) => self.preference(if dark { "dark" } else { "light" }),
                    Action::Pin => {
                        if let Some(p) = self.session.pin(id) {
                            self.windows.present(p);
                        }
                    }
                    Action::Close => {
                        if self.session.close(id) {
                            self.service.cancel();
                            if !self.session.pending() {
                                self.reader.cancel();
                                self.checking = None;
                            }
                            self.stream = None;
                            self.windows.clear_panel();
                            if self.options.input {
                                return false;
                            }
                        }
                    }
                    Action::Copy => {
                        if !self.clipboard.writing
                            && let Some(text) = self.session.copy(id).map(str::to_owned)
                        {
                            self.clipboard.writing = true;
                            self.clipboard.reset();
                            let send = self.send.clone();
                            thread::spawn(move || {
                                let offer = rune::ClipboardOffer::new().text(text);
                                let ok = rune::clipboard::clipboard_write_formats(offer).is_ok();
                                let _ = send.send(Event::Copied(id, ok));
                            });
                        }
                    }
                }
            }
            Event::Copied(id, ok) => {
                self.clipboard.writing = false;
                self.clipboard_changed(false);
                if self.session.copy(id).is_some() {
                    self.windows.feedback(id, ok);
                }
            }
            #[cfg(feature = "standalone-package")]
            Event::Install(installer) => {
                // Compact input can retain an unsaved draft after being hidden.
                let send = self.send.clone();
                self.windows.app.update_if(move |s, _| {
                    let _ = send.send(Event::ReviewedInstall(installer, !s.dirty()));
                    false
                });
            }
            #[cfg(feature = "standalone-package")]
            Event::ReviewedInstall(installer, clean) => {
                let Some(link) = &self.center else {
                    return true;
                };
                if !clean || self.editor_open {
                    link.install_failed("请先保存并关闭手动输入窗口，再尝试安装。");
                    self.open_editor();
                } else if !self.center_open || !self.service.current() {
                    link.install_failed("记录或配置已变更，请取消后重试。");
                } else if let Err(msg) = installer.launch(&self.service.config.desktop.proxy) {
                    link.install_failed(msg);
                } else {
                    return false;
                }
            }
            Event::Shutdown => return false,
        }
        true
    }
}

pub fn run(
    windows: Windows,
    tray: Tray,
    options: Options,
    send: Sender<Event>,
    events: Receiver<Event>,
    service: crate::service::Service,
    center: Option<Link>,
) {
    let mut desktop = Desktop {
        center,
        center_open: false,
        editor_open: false,
        keys: Shortcut::default(),
        input_key: Shortcut::input(),
        clipboard: Clipboard::default(),
        immediate: None,
        origin: None,
        service,
        windows,
        tray,
        options,
        reader: Reader::new(send.clone()),
        send,
        session: Session::default(),
        stream: None,
        checking: None,
        last_check: Instant::now(),
    };
    // Explicit editor and management launches never register desktop hooks, clipboard listeners
    // or global shortcuts, even when the development profile enables them.
    if options.editor || options.manage || options.sdk_idle {
        while let Ok(event) = events.recv() {
            if !desktop.handle(event) {
                break;
            }
        }
    } else {
        monitor::listen(&mut desktop, events);
    }
    let _ = desktop.service.runtime.shutdown();
    desktop.windows.quit();
}
