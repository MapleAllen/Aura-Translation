//! Sample primary-button gestures only. The UIA worker never activates the
//! source, synthesizes a copy, or reads the clipboard.
use crate::Event;
use crate::shared::{self, CursorAnchor, ReadError, Selection, Source, win32};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{GetCursorPos, GetWindowThreadProcessId, WindowFromPoint},
};

#[derive(Clone, Copy)]
pub(crate) struct ReadPolicy {
    limit: usize,
    guard: bool,
}
impl ReadPolicy {
    pub const MANUAL: Self = Self {
        limit: 3200,
        guard: true,
    };
    pub fn automatic(c: &aura_runtime::config::AppConfig) -> Self {
        Self {
            limit: c.desktop.limit.min(5000),
            guard: c.aura_guard_enabled,
        }
    }
    pub fn checked(self, text: String) -> Selection {
        let value = text.trim();
        if value.is_empty() {
            return Err(ReadError::Empty);
        }
        if text.chars().count() > self.limit
            || self.guard && crate::guard::detect_sensitive_clipboard(value).is_some()
        {
            return Err(ReadError::Blocked);
        }
        Ok(text)
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub source: Source,
    pub point: CursorAnchor,
}

#[derive(Clone, Debug)]
pub struct Ticket {
    pub id: u64,
    pub target: Target,
    pub fingerprint: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    Detect,
    Hotkey,
    Clipboard(u64),
    Confirm,
    Refresh,
}

pub struct Reading {
    pub id: u64,
    pub purpose: Purpose,
    pub text: Selection,
}

pub fn focused(target: &Target) -> bool {
    win32::source().as_ref() == Some(&target.source)
}

struct Request {
    policy: ReadPolicy,
    id: u64,
    target: Target,
    purpose: Purpose,
    stop: Arc<AtomicBool>,
}

impl Request {
    fn live(&self) -> bool {
        !self.stop.load(Ordering::Acquire) && focused(&self.target)
    }

    fn read(&self) -> Selection {
        if let Purpose::Clipboard(sequence) = self.purpose {
            let authorized = || {
                self.live()
                    && !aura_runtime::windows_events::quiet()
                    && win32::readable(&self.target.source)
                    && win32::owns_copy(&self.target.source)
                    && self.live()
                    && rune::clipboard::revision() == Some(sequence)
            };
            return crate::triggers::read_copy(self.policy, authorized, || {
                String::from_utf8(rune::clipboard::clipboard_read_format(
                    "text/plain;charset=utf-8",
                )?)
                .ok()
            });
        }
        let sample = || {
            if !self.live() {
                return Err(ReadError::Blocked);
            }
            let point = (self.purpose != Purpose::Hotkey).then_some(self.target.point);
            let text = win32::selected(&self.target.source, self.policy.limit, point)?;
            if !self.live() {
                return Err(ReadError::Blocked);
            }
            self.policy.checked(text)
        };
        if self.purpose != Purpose::Detect {
            return sample();
        }
        shared::stable_selection(
            Duration::from_millis(100),
            |delay| {
                let end = Instant::now() + delay;
                loop {
                    if !self.live() || win32::left() || win32::other_button() {
                        return false;
                    }
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return true;
                    }
                    thread::sleep(left.min(Duration::from_millis(16)));
                }
            },
            sample,
        )
    }
}

/// Manual input, disabled monitoring and a fresh tray session need no UIA
/// thread. Allocate one worker and one pending slot at the first actual read.
pub struct Reader {
    events: Sender<Event>,
    worker: Option<Worker>,
    active: Option<Arc<AtomicBool>>,
}

struct Worker {
    wake: SyncSender<()>,
    pending: Arc<Mutex<Option<Request>>>,
}

impl Worker {
    fn start(events: Sender<Event>) -> std::io::Result<Self> {
        let (wake, rx) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<Request>));
        let work = pending.clone();
        thread::Builder::new()
            .name("aura-reader".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let Some(req) = work.lock().unwrap().take() else {
                        continue;
                    };
                    if req.stop.load(Ordering::Acquire) {
                        continue;
                    }
                    let text = req.read();
                    if !req.stop.load(Ordering::Acquire)
                        && events
                            .send(Event::Read(Reading {
                                id: req.id,
                                purpose: req.purpose,
                                text,
                            }))
                            .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { wake, pending })
    }
}

impl Reader {
    pub fn new(events: Sender<Event>) -> Self {
        Self {
            events,
            worker: None,
            active: None,
        }
    }
    // Superseded requests lose permission to sample again even if a slow
    // provider returns after cancellation.
    pub fn cancel(&mut self) {
        if let Some(flag) = self.active.take() {
            flag.store(true, Ordering::Release);
            if let Some(worker) = &self.worker {
                worker.pending.lock().unwrap().take();
            }
        }
    }
    pub fn request(
        &mut self,
        id: u64,
        target: Target,
        purpose: Purpose,
        config: &aura_runtime::config::AppConfig,
    ) -> bool {
        self.cancel();
        if self.worker.is_none() {
            let Ok(worker) = Worker::start(self.events.clone()) else {
                aura_runtime::diagnostics::record(aura_runtime::diagnostics::Code::Selection);
                return false;
            };
            self.worker = Some(worker);
        }
        let worker = self.worker.as_ref().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        *worker.pending.lock().unwrap() = Some(Request {
            policy: if purpose == Purpose::Hotkey {
                ReadPolicy::MANUAL
            } else {
                ReadPolicy::automatic(config)
            },
            id,
            target,
            purpose,
            stop: stop.clone(),
        });
        // An outstanding wake will pick up the newer request from the slot.
        if matches!(worker.wake.try_send(()), Err(TrySendError::Disconnected(_))) {
            self.worker = None;
            return false;
        }
        self.active = Some(stop);
        true
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn cursor() -> Option<CursorAnchor> {
    let mut point = POINT::default();
    // SAFETY: the output POINT lives for the synchronous call.
    unsafe {
        GetCursorPos(&mut point).ok()?;
    }
    Some(CursorAnchor {
        x: f64::from(point.x),
        y: f64::from(point.y),
    })
}

fn own_window(point: CursorAnchor) -> bool {
    let mut pid = 0;
    // SAFETY: no window handles are retained. Query only the window at this press.
    unsafe {
        let hit = WindowFromPoint(POINT {
            x: point.x as i32,
            y: point.y as i32,
        });
        GetWindowThreadProcessId(hit, Some(&mut pid));
    }
    pid == std::process::id()
}

pub enum Input {
    Outside,
    Escape,
    Select(Target),
}

#[derive(Default)]
pub struct Gestures {
    down: Option<Target>,
    previous: Option<(Target, Instant)>,
    buttons: shared::Buttons,
    idle: shared::IdleSampler,
}

fn dragged(start: CursorAnchor, end: CursorAnchor) -> bool {
    (start.x - end.x).abs() >= 4. || (start.y - end.y).abs() >= 4.
}
impl Gestures {
    pub fn sample(&mut self, restrict: Option<u32>) -> Option<Input> {
        let next = shared::Buttons {
            primary: win32::left(),
            other: win32::other_button(),
            escape: win32::esc(),
        };
        match self.buttons.update(next) {
            shared::Edge::Escape => {
                self.down = None;
                self.previous = None;
                Some(Input::Escape)
            }
            shared::Edge::Press | shared::Edge::Cancel => {
                self.down = None;
                let point = cursor()?;
                if own_window(point) {
                    self.previous = None;
                    return None;
                }
                if next.primary && !next.other {
                    self.down = win32::press_source(Some(point))
                        .filter(|src| restrict.is_none_or(|pid| src.pid == pid))
                        .map(|source| Target { source, point });
                }
                Some(Input::Outside)
            }
            shared::Edge::Release => {
                let press = self.down.take()?;
                let point = cursor()?;
                if !focused(&press) || own_window(point) {
                    return None;
                }
                let is_drag = dragged(press.point, point);
                let target = Target { point, ..press };
                let double = self.previous.take().is_some_and(|(p, at)| {
                    at.elapsed() < Duration::from_millis(480)
                        && p.source == target.source
                        && !dragged(p.point, point)
                });
                if is_drag || double {
                    Some(Input::Select(target))
                } else {
                    self.previous = Some((target, Instant::now()));
                    None
                }
            }
            shared::Edge::None => {
                if self.down.as_ref().is_some_and(|t| !focused(t)) {
                    self.down = None;
                }
                None
            }
        }
    }

    pub fn period(&mut self, active: bool) -> Duration {
        self.idle
            .period(true, active, self.buttons.primary)
            .unwrap_or(Duration::from_millis(64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::{place, stable_selection};
    use std::time::Duration;

    #[test]
    fn installed_launch_uses_saved_policy_and_rejects_development_arguments() {
        let parse = |args: &[&str]| crate::Options::installed(args.iter().map(|s| s.to_string()));
        assert_eq!(parse(&[]).unwrap().launch, Some("center"));
        for (flag, window) in [
            ("--login", "login"),
            ("--settings", "center"),
            ("--translate", "editor"),
        ] {
            let opts = parse(&[flag]).unwrap();
            assert!(opts.managed() && opts.remote && opts.stdio);
            assert_eq!(opts.launch, Some(window));
            assert!(parse(&[flag, "--mock"]).is_none());
        }
        for flag in [
            "--manage",
            "--listen",
            "--profiles",
            "--center-preview",
            "--local-port=1234",
            "--approve-stdio",
            "--allow-remote",
            "--aura-companion",
        ] {
            assert!(parse(&[flag]).is_none());
        }
    }
    #[test]
    fn never_listens_without_explicit_opt_in() {
        let parse = |args: &[&str]| crate::Options::parse(args.iter().map(|s| s.to_string()));
        if cfg!(feature = "dsh-companion") {
            assert!(parse(&[]).unwrap().companion);
            assert!(!parse(&["--stage2-idle"]).unwrap().managed());
            assert!(parse(&["--stage2-idle", "--listen"]).is_none());
            assert!(parse(&["--manage"]).is_none());
            assert!(parse(&["--listen", "--local-port=8080"]).is_none());
            assert!(parse(&["--listen", "--mock"]).is_none());
        } else {
            assert!(parse(&[]).is_none());
            assert!(parse(&["--stage2-idle"]).is_none());
            assert!(parse(&["--manage"]).unwrap().manage);
            assert!(parse(&["--manage", "--allow-remote"]).is_none());
            assert!(parse(&["--manage", "--source-pid=123"]).is_none());
        }
        assert!(parse(&["--long"]).is_none());
        assert!(parse(&["--listen", "--source-pid=0"]).is_none());
        assert!(parse(&["--listen", "--config=legacy"]).is_none());
        let opts = parse(&["--listen", "--source-pid=123", "--delay-ms=800"]).unwrap();
        assert_eq!(opts.source_pid, Some(123));
        assert_eq!(opts.delay, Duration::from_millis(800));
    }

    #[test]
    fn cancelled_or_idle_reader_never_starts_a_worker_or_retains_a_pending_read() {
        let (events, _rx) = mpsc::channel();
        let mut reader = Reader::new(events);
        reader.cancel();
        assert!(reader.worker.is_none());
        // Put a request in a paused worker's slot without touching any UIA
        // source, then revoke it before the worker can sample.
        let (wake, _wakes) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None));
        reader.worker = Some(Worker {
            wake,
            pending: pending.clone(),
        });
        assert!(reader.request(
            1,
            Target {
                source: Source::unbound(),
                point: CursorAnchor { x: 0., y: 0. }
            },
            Purpose::Detect,
            &aura_runtime::config::AppConfig::default(),
        ));
        let flag = pending.lock().unwrap().as_ref().unwrap().stop.clone();
        reader.cancel();
        assert!(pending.lock().unwrap().is_none());
        assert!(flag.load(Ordering::Acquire));
    }

    #[test]
    fn never_reads_after_cancel_or_access_denial() {
        let result = stable_selection(Duration::ZERO, |_| false, || panic!("unexpected read"));
        assert_eq!(result, Err(ReadError::Blocked));
        let mut reads = 0;
        let denied = stable_selection(
            Duration::ZERO,
            |_| true,
            || {
                reads += 1;
                Err(ReadError::AccessDenied)
            },
        );
        assert_eq!(denied, Err(ReadError::AccessDenied));
        assert_eq!(reads, 1);
    }

    #[test]
    fn one_press_and_one_release_only() {
        use shared::{Buttons, Edge};
        let mut state = Buttons::default();
        let down = Buttons {
            primary: true,
            ..Buttons::default()
        };
        assert_eq!(state.update(down), Edge::Press);
        assert_eq!(state.update(down), Edge::None);
        assert_eq!(state.update(Buttons::default()), Edge::Release);
        assert_eq!(state.update(Buttons::default()), Edge::None);
        let point = CursorAnchor { x: -50., y: 30. };
        assert!(!dragged(point, point));
        assert!(dragged(point, CursorAnchor { x: -100., ..point }));
    }

    #[test]
    fn selection_requires_two_matching_samples() {
        for (later, valid) in [("松林", true), ("新选区", false)] {
            let mut values = ["松林", later].into_iter();
            let result = stable_selection(
                Duration::ZERO,
                |_| true,
                || ReadPolicy::MANUAL.checked(values.next().unwrap().into()),
            );
            assert_eq!(result.is_ok(), valid);
        }
    }

    #[test]
    fn selection_rejects_sensitive_oversized_and_empty_text() {
        let policy = ReadPolicy::MANUAL;
        assert_eq!(
            policy.checked("password=example".into()),
            Err(ReadError::Blocked)
        );
        assert_eq!(
            policy.checked("例".repeat(policy.limit + 1)),
            Err(ReadError::Blocked)
        );
        assert_eq!(policy.checked("  ".into()), Err(ReadError::Empty));
    }

    #[test]
    fn automatic_read_policy_tracks_the_saved_limit_and_protection() {
        let mut config = aura_runtime::config::AppConfig::default();
        for limit in [500, 2000, 5000] {
            config.desktop.limit = limit;
            let policy = ReadPolicy::automatic(&config);
            assert!(policy.checked("例".repeat(limit)).is_ok());
            assert!(policy.checked("例".repeat(limit + 1)).is_err());
            assert!(policy.checked("password=example".into()).is_err());
        }
        config.aura_guard_enabled = false;
        assert!(
            ReadPolicy::automatic(&config)
                .checked("password=example".into())
                .is_ok()
        );
        assert!(
            ReadPolicy::MANUAL
                .checked("password=example".into())
                .is_err()
        );
    }

    #[test]
    fn selection_flips_around_edges_on_negative_monitors() {
        assert_eq!(place(-5., -1920., 1920., 42., 10., false), -42.);
        assert_eq!(place(1020., 0., 1040., 42., 10., true), 968.);
    }
}
