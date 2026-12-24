//! The automatic clipboard monitor.
//!
//! Windows and macOS report a clipboard change counter. X11 uses text changes as its baseline.

use std::future::{poll_fn, Future};
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::interaction::{self, ClipboardRunState};
use crate::{
    aura_guard, automatic_clipboard_guard, current_config, AppConfig, ConfigState, DispatchOrigin,
    RuntimeState,
};

/// Clipboard poll cadence while automatic translation is enabled.
const CLIPBOARD_POLL_ENABLED: Duration = Duration::from_millis(275);

/// Idle cadence while automatic translation is disabled. The loop never reads the clipboard in this
/// state; the longer period only reduces how often it re-reads the configuration.
const CLIPBOARD_POLL_DISABLED: Duration = Duration::from_millis(1000);

#[cfg(target_os = "macos")]
fn clipboard_sequence() -> Option<u32> {
    use objc2_app_kit::NSPasteboard;

    Some(NSPasteboard::generalPasteboard().changeCount() as u32)
}

#[cfg(windows)]
fn clipboard_sequence() -> Option<u32> {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

    let sequence = unsafe { GetClipboardSequenceNumber() };
    (sequence != 0).then_some(sequence)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn clipboard_sequence() -> Option<u32> {
    None
}

fn clipboard_text(app: &AppHandle) -> Option<String> {
    app.clipboard()
        .read_text()
        .ok()
        .map(|text| text.trim().to_owned())
}

// A complete edit, profile switch or disable/re-enable can happen between two polls.
// Neither the display mode nor a selection gesture grants clipboard access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CopyAccess {
    editor_resume: u64,
    settings_epoch: u64,
}

impl CopyAccess {
    fn authorized(
        config: &AppConfig,
        (blocked, editor_resume): (bool, u64),
        settings_epoch: u64,
    ) -> Option<Self> {
        (config.clipboard_monitor_enabled() && !blocked).then_some(Self {
            editor_resume,
            settings_epoch,
        })
    }

    fn current(app: &AppHandle) -> Option<Self> {
        let epoch = app
            .state::<crate::selection::SelectionState>()
            .settings_epoch
            .load(Ordering::SeqCst);
        let editor = automatic_clipboard_guard(app);
        Self::authorized(&app.state::<ConfigState>().read().unwrap(), editor, epoch)
    }

    // Source resolution and native permission checks may block. Check again at the
    // actual read boundary and discard a result if permission changed during the read.
    fn observe<T>(self, current: impl Fn() -> Option<Self>, read: impl FnOnce() -> T) -> Option<T> {
        if current() != Some(self) {
            return None;
        }
        let value = read();
        (current() == Some(self)).then_some(value)
    }

    fn matches_copy(self, app: &AppHandle, sequence: Option<u32>) -> bool {
        self.observe(|| Self::current(app), clipboard_sequence) == Some(sequence)
    }

    // X11 uses the editor handoff instead of a native selection token. Window
    // creation and readiness can span a pause or a switch to another profile.
    async fn handoff(
        self,
        current: impl Fn() -> Option<Self>,
        send: impl Future<Output = ()>,
    ) -> bool {
        tokio::pin!(send);
        poll_fn(|cx| {
            if current() != Some(self) {
                return std::task::Poll::Ready(false);
            }
            send.as_mut().poll(cx).map(|()| true)
        })
        .await
    }
}

// Resolve the foreground application before even asking the OS for a change counter.
// A missing counter on a platform that supports it is not permission to fall back to text.
fn begin_tick<S>(
    current: impl Fn() -> Option<CopyAccess>,
    source: impl FnOnce(u64) -> Option<S>,
    counter: impl FnOnce() -> Option<u32>,
) -> Option<(CopyAccess, S, Option<u32>)> {
    let access = current()?;
    let source = source(access.editor_resume)?;
    let sequence = access.observe(current, counter)?;
    if cfg!(any(windows, target_os = "macos")) && sequence.is_none() {
        return None;
    }
    Some((access, source, sequence))
}

#[cfg(target_os = "macos")]
pub(super) fn write_sequence(app: &AppHandle) -> Option<u32> {
    CopyAccess::current(app)?.observe(|| CopyAccess::current(app), clipboard_sequence)?
}

fn sequence_changed(
    state: &mut crate::ClipboardWatcherState,
    sequence: u32,
    baseline: bool,
) -> bool {
    let changed = state.last_sequence.replace(sequence) != Some(sequence);
    if baseline {
        state.last_dispatched_text = None;
    }
    if baseline || (changed && state.suppressed_sequence != Some(sequence)) {
        state.suppressed_sequence = None;
        state.suppressed_texts.clear();
    }
    changed && !baseline
}

/// Starts the clipboard monitor.
pub fn spawn(app: &AppHandle) {
    let app_handle = app.clone();

    tauri::async_runtime::spawn(async move {
        let runtime_state = app_handle.state::<RuntimeState>().inner().clone();
        let config_changed = app_handle
            .state::<std::sync::Arc<tokio::sync::Notify>>()
            .inner()
            .clone();
        let mut resume = interaction::ClipboardResumeState::default();
        // X11 has no change counter. Retain a keyed fingerprint, never a copy of
        // potentially sensitive text from a pause or a rejected observation.
        let fingerprints = RandomState::new();
        let mut last_observed = None;
        let mut previous_access = None;
        #[cfg(target_os = "macos")]
        let mut previous_source = None;
        let state = app_handle.state::<crate::selection::SelectionState>();
        let access_now = || CopyAccess::current(&app_handle);
        #[cfg(windows)]
        let events = app_handle.state::<crate::windows_events::Events>();
        #[cfg(windows)]
        let mut changes = events.changes();
        config_changed.notify_one();

        loop {
            wait_for_tick(&app_handle, &config_changed).await;
            #[cfg(windows)]
            let baseline_only = {
                let before = changes;
                changes = events.changes();
                events.active() && changes == before
            };
            #[cfg(not(windows))]
            let baseline_only = false;

            let generation = state.generation.load(Ordering::SeqCst);
            let Some((access, source, sequence)) = begin_tick(
                access_now,
                |revision| crate::selection::copy_source(&app_handle, revision),
                clipboard_sequence,
            ) else {
                resume.tick(false);
                continue;
            };
            let editor_resume = access.editor_resume;
            if previous_access.replace(access) != Some(access) {
                resume.tick(false);
            }
            // macOS has no reliable pasteboard owner PID.
            #[cfg(target_os = "macos")]
            if previous_source.as_ref() != Some(&source) {
                resume.tick(false);
                previous_source = Some(source.clone());
            }

            let baseline = resume.tick(true) == ClipboardRunState::ResumeBaseline || baseline_only;
            if let Some(counter) = sequence {
                let mut runtime = runtime_state.lock().await;
                if !baseline && runtime.clipboard.last_sequence == sequence {
                    continue;
                }
                if !access.matches_copy(&app_handle, sequence) {
                    if baseline {
                        resume.tick(false);
                    }
                    continue;
                }
                if !sequence_changed(&mut runtime.clipboard, counter, baseline) {
                    continue;
                }
            }

            // Native permission checks and clipboard reads can block, particularly on
            // X11. Keep both off the async executor and outside the shared runtime lock.
            let check = source.clone();
            let app = app_handle.clone();
            let text = tauri::async_runtime::spawn_blocking(move || {
                if CopyAccess::current(&app) != Some(access)
                    || !crate::selection::copy_readable(&check)
                {
                    return None;
                }
                if !access.matches_copy(&app, sequence) {
                    return None;
                }
                #[cfg(not(target_os = "macos"))]
                let text = clipboard_text(&app)?;
                #[cfg(target_os = "macos")]
                let text =
                    crate::selection::verified_macos_copy(&app, &check, editor_resume, || {
                        if !access.matches_copy(&app, sequence) {
                            return None;
                        }
                        clipboard_text(&app)
                    })?;
                access.matches_copy(&app, sequence).then_some(text)
            })
            .await
            .ok()
            .flatten();
            let Some(text) = text else {
                if baseline {
                    resume.tick(false);
                }
                continue;
            };
            if sequence.is_none() {
                let fingerprint = fingerprints.hash_one(&text);
                let unchanged = last_observed.replace(fingerprint) == Some(fingerprint);
                if baseline {
                    let mut runtime = runtime_state.lock().await;
                    runtime.clipboard.last_dispatched_text = None;
                    crate::consume_suppressed_clipboard_text(&mut runtime.clipboard, &text);
                    continue;
                }
                if unchanged {
                    continue;
                }
            }
            let config = current_config(&app_handle);
            if text.is_empty() || text.chars().count() > config.desktop.limit {
                continue;
            }

            let mut runtime = runtime_state.lock().await;
            if !access.matches_copy(&app_handle, sequence) {
                continue;
            }
            let suppressed =
                crate::consume_suppressed_clipboard_text(&mut runtime.clipboard, &text);
            let duplicate = sequence.is_none()
                && runtime.clipboard.last_dispatched_text.as_ref() == Some(&text);

            if interaction::decide_clipboard_tick(suppressed, duplicate)
                != interaction::MonitorAction::Dispatch
            {
                continue;
            }

            drop(runtime);
            if config.aura_guard_enabled {
                if let Some(block) = aura_guard::detect_sensitive_clipboard(&text) {
                    if config.notifications_enabled {
                        crate::emit_aura_guard_blocked(&app_handle, block.reason);
                    }
                    continue;
                }
            }

            if cfg!(any(windows, target_os = "macos")) {
                crate::selection::dispatch_copy(
                    &app_handle,
                    text,
                    source,
                    editor_resume,
                    generation,
                );
                continue;
            }
            let identity = interaction::RequestIdentity::from_config(&text, &config);
            // Preserve clipboard observation order. Only the handoff waits for frontend readiness.
            match crate::prepare_reserved_translation(
                &app_handle,
                identity,
                DispatchOrigin::Automatic(editor_resume),
            )
            .await
            {
                Ok(Some((handoff, ticket))) => {
                    let app_clone = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let id = ticket.id;
                        let send =
                            crate::trigger_translation(app_clone.clone(), handoff, text, ticket);
                        if !access
                            .handoff(|| CopyAccess::current(&app_clone), send)
                            .await
                        {
                            crate::clear_pending_dispatch(&app_clone, id).await;
                        }
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    crate::emit_daemon_error(&app_handle, "request-reservation-failed", err, true);
                }
            }
        }
    });
}

/// Windows waits for a native change, foreground switch, preference update or
/// timed resume. Only platforms without a working listener use the fallback timer.
async fn wait_for_tick(app: &AppHandle, config_changed: &tokio::sync::Notify) {
    let updated = config_changed.notified();
    #[cfg(windows)]
    if app.state::<crate::windows_events::Events>().active() {
        let until = app
            .state::<ConfigState>()
            .read()
            .unwrap()
            .desktop
            .paused_until;
        let seconds = until.saturating_sub(crate::desktop::now());
        if seconds > 0 && until < crate::PAUSE_INDEFINITELY {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(seconds.min(86_400))) => {}
                _ = updated => {}
            }
        } else {
            updated.await;
        }
        return;
    }
    let period = if app
        .state::<ConfigState>()
        .read()
        .unwrap()
        .clipboard_monitor_enabled()
    {
        CLIPBOARD_POLL_ENABLED
    } else {
        CLIPBOARD_POLL_DISABLED
    };

    tokio::select! {
        _ = tokio::time::sleep(period) => {}
        _ = updated => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn selection_alone_never_looks_up_a_copy_source_or_reads_a_counter() {
        let mut config = AppConfig::default();
        for mode in ["aura", "normal"] {
            config.desktop.mode = mode.into();
            for trigger in ["off", "instant", "modifier", "icon"] {
                config.desktop.selection = trigger.into();
                assert_eq!(config.desktop.trigger("reader"), trigger);
                let tick = begin_tick::<()>(
                    || CopyAccess::authorized(&config, (false, 0), 0),
                    |_| panic!("clipboard source lookup without copy permission"),
                    || panic!("clipboard access without copy permission"),
                );
                assert!(tick.is_none());
            }
        }
    }

    #[test]
    fn copy_only_does_not_require_selection_or_bypass_an_app_rule() {
        let mut config = AppConfig {
            aura_mode_enabled: true,
            ..Default::default()
        };
        config.desktop.mode = "normal".into();
        config.desktop.default_on = false;
        config.desktop.rules.insert(
            "reader".into(),
            crate::desktop::Rule {
                enabled: Some(true),
                trigger: "off".into(),
                ..Default::default()
            },
        );
        let access = || CopyAccess::authorized(&config, (false, 4), 2);
        let source = |id| config.desktop.allows(id).then_some(id);
        assert_eq!(config.desktop.trigger("reader"), "off");
        assert!(begin_tick(access, |_| source("blocked"), || panic!("blocked app read")).is_none());
        let (permit, app, counter) = begin_tick(access, |_| source("reader"), || Some(7)).unwrap();
        assert_eq!((permit.editor_resume, app, counter), (4, "reader", Some(7)));
        assert_eq!(permit.observe(access, || "synthetic"), Some("synthetic"));
        assert!(CopyAccess::authorized(&config, (true, 4), 2).is_none());
        config.desktop.paused_until = u64::MAX;
        assert!(CopyAccess::authorized(&config, (false, 4), 2).is_none());
        assert!(config.aura_mode_enabled);
    }

    #[test]
    fn revoked_or_changed_access_cannot_read_or_deliver_pending_copies() {
        let config = AppConfig {
            aura_mode_enabled: true,
            ..Default::default()
        };
        let permit = CopyAccess::authorized(&config, (false, 1), 2).unwrap();
        let current = Cell::new(Some(permit));
        let pending = begin_tick(
            || current.get(),
            |_| {
                current.set(None);
                Some("reader")
            },
            || panic!("access revoked during source lookup"),
        );
        assert!(pending.is_none());
        for changed in [
            None,
            CopyAccess::authorized(&config, (false, 2), 2),
            CopyAccess::authorized(&config, (false, 1), 3),
        ] {
            assert!(permit
                .observe(|| changed, || panic!("stale clipboard read"))
                .is_none());
            current.set(Some(permit));
            let read = permit.observe(
                || current.get(),
                || {
                    current.set(changed);
                    "stale"
                },
            );
            assert!(read.is_none());
        }
    }

    #[test]
    fn macos_write_suppression_expires_even_when_aura_was_overwritten_between_polls() {
        let mut state = crate::ClipboardWatcherState::default();
        let poll = |state: &mut crate::ClipboardWatcherState, n, text| {
            sequence_changed(state, n, false)
                && !crate::consume_suppressed_clipboard_text(state, text)
        };
        assert!(!sequence_changed(&mut state, 1, true));
        crate::queue_suppressed_clipboard_text(&mut state, "X", Some(2));
        assert!(!poll(&mut state, 2, "X"));
        assert!(!poll(&mut state, 2, "X"));
        crate::queue_suppressed_clipboard_text(&mut state, "X", Some(3));
        assert!(poll(&mut state, 4, "Y"));
        assert!(poll(&mut state, 5, "X"), "a new user copy was suppressed");
        assert!(!poll(&mut state, 5, "X"));
        crate::queue_suppressed_clipboard_text(&mut state, "X", Some(6));
        assert!(poll(&mut state, 7, "X"));
        crate::queue_suppressed_clipboard_text(&mut state, "X", Some(8));
        assert!(poll(&mut state, 8, "Y"));
    }

    #[test]
    fn resume_skips_old_contents_and_resets_stale_suppression() {
        let mut state = crate::ClipboardWatcherState {
            last_sequence: Some(6),
            last_dispatched_text: Some("before pause".into()),
            suppressed_sequence: Some(9),
            suppressed_texts: vec!["old Aura copy".into()],
        };
        assert!(!sequence_changed(&mut state, 9, true));
        assert_eq!(state.last_sequence, Some(9));
        assert!(state.last_dispatched_text.is_none());
        assert!(state.suppressed_texts.is_empty());
        assert!(!sequence_changed(&mut state, 9, false));
        assert!(sequence_changed(&mut state, 10, false));
        assert!(!sequence_changed(&mut state, 10, false));
    }

    #[tokio::test]
    async fn editor_handoff_stops_if_a_profile_changes_while_waiting() {
        let permit = CopyAccess {
            editor_resume: 1,
            settings_epoch: 2,
        };
        let current = Cell::new(Some(permit));
        let send = async {
            current.set(Some(CopyAccess {
                settings_epoch: 3,
                ..permit
            }));
            tokio::task::yield_now().await;
            panic!("must not send an old copy to a new destination");
        };
        assert!(!permit.handoff(|| current.get(), send).await);
        assert!(!permit.handoff(|| current.get(), async {}).await);
        assert!(permit.handoff(|| Some(permit), async {}).await);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn lost_counter_stops_the_tick_instead_of_falling_back_to_text() {
        let config = AppConfig {
            aura_mode_enabled: true,
            ..Default::default()
        };
        assert!(begin_tick(
            || CopyAccess::authorized(&config, (false, 0), 0),
            |_| Some("reader"),
            || None
        )
        .is_none());
    }
}
