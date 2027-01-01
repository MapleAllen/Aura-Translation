//! The listener and gesture history live only for a monitoring session.
//! UI commands, hotkeys and shutdown interrupt even the longest idle wait.
use super::{Desktop, Event, menu};
use crate::selection::Gestures;
use aura_runtime::windows_events::Events;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Monitor {
    listener: Option<Events>,
    changes: u64,
    gestures: Gestures,
    #[cfg(feature = "standalone-package")]
    next_check: Option<Instant>,
}

pub(super) fn listen(desktop: &mut Desktop, events: Receiver<Event>) {
    let mut monitor = Monitor::default();
    loop {
        #[cfg(feature = "standalone-package")]
        monitor.schedule_update(desktop);
        if desktop.options.prefs.paused && !desktop.service.config.desktop.paused() {
            desktop.options.prefs.paused = false;
            desktop.tray.set_menu(menu(desktop.options));
            desktop.windows.preferences(desktop.options.prefs);
        }
        let enabled =
            desktop.service.permitted() && !desktop.options.prefs.paused && !desktop.editor_open;
        if !monitor.observe_clipboard(desktop, enabled) {
            break;
        }
        match events.recv_timeout(monitor.period(desktop, enabled)) {
            Ok(Event::Wake) => monitor.clipboard_event(desktop),
            Ok(event) => {
                // This worker can start before app.try_run() has attached the
                // Win32 shortcut backend. Started is sent by Rune's event loop.
                // Restore both chords before acknowledging the host's hello.
                if matches!(event, Event::Started) {
                    desktop.sync_shortcuts();
                }
                if !desktop.handle(event) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    desktop.dismiss(true);
}

impl Monitor {
    #[cfg(feature = "standalone-package")]
    fn schedule_update(&mut self, desktop: &Desktop) {
        if !desktop.service.config.desktop.check_updates {
            self.next_check = None;
        } else if self.next_check.is_none_or(|when| Instant::now() >= when) {
            self.next_check = Some(Instant::now() + Duration::from_secs(86400));
            if let Some(center) = &desktop.center {
                center.automatic_update();
            }
        }
    }

    fn observe_clipboard(&mut self, desktop: &mut Desktop, enabled: bool) -> bool {
        let loopback = desktop.options.port.is_some();
        if !enabled || (!desktop.options.prefs.clipboard && !loopback) {
            if self.listener.take().is_some() {
                desktop.clipboard.reset();
            }
        } else if self.listener.is_none() {
            let wake = desktop.send.clone();
            let (started, initialized) = mpsc::sync_channel(1);
            let (events, _) = Events::start(move || {
                let _ = started.try_send(());
                let _ = wake.send(Event::Wake);
            });
            if initialized.recv_timeout(Duration::from_secs(2)).is_err() || !events.active() {
                if loopback {
                    eprintln!("AURA_MANUAL_LISTENER_FAILED");
                    return false;
                }
                if let Some(center) = &desktop.center {
                    center.clipboard_failed();
                }
            }
            self.changes = events.changes();
            self.listener = Some(events);
            desktop.clipboard_changed(false);
        }
        true
    }

    fn clipboard_event(&mut self, desktop: &mut Desktop) {
        if let Some(listener) = &self.listener
            && listener.active()
        {
            let next = listener.changes();
            desktop.clipboard_changed(self.changes != next);
            self.changes = next;
        }
    }

    fn period(&mut self, desktop: &mut Desktop, enabled: bool) -> Duration {
        if desktop.options.fixture.is_some() {
            if let Some(panel) = desktop.session.loading(Instant::now()) {
                desktop.windows.present(panel);
            }
            return if desktop.session.panel().is_some() {
                Duration::from_millis(40)
            } else {
                Duration::from_secs(1)
            };
        }
        let prefs = &desktop.service.config.desktop;
        let selection = matches!(prefs.selection.as_str(), "icon" | "modifier" | "instant");
        if !enabled
            || (!selection && !desktop.session.pending() && desktop.session.panel().is_none())
        {
            self.gestures = Gestures::default();
            return idle_wait(
                desktop.options.prefs.paused,
                prefs.paused_until,
                aura_runtime::desktop::now(),
            );
        }
        if let Some(input) = self.gestures.sample(desktop.options.source_pid) {
            desktop.input(input);
        }
        desktop.watch();
        self.gestures
            .period(desktop.session.pending() || desktop.session.panel().is_some())
    }
}

fn idle_wait(paused: bool, deadline: u64, now: u64) -> Duration {
    // No need to wake every second while paused indefinitely. A finite pause
    // should still expire at the next displayed second, even after a resume.
    Duration::from_secs(if paused {
        deadline.saturating_sub(now).clamp(1, 30)
    } else {
        30
    })
}

#[test]
fn tray_idle_wait_bounds_temporary_pauses_and_avoids_per_second_indefinite_wakes() {
    assert_eq!(idle_wait(true, 602, 600).as_secs(), 2);
    assert_eq!(idle_wait(true, 599, 600).as_secs(), 1);
    assert_eq!(idle_wait(true, u64::MAX, 600).as_secs(), 30);
    assert_eq!(idle_wait(false, 0, 600).as_secs(), 30);
}
