//! Single owner for selection tickets, desktop permissions and request lifetime.
use crate::editor::{self, Command};
use crate::triggers::{self, Clipboard, KEYS, Shortcut};
use crate::workload::{self, mark};
use crate::{
    Action, Event, Options,
    mock::{self, Stream},
    overlay::Windows,
    selection::{self, Gestures, Input, Purpose, Reader, Reading},
    session::Session,
};
use aura_runtime::{
    selection::win32,
    windows_events::{Events, quiet},
};
use rune::{Tray, TrayItem};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

pub fn menu(options: Options) -> Vec<TrayItem> {
    let p = options.prefs;
    if options.fixture.is_some() || options.dormant {
        return vec![TrayItem::action("exit", p.text("退出"))];
    }
    let mut items = vec![TrayItem::action("editor", p.text("翻译窗口"))];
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
        TrayItem::Separator,
        TrayItem::action("exit", p.text("退出")),
    ]);
    if p.mock {
        items.insert(1, TrayItem::check("long", p.text("长模拟译文"), p.long));
    }
    if p.conflict {
        items.insert(1, TrayItem::action("retry-key", p.text("快捷键冲突")));
    }
    if p.display_failed {
        items.insert(
            1,
            TrayItem::action("acknowledge", p.text("无法显示翻译窗口")),
        );
    }
    items
}

struct Desktop {
    editor_open: bool,
    clipboard: Clipboard,
    keys: Shortcut,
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
    fn open_editor(&mut self) {
        self.dismiss(true);
        self.editor_open = true;
        self.clipboard.reset();
        if self.options.editor_check {
            self.windows.app.show()
        } else {
            self.windows.app.open();
        }
    }

    fn editor(&mut self, cmd: Command) -> bool {
        let app = &self.windows.app;
        match cmd {
            Command::Submit(q) => {
                let key = q.key;
                let request = if self.editor_open
                    && (!self.options.editor_check || q.draft.text == editor::benchmark::source())
                {
                    self.service.editor_start(q, self.send.clone())
                } else {
                    Err("本次翻译已被取消或替换。".into())
                };
                if let Err(err) = request {
                    app.update(move |s, tx| s.complete(key, String::new(), Err(err), false, tx));
                }
            }
            Command::Cancel(key) => self.service.editor_cancel(key),
            Command::Chunk(key, buffer) => app.update(move |s, _| s.chunk(key, buffer)),
            Command::Retry(key, n) => app.update(move |s, _| s.retry(key, n)),
            Command::Complete(key, target, result) => {
                if let Some(warning) = self.service.editor_finish(key, &result) {
                    app.update(move |s, tx| s.complete(key, target, result, warning, tx));
                }
            }
            Command::History(revision, action) => {
                let result = self.service.editor_history(action);
                app.update(move |s, _| s.listed(revision, result));
            }
            Command::Save(epoch, draft) => {
                let result = self.service.editor_save(draft.as_ref());
                app.update(move |s, tx| s.saved(epoch, result, tx));
            }
            Command::Placement(placement) => self.service.editor_place(&placement),
            Command::Copy(epoch, text) => {
                if self.options.editor_check || self.clipboard.writing || !self.editor_open {
                    app.update(move |s, tx| s.copied(epoch, false, tx));
                } else {
                    self.clipboard.writing = true;
                    self.clipboard.reset();
                    let send = self.send.clone();
                    thread::spawn(move || {
                        let ok = rune::clipboard::clipboard_write_formats(
                            rune::ClipboardOffer::new().text(text),
                        )
                        .is_ok();
                        let _ = send.send(Command::Copied(epoch, ok).into());
                    });
                }
            }
            Command::Copied(epoch, ok) => {
                self.clipboard.writing = false;
                app.update(move |s, tx| s.copied(epoch, ok, tx));
                self.clipboard_changed(false);
            }
            Command::Closed => {
                self.editor_open = false;
                self.clipboard.reset();
                self.clipboard_changed(false);
            }
            Command::OpenFailed => {
                self.editor_open = false;
                self.options.prefs.display_failed = true;
                self.tray.set_menu(menu(self.options));
                if self.options.editor && self.options.port.is_some() {
                    return false;
                }
            }
            Command::Quit => return false,
        }
        true
    }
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

    fn input(&mut self, event: Input) {
        match event {
            Input::Outside => self.dismiss(false),
            Input::Escape => self.dismiss(true),
            Input::Select(target) => {
                let prefs = &self.service.config.desktop;
                let trigger = prefs.trigger(&target.source.id);
                if trigger == "off"
                    || !self.service.current()
                    || quiet()
                    || (trigger == "modifier" && !win32::modifier(&prefs.modifier))
                {
                    return;
                }
                let id = self.session.begin(target.clone());
                self.immediate = (trigger != "icon").then_some(id);
                if !self.reader.request(id, target, Purpose::Detect) {
                    self.dismiss(false);
                }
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
                if !self.session.confirm(id, read.text.ok(), Instant::now()) {
                    return;
                }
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
                    let text = mock::sample(&panel.source, self.options.prefs.long);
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
                        &panel.source,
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
        } else if self
            .reader
            .request(ticket.id, ticket.target.clone(), Purpose::Refresh)
        {
            self.checking = Some(ticket.id);
        }
    }

    fn clipboard_changed(&mut self, changed: bool) {
        if self.options.editor {
            return;
        }
        let config = &self.service.config;
        if let Some((target, sequence)) = self.clipboard.observe(
            !self.editor_open && config.clipboard_monitor_enabled(),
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
            self.reader
                .request(id, target, Purpose::Clipboard(sequence));
        }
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
        self.tray.set_menu(menu(self.options));
    }

    fn preference(&mut self, id: &str) {
        if self.options.editor && !matches!(id, "theme" | "lang" | "acknowledge") {
            return;
        }
        let p = &mut self.options.prefs;
        match id {
            "theme" => p.dark = !p.dark,
            "lang" => p.english = !p.english,
            "long" => p.long = !p.long,
            "acknowledge" => p.display_failed = false,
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

    fn handle(&mut self, event: Event) -> bool {
        if (self.options.fixture.is_some() || self.options.dormant)
            && matches!(&event,Event::Menu(id) if id!="exit")
        {
            return true;
        }
        if self.options.fixture.is_some() && matches!(event, Event::Control(..) | Event::Hotkey(_))
        {
            return true;
        }
        match event {
            Event::Editor(cmd) => return self.editor(*cmd),
            Event::DisplayFailed(id) => {
                if self.session.panel().is_some_and(|p| p.token == id) {
                    mark("error", id);
                    self.options.prefs.display_failed = true;
                    self.tray.set_menu(menu(self.options));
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
                if self.options.editor {
                    self.open_editor();
                    if self.options.editor_check {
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
                self.session.confirm(id, Some(text), Instant::now());
            }
            Event::Wake => {}
            Event::Hotkey(generation) => {
                if self.editor_open && generation == self.keys.generation {
                    self.windows.app.open();
                } else if generation == self.keys.generation
                    && self.service.current()
                    && !self.options.prefs.paused
                    && let Some(target) =
                        triggers::target(&self.service.config, self.options.source_pid)
                {
                    self.dismiss(false);
                    let id = self.session.begin(target.clone());
                    self.reader.request(id, target, Purpose::Hotkey);
                }
            }
            Event::Menu(id) if id == "editor" => self.open_editor(),
            Event::Menu(id) if id == "exit" && self.editor_open => {
                self.windows.app.open();
                self.windows.app.update(|s, tx| s.request_exit(tx));
            }
            Event::Menu(id) if id == "exit" => return false,
            Event::Menu(id) => self.preference(&id),
            Event::Read(r) => self.read(r),
            Event::Accept(token) => {
                if let Some(target) = self.session.accept(token) {
                    self.windows.clear_icon();
                    self.checking = None;
                    if !self.reader.request(token, target, Purpose::Confirm) {
                        self.dismiss(false);
                    }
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
                    Action::Theme => self.preference("theme"),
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
) {
    let mut desktop = Desktop {
        editor_open: false,
        keys: Shortcut::default(),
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
    // Explicit editor launches never register desktop hooks, clipboard listeners
    // or global shortcuts, even when the development profile enables them.
    if options.editor {
        while let Ok(event) = events.recv() {
            if !desktop.handle(event) {
                break;
            }
        }
        let _ = desktop.service.runtime.shutdown();
        desktop.windows.quit();
        return;
    }
    let wake = desktop.send.clone();
    let (started, initialized) = std::sync::mpsc::sync_channel(1);
    let (listener, _foreground) = Events::start(move || {
        let _ = started.try_send(());
        let _ = wake.send(Event::Wake);
    });
    if initialized.recv_timeout(Duration::from_secs(2)).is_err() || !listener.active() {
        if options.port.is_some() && options.fixture.is_none() {
            eprintln!("AURA_MANUAL_LISTENER_FAILED");
        }
        desktop.windows.quit();
        return;
    }
    let mut changes = listener.changes();
    if !desktop.service.config.hotkey.is_empty() {
        desktop.shortcut(&desktop.service.config.hotkey.clone());
    }
    desktop.clipboard_changed(false);
    let mut gestures = Gestures::default();
    loop {
        if desktop.options.prefs.paused && !desktop.service.config.desktop.paused() {
            desktop.preference("pause");
        }
        let period = if desktop.options.fixture.is_some() || desktop.options.dormant {
            if let Some(panel) = desktop.session.loading(Instant::now()) {
                desktop.windows.present(panel);
            }
            if desktop.session.panel().is_some() {
                Duration::from_millis(40)
            } else {
                Duration::from_secs(1)
            }
        } else if desktop.options.prefs.paused || desktop.editor_open {
            gestures = Gestures::default();
            Duration::from_secs(1)
        } else {
            if let Some(input) = gestures.sample(desktop.options.source_pid) {
                desktop.input(input);
            }
            desktop.watch();
            gestures.period(desktop.session.pending() || desktop.session.panel().is_some())
        };
        match events.recv_timeout(period) {
            Ok(event) => {
                if matches!(event, Event::Wake) {
                    let next = listener.changes();
                    desktop.clipboard_changed(changes != next);
                    changes = next;
                }
                if !desktop.handle(event) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    desktop.dismiss(true);
    listener.stop();
    let _ = desktop.service.runtime.shutdown();
    desktop.windows.quit();
}
