//! Two fixed messages for subsequent launches. No command line, paths or
//! selected text can be forwarded to the running application.
use crate::Event;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{Arc, mpsc::Sender},
    thread,
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
    },
    core::{PCWSTR, w},
};

pub struct Signals([OwnedHandle; 3]);
fn event(name: PCWSTR) -> Result<OwnedHandle, String> {
    // SAFETY: all names are static or null. The returned handle is owned once.
    unsafe {
        let h = CreateEventW(None, false, false, name).map_err(|e| e.to_string())?;
        Ok(OwnedHandle::from_raw_handle(h.0))
    }
}
impl Signals {
    pub fn new() -> Result<Self, String> {
        Ok(Self([
            event(PCWSTR::null())?,
            event(w!("Local\\AuraTranslation.Rune.Settings"))?,
            event(w!("Local\\AuraTranslation.Rune.Input"))?,
        ]))
    }
    fn signal(&self, i: usize) -> Result<(), String> {
        unsafe { SetEvent(HANDLE(self.0[i].as_raw_handle())).map_err(|e| e.to_string()) }
    }
    pub fn notify(&self, launch: Option<&str>) -> Result<(), String> {
        match launch {
            Some("login") => Ok(()),
            Some("editor") => self.signal(2),
            _ => self.signal(1),
        }
    }
    pub fn listen(self, tx: Sender<Event>) -> Result<Listener, String> {
        let signals = Arc::new(self);
        let worker = signals.clone();
        let join = thread::Builder::new()
            .name("aura-activation".into())
            .spawn(move || {
                let handles = worker.0.each_ref().map(|h| HANDLE(h.as_raw_handle()));
                loop {
                    // SAFETY: worker owns all three handles until the wait returns.
                    let target =
                        match unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 {
                            1 => "center",
                            2 => "editor",
                            _ => break,
                        };
                    if tx.send(Event::Menu(target.into())).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Listener(signals, Some(join)))
    }
}
pub struct Listener(Arc<Signals>, Option<thread::JoinHandle<()>>);
impl Drop for Listener {
    fn drop(&mut self) {
        if self.0.signal(0).is_ok() {
            let _ = self.1.take().unwrap().join();
        }
    }
}

#[test]
fn secondary_launch_can_only_open_a_window() {
    let (tx, rx) = std::sync::mpsc::channel();
    let listener = Signals([
        event(PCWSTR::null()).unwrap(),
        event(PCWSTR::null()).unwrap(),
        event(PCWSTR::null()).unwrap(),
    ])
    .listen(tx)
    .unwrap();
    listener.0.notify(Some("login")).unwrap();
    for target in ["center", "editor"] {
        listener.0.notify(Some(target)).unwrap();
        assert!(
            matches!(rx.recv_timeout(std::time::Duration::from_secs(2)), Ok(Event::Menu(id)) if id==target)
        );
    }
}
