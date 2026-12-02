//! The automatic clipboard monitor.
//!
//! Windows and macOS report a clipboard change counter. X11 uses text changes as its baseline.

use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::interaction::{self, ClipboardRunState};
use crate::{aura_guard, automatic_clipboard_guard, current_config, DispatchOrigin, RuntimeState};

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

fn clipboard_text(app: &AppHandle) -> String {
    app.clipboard()
        .read_text()
        .unwrap_or_default()
        .trim()
        .to_owned()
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
        let mut last_observed_text = None;
        let mut previous_editor_resume = None;

        loop {
            wait_for_tick(&app_handle, &config_changed).await;

            // Observe the clipboard only while automatic translation is enabled and a personal
            // provider is configured. Guest requests are submitted explicitly from the editor.
            let config = current_config(&app_handle);
            let (editor_blocked, editor_resume) = automatic_clipboard_guard(&app_handle);
            if previous_editor_resume != Some(editor_resume) {
                // A complete edit can occur between monitor ticks. Resume with a baseline even
                // when the monitor never saw the protected editor itself.
                resume.tick(false);
                previous_editor_resume = Some(editor_resume);
            }

            match resume
                .tick(config.aura_mode_enabled && interaction::is_ready(&config) && !editor_blocked)
            {
                ClipboardRunState::Paused => continue,
                ClipboardRunState::ResumeBaseline => {
                    // Establish the baseline without dispatching text copied during the pause.
                    let sequence = clipboard_sequence();
                    last_observed_text = sequence.is_none().then(|| clipboard_text(&app_handle));
                    let mut runtime = runtime_state.lock().await;
                    runtime.clipboard.last_sequence = sequence;
                    runtime.clipboard.last_dispatched_text = None;
                    continue;
                }
                ClipboardRunState::Running => {}
            }

            let sequence = clipboard_sequence();
            if let Some(sequence) = sequence {
                let mut runtime = runtime_state.lock().await;
                if runtime.clipboard.last_sequence == Some(sequence) {
                    continue;
                }
                runtime.clipboard.last_sequence = Some(sequence);
            }

            let text = clipboard_text(&app_handle);
            let text_unchanged = last_observed_text.as_ref() == Some(&text);
            last_observed_text = Some(text.clone());
            if text.is_empty() || (sequence.is_none() && text_unchanged) {
                continue;
            }
            if automatic_clipboard_guard(&app_handle) != (false, editor_resume) {
                continue;
            }

            if config.aura_guard_enabled {
                if let Some(block) = aura_guard::detect_sensitive_clipboard(&text) {
                    crate::emit_aura_guard_blocked(&app_handle, block.reason);
                    continue;
                }
            }

            let mut runtime = runtime_state.lock().await;
            let suppressed =
                crate::consume_suppressed_clipboard_text(&mut runtime.clipboard, &text);
            let duplicate = runtime.clipboard.last_dispatched_text.as_ref() == Some(&text);

            if interaction::decide_clipboard_tick(suppressed, duplicate)
                != interaction::MonitorAction::Dispatch
            {
                continue;
            }

            drop(runtime);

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
                        crate::trigger_translation(app_clone, handoff, text, ticket).await;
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

/// Sleeps until the next tick, or until the configuration changes.
///
/// A slower cadence while automatic translation is disabled keeps the idle loop cheap without ever
/// reading the clipboard; the `config_changed` notification makes a toggle feel immediate.
async fn wait_for_tick(app: &AppHandle, config_changed: &tokio::sync::Notify) {
    let period = if current_config(app).aura_mode_enabled {
        CLIPBOARD_POLL_ENABLED
    } else {
        CLIPBOARD_POLL_DISABLED
    };

    tokio::select! {
        _ = tokio::time::sleep(period) => {}
        _ = config_changed.notified() => {}
    }
}
