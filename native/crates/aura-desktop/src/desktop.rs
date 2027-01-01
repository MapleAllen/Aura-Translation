//! Single owner for selection tickets, desktop permissions and request lifetime.
use crate::center::{Effect, Link};
use crate::editor::{self, Command};
use crate::triggers::{self, Binding, Clipboard, KEYS, Shortcut};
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

enum Management<'a> {
    Window(crate::center::Message),
    Tray(&'a str),
}

pub fn menu(options: Options) -> Vec<TrayItem> {
    let p = options.prefs;
    if options.fixture.is_some() || options.sdk_idle {
        return vec![TrayItem::action("exit", p.text("退出"))];
    }
    if options.managed() {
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
        items.extend([
            TrayItem::Separator,
            TrayItem::action("exit", p.text("退出")),
        ]);
        return items;
    }
    let mut items = vec![TrayItem::action(
        "editor",
        p.text(if options.editor && !options.input {
            "翻译窗口"
        } else {
            "手动输入"
        }),
    )];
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
    fn open_center(&mut self) {
        if let Some(center) = &self.center {
            self.center_open = true;
            center.open();
        }
    }
    fn exit(&mut self) -> bool {
        if self.editor_open {
            self.windows.app.open();
            self.windows.app.update(|s, tx| s.request_exit(tx));
            return true;
        }
        if self.options.managed() && !self.options.manage {
            let send = self.send.clone();
            self.windows.app.update_if(move |s, _| {
                let _ = send.send(if s.dirty() {
                    Command::ConfirmQuit.into()
                } else {
                    Event::Shutdown
                });
                false
            });
            return true;
        }
        false
    }
    fn manage(&mut self, operation: Management<'_>) -> bool {
        let Some(link) = self.center.as_mut() else {
            return true;
        };
        let permitted = self.service.permitted();
        let was_local = self.service.config.desktop.local_only;
        let prefs = &mut self.options.prefs;
        let effect = match operation {
            Management::Window(message) => {
                link.handle(message, &mut self.service, |binding, key| {
                    if self.options.manage || !permitted {
                        return Ok(());
                    }
                    match binding {
                        Binding::Selection => {
                            self.keys
                                .change(&self.windows.app, self.send.clone(), key)?;
                            prefs.shortcut = KEYS.iter().position(|v| *v == key);
                            prefs.conflict = false;
                        }
                        Binding::Input => {
                            self.input_key
                                .change(&self.windows.app, self.send.clone(), key)?;
                            prefs.input_conflict = false;
                        }
                    }
                    Ok(())
                })
            }
            Management::Tray(id) => link.tray(id, *prefs, &mut self.service),
        };
        match effect {
            Effect::Closed => {
                self.center_open = false;
                return !self.options.manage;
            }
            Effect::Quit => return self.exit(),
            Effect::Copied => {
                self.clipboard.reset();
                self.clipboard_changed(false);
            }
            Effect::None => {}
            Effect::Settings | Effect::Appearance => {
                prefs.read(&self.service.config);
                link.conflicts(*prefs);
                if effect == Effect::Settings {
                    let choices = self.service.choices();
                    let active = self.service.config.active_profile_id.clone();
                    let records = self.service.config.desktop.records(false);
                    self.windows
                        .app
                        .update(move |s, _| s.configure(choices, active, records));
                    if (permitted && !self.service.permitted()
                        || !was_local && self.service.config.desktop.local_only)
                        && let Some(key) = self.service.stop_manual()
                    {
                        let err = Err(if self.service.scope.host() {
                            "账号翻译已暂停"
                        } else {
                            "仅在本机翻译已阻止此服务"
                        }
                        .into());
                        if let Some(id) = key.history_id() {
                            link.complete(id, err, false);
                        } else {
                            self.windows.app.update(move |s, tx| {
                                s.complete(key, String::new(), err, false, tx)
                            });
                        }
                    }
                    #[cfg(feature = "dsh-companion")]
                    if permitted != self.service.permitted() {
                        link.authorization(&self.service);
                        let key = if permitted {
                            String::new()
                        } else {
                            self.service.config.hotkey.clone()
                        };
                        self.shortcut(&key);
                        self.sync_input_key();
                    }
                    self.dismiss(true);
                    self.clipboard.reset();
                    self.clipboard_changed(false);
                }
                self.windows.preferences(self.options.prefs);
                self.tray.set_menu(menu(self.options));
            }
        }
        true
    }
    fn open_editor(&mut self) {
        self.dismiss(true);
        self.editor_open = true;
        self.clipboard.reset();
        if self.options.editor_check {
            self.windows.app.show()
        } else {
            self.windows.app.open();
            self.windows.app.update(|s, tx| s.focus_input(tx));
        }
    }

    fn editor(&mut self, cmd: Command) -> bool {
        let app = &self.windows.app;
        match cmd {
            Command::Manual(draft, approved, at) => {
                if !self.editor_open || self.options.editor && !self.options.input {
                    return true;
                }
                let id = self.session.manual(at);
                let result = if self.options.prefs.mock {
                    self.stream = Some(Stream::start(
                        self.send.clone(),
                        id,
                        mock::sample(&draft.text, self.options.prefs.long),
                        self.options.delay,
                    ));
                    Ok(())
                } else {
                    self.service.manual(id, draft, &approved, self.send.clone())
                };
                let accepted = result.is_ok();
                app.update(move |s, tx| s.submitted(result, tx));
                if accepted {
                    self.editor_open = false;
                    self.clipboard.reset();
                    app.hide();
                    self.windows.present(self.session.panel().unwrap().clone());
                } else {
                    self.session.close(id);
                }
            }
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
            Command::Chunk(key, buffer) => {
                if let Some(id) = key.history_id()
                    && let Some(center) = &self.center
                {
                    center.chunk(id, buffer);
                } else {
                    app.update(move |s, _| s.chunk(key, buffer));
                }
            }
            Command::Retry(key, n) => {
                if key.history_id().is_none() {
                    app.update(move |s, _| s.retry(key, n));
                }
            }
            Command::Complete(key, target, result) => {
                if let Some(warning) = self.service.editor_finish(key, &result) {
                    if let Some(id) = key.history_id()
                        && let Some(center) = &self.center
                    {
                        center.complete(id, result, warning);
                    } else {
                        app.update(move |s, tx| s.complete(key, target, result, warning, tx));
                    }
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
                if self.options.input {
                    return false;
                }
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
            Command::ConfirmQuit => {
                self.open_editor();
                self.windows.app.update(|s, tx| s.request_exit(tx));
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
                if !self
                    .reader
                    .request(id, target, Purpose::Detect, &self.service.config)
                {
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
        } else if self.reader.request(
            ticket.id,
            ticket.target.clone(),
            Purpose::Refresh,
            &self.service.config,
        ) {
            self.checking = Some(ticket.id);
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
            self.reader.request(
                id,
                target,
                Purpose::Clipboard(sequence),
                &self.service.config,
            );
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
        if let Some(center) = &self.center {
            center.conflicts(*p);
        }
        self.tray.set_menu(menu(self.options));
    }
    fn sync_input_key(&mut self) {
        let saved = self.service.config.desktop.manual_hotkey.as_str();
        let key = if self.service.permitted() && triggers::INPUT_KEYS.contains(&saved) {
            saved
        } else {
            ""
        };
        self.options.prefs.input_conflict = self
            .input_key
            .change(&self.windows.app, self.send.clone(), key)
            .is_err();
        if let Some(center) = &self.center {
            center.conflicts(self.options.prefs);
        }
        self.tray.set_menu(menu(self.options));
    }

    fn preference(&mut self, id: &str) {
        if self.center.is_some() {
            self.manage(Management::Tray(id));
            return;
        }
        if self.options.editor && !matches!(id, "theme" | "dark" | "light" | "lang" | "acknowledge")
        {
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
        if (self.options.fixture.is_some() || self.options.sdk_idle)
            && matches!(&event,Event::Menu(id) if id!="exit")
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
                    self.reader
                        .request(id, target, Purpose::Hotkey, &self.service.config);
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
                    self.checking = None;
                    if !self
                        .reader
                        .request(token, target, Purpose::Confirm, &self.service.config)
                    {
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
        let _ = desktop.service.runtime.shutdown();
        desktop.windows.quit();
        return;
    }
    let mut listener: Option<Events> = None;
    let mut changes = 0;
    if desktop.service.permitted() && !desktop.service.config.hotkey.is_empty() {
        desktop.shortcut(&desktop.service.config.hotkey.clone());
    }
    if desktop.service.permitted() && !desktop.service.config.desktop.manual_hotkey.is_empty() {
        desktop.sync_input_key();
    }
    let mut gestures = Gestures::default();
    #[cfg(feature = "standalone-package")]
    let mut next_check: Option<Instant> = None;
    loop {
        #[cfg(feature = "standalone-package")]
        if !desktop.service.config.desktop.check_updates {
            next_check = None;
        } else if next_check.is_none_or(|when| Instant::now() >= when) {
            next_check = Some(Instant::now() + Duration::from_secs(86400));
            if let Some(center) = &desktop.center {
                center.automatic_update();
            }
        }
        if desktop.options.prefs.paused && !desktop.service.config.desktop.paused() {
            // Expiry is already persisted as a timestamp; no disk write is needed.
            desktop.options.prefs.paused = false;
            desktop.tray.set_menu(menu(desktop.options));
            desktop.windows.preferences(desktop.options.prefs);
        }
        let monitoring =
            desktop.service.permitted() && !desktop.options.prefs.paused && !desktop.editor_open;
        // A disabled clipboard trigger needs neither a Windows listener nor a
        // foreground hook. Keep the explicit loopback listener test unchanged.
        let observe = monitoring && (desktop.options.prefs.clipboard || options.port.is_some());
        if observe && listener.is_none() {
            let wake = desktop.send.clone();
            let (started, initialized) = std::sync::mpsc::sync_channel(1);
            let (events, _) = Events::start(move || {
                let _ = started.try_send(());
                let _ = wake.send(Event::Wake);
            });
            if initialized.recv_timeout(Duration::from_secs(2)).is_err() || !events.active() {
                if options.port.is_some() {
                    eprintln!("AURA_MANUAL_LISTENER_FAILED");
                    break;
                }
                if let Some(center) = &desktop.center {
                    center.clipboard_failed();
                }
            }
            changes = events.changes();
            listener = Some(events);
            desktop.clipboard_changed(false);
        } else if !observe && listener.take().is_some() {
            desktop.clipboard.reset();
        }
        let period = if desktop.options.fixture.is_some() {
            if let Some(panel) = desktop.session.loading(Instant::now()) {
                desktop.windows.present(panel);
            }
            if desktop.session.panel().is_some() {
                Duration::from_millis(40)
            } else {
                Duration::from_secs(1)
            }
        } else if !monitoring {
            gestures = Gestures::default();
            Duration::from_secs(if desktop.options.prefs.paused { 1 } else { 30 })
        } else if !matches!(
            desktop.service.config.desktop.selection.as_str(),
            "icon" | "modifier" | "instant"
        ) && !desktop.session.pending()
            && desktop.session.panel().is_none()
        {
            gestures = Gestures::default();
            Duration::from_secs(30)
        } else {
            if let Some(input) = gestures.sample(desktop.options.source_pid) {
                desktop.input(input);
            }
            desktop.watch();
            gestures.period(desktop.session.pending() || desktop.session.panel().is_some())
        };
        match events.recv_timeout(period) {
            Ok(event) => {
                if matches!(event, Event::Wake)
                    && let Some(listener) = &listener
                    && listener.active()
                {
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
    drop(listener);
    let _ = desktop.service.runtime.shutdown();
    desktop.windows.quit();
}
