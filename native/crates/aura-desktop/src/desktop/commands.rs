//! Apply management and input window commands on the desktop worker.
use super::{Desktop, menu};
use crate::{
    Event,
    center::Effect,
    editor::{self, Command},
    mock::{self, Stream},
    triggers::{Binding, KEYS},
};
use std::thread;

pub(super) enum Management<'a> {
    Window(crate::center::Message),
    Tray(&'a str),
}

impl Desktop {
    pub(super) fn open_center(&mut self) {
        if let Some(center) = &self.center {
            self.center_open = true;
            center.open();
        }
    }
    pub(super) fn exit(&mut self) -> bool {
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
    pub(super) fn manage(&mut self, operation: Management<'_>) -> bool {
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
    pub(super) fn open_editor(&mut self) {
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

    pub(super) fn editor(&mut self, cmd: Command) -> bool {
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
}
