//! Opt-in, synthetic Stage 2 workload. It has no source window, clipboard,
//! user profile, key store or arbitrary input. stdout belongs to the host.
use crate::Event;
use std::{
    sync::{OnceLock, mpsc::Sender},
    time::{Duration, Instant, SystemTime},
};
static START: OnceLock<Instant> = OnceLock::new();
pub fn init() {
    let _ = START.set(Instant::now());
    mark("start", 0);
}
pub fn active() -> bool {
    START.get().is_some()
}
pub fn mark(phase: &'static str, id: u64) {
    if let Some(t) = START.get() {
        eprintln!(
            "AURA {} {} {} {}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            t.elapsed().as_micros(),
            phase,
            id
        );
    }
}
pub fn schedule(tx: Sender<Event>, hold: u64) {
    std::thread::spawn(move || {
        for (ms, action) in [(5100, 1), (4100, 2), (650, 3), (480, 4), (1800, 5)] {
            std::thread::sleep(Duration::from_millis(ms));
            if tx.send(Event::Exercise(action)).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_secs(hold));
        let _ = tx.send(Event::Shutdown);
    });
}
