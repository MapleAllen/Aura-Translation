//! A message-only window observes clipboard changes. The foreground callback
//! only wakes workers. UIA, process lookup and clipboard reads stay off this thread.
use crate::diagnostics::{record, Code};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
};
use tokio::sync::Notify;
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::{
            DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
            Threading::GetCurrentThreadId,
        },
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            Shell::{
                SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
                QUNS_RUNNING_D3D_FULL_SCREEN,
            },
            WindowsAndMessaging::*,
        },
    },
};

pub(crate) fn quiet() -> bool {
    matches!(
        unsafe { SHQueryUserNotificationState() },
        Ok(QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN)
    )
}

#[derive(Default)]
struct Listener {
    id: AtomicU32,
    stopping: AtomicBool,
    #[cfg(test)]
    window: std::sync::atomic::AtomicUsize,
    active: AtomicBool,
    changes: AtomicU64,
}

pub(crate) struct Events(Arc<Listener>);

impl Events {
    pub(crate) fn active(&self) -> bool {
        self.0.active.load(Ordering::Acquire)
    }
    pub(crate) fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Acquire)
    }

    pub(crate) fn start(wake: Arc<Notify>) -> (Self, Receiver<()>) {
        let (tx, rx) = mpsc::sync_channel(1);
        let state = Arc::new(Listener::default());
        let listener = state.clone();
        let result = std::thread::Builder::new()
            .name("aura-windows-events".into())
            .spawn(move || {
                listen(listener, wake, tx);
            });
        if result.is_err() {
            record(Code::ClipboardListener);
            record(Code::ForegroundListener);
        }
        (Self(state), rx)
    }

    pub(crate) fn stop(&self) {
        // The pump can still be starting when the app exits. With this order,
        // either it observes stopping or we obtain a live message queue.
        self.0.stopping.store(true, Ordering::SeqCst);
        let id = self.0.id.swap(0, Ordering::SeqCst);
        if id != 0 {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.stop();
    }
}

thread_local! {
    // OUTOFCONTEXT dispatches callbacks on the thread that installed the hook.
    static FOREGROUND: RefCell<Option<(SyncSender<()>, Arc<Notify>)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let _ = FOREGROUND.try_with(|cell| {
        if let Ok(slot) = cell.try_borrow() {
            if let Some((sender, wake)) = slot.as_ref() {
                let _ = sender.try_send(());
                // A permission change only refreshes the baseline, never dispatches text.
                wake.notify_one();
            }
        }
    });
}

fn listen(listener: Arc<Listener>, wake: Arc<Notify>, tx: SyncSender<()>) {
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Aura clipboard"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .ok();
        let clipboard = window.is_some_and(|w| AddClipboardFormatListener(w).is_ok());
        if !clipboard {
            record(Code::ClipboardListener);
        }
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if hook.is_invalid() {
            record(Code::ForegroundListener);
            drop(tx); // Disconnected channel selects the tray's fallback timer.
        } else {
            FOREGROUND.set(Some((tx, wake.clone())));
        }
        let mut msg = MSG::default();
        // Ensure PostThreadMessage can wake the pump even when the message-only
        // window failed but the foreground hook succeeded.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        #[cfg(test)]
        if let Some(w) = window {
            listener.window.store(w.0 as usize, Ordering::Release);
        }
        listener.id.store(GetCurrentThreadId(), Ordering::SeqCst);
        listener
            .active
            .store(clipboard && !hook.is_invalid(), Ordering::Release);
        wake.notify_one();
        while !listener.stopping.load(Ordering::SeqCst)
            && (clipboard || !hook.is_invalid())
            && GetMessageW(&mut msg, None, 0, 0).0 > 0
        {
            if Some(msg.hwnd) == window && msg.message == WM_CLIPBOARDUPDATE {
                listener.changes.fetch_add(1, Ordering::Release);
                wake.notify_one();
            } else {
                let _ = DispatchMessageW(&msg);
            }
        }
        listener.active.store(false, Ordering::Release);
        listener.id.store(0, Ordering::Release);
        if !hook.is_invalid() {
            let _ = UnhookWinEvent(hook);
            FOREGROUND.set(None);
        }
        if let Some(w) = window {
            if clipboard {
                let _ = RemoveClipboardFormatListener(w);
            }
            let _ = DestroyWindow(w);
        }
        wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immediate_shutdown_cannot_leave_the_message_pump_alive() {
        let (events, receiver) = Events::start(Arc::new(Notify::new()));
        events.stop();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match receiver
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => panic!("early shutdown lost before listener started"),
            }
        }
        assert!(!events.active());
    }

    #[test]
    fn message_window_and_foreground_hook_start_and_stop_without_clipboard_access() {
        let (events, receiver) = Events::start(Arc::new(Notify::new()));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !events.active() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(events.active());
        // Exercise the real Windows message queue without changing the clipboard.
        let previous = events.changes();
        let window = HWND(events.0.window.load(Ordering::Acquire) as _);
        unsafe {
            PostMessageW(Some(window), WM_CLIPBOARDUPDATE, WPARAM(0), LPARAM(0)).unwrap();
        }
        while events.changes() == previous && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(events.changes() > previous);
        events.stop();
        loop {
            match receiver.recv_timeout(std::time::Duration::from_secs(2)) {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => panic!("message loop did not exit"),
            }
        }
        assert!(!events.active());
    }
}
