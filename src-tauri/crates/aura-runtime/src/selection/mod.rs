use std::time::{Duration, Instant};

#[cfg(windows)]
pub mod win32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorAnchor {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Source {
    pub id: String,
    #[cfg(windows)]
    window: usize,
    #[cfg(not(windows))]
    pub window: usize,
    pub pid: u32,
}
impl Source {
    /// No HWND and no application identity. Cannot pass a foreground check.
    pub fn unbound() -> Self {
        Self {
            id: String::new(),
            pid: 0,
            window: 0,
        }
    }
}
#[cfg(any(test, feature = "test-support"))]
impl Source {
    pub fn fixture(id: &str, pid: u32, window: usize) -> Self {
        Self {
            id: id.into(),
            pid,
            window,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ReadError {
    Empty,
    Unsupported,
    #[cfg(windows)]
    Elevated,
    #[cfg(windows)]
    AccessDenied,
    Blocked,
}

pub type Selection = Result<String, ReadError>;

pub fn fingerprint(text: &str) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static KEY: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    KEY.get_or_init(RandomState::new).hash_one(text)
}

pub fn task_source_allowed(
    pinned: bool,
    trusted: bool,
    still_focused: impl FnOnce() -> bool,
) -> bool {
    trusted && (pinned || still_focused())
}

pub fn place(anchor: f64, start: f64, extent: f64, size: f64, gap: f64, vertical: bool) -> f64 {
    let end = start + extent - size;
    let desired = if !vertical {
        anchor - size / 2.
    } else if anchor + gap <= end {
        anchor + gap
    } else {
        anchor - gap - size
    };
    desired.clamp(start, end.max(start))
}

pub fn pinned_axis(pos: i32, start: i32, extent: u32, requested: f64, min: f64) -> (i32, f64) {
    let end = start.saturating_add_unsigned(extent);
    let pos = pos.clamp(start, (end - min.ceil() as i32).max(start));
    (pos, requested.min((end - pos) as f64))
}

#[derive(Clone, Copy, Default)]
pub struct Buttons {
    pub primary: bool,
    pub other: bool,
    pub escape: bool,
}

#[derive(PartialEq, Debug)]
pub enum Edge {
    Press,
    Release,
    Cancel,
    Escape,
    None,
}

impl Buttons {
    pub fn update(&mut self, next: Self) -> Edge {
        let previous = std::mem::replace(self, next);
        if next.escape && !previous.escape {
            Edge::Escape
        } else if next.other && !previous.other {
            Edge::Cancel
        } else if next.escape || next.other {
            Edge::None
        } else if next.primary && !previous.primary {
            Edge::Press
        } else if !next.primary && previous.primary {
            Edge::Release
        } else {
            Edge::None
        }
    }
}

// The release can precede a browser's accessibility update. Retry only an
// initial missing selection. Once there is text, a change cancels this gesture.
pub fn stable_selection(
    delay: Duration,
    mut wait: impl FnMut(Duration) -> bool,
    mut read: impl FnMut() -> Selection,
) -> Selection {
    let started = Instant::now();
    let mut elapsed = Duration::ZERO;
    let mut initial = [16, 40, 80].into_iter();
    let first = loop {
        let remaining = delay.saturating_sub(elapsed);
        let step = initial
            .next()
            .map(Duration::from_millis)
            .unwrap_or(remaining.min(Duration::from_millis(120)));
        if !wait(step) {
            return Err(ReadError::Blocked);
        }
        let sample = read();
        elapsed = (elapsed + step).max(started.elapsed());
        match sample {
            Err(ReadError::Empty | ReadError::Unsupported)
                if initial.len() > 0 || elapsed < delay => {}
            result => break result?,
        }
    };
    if !wait(delay.saturating_sub(elapsed).max(Duration::from_millis(30))) || read()? != first {
        return Err(ReadError::Blocked);
    }
    Ok(first)
}

#[cfg(windows)]
#[derive(Default)]
pub struct IdleSampler {
    input: Option<(u32, Instant)>,
}

#[cfg(windows)]
impl IdleSampler {
    pub fn period(&mut self, watching: bool, active: bool, down: bool) -> Option<Duration> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        if !watching && !active {
            return None;
        }
        if down {
            return Some(Duration::from_millis(8));
        }
        let mut last = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
            return Some(Duration::from_millis(16));
        }
        Some(self.delay(last.dwTime, Instant::now(), active))
    }

    pub fn delay(&mut self, stamp: u32, now: Instant, active: bool) -> Duration {
        let (previous, changed) = self.input.get_or_insert((stamp, now));
        if *previous != stamp {
            *previous = stamp;
            *changed = now;
        }
        let idle = now.saturating_duration_since(*changed);
        Duration::from_millis(if idle < Duration::from_secs(2) {
            12
        } else if active || idle < Duration::from_secs(15) {
            32
        } else {
            64
        })
    }
}
pub const UNAVAILABLE: &str =
    "当前应用未提供可读取的文字选区。PDF、画布等界面可手动复制后粘贴到翻译窗口。";
#[cfg(windows)]
pub const ELEVATED: &str = "当前窗口以管理员权限运行，Aura 无法直接读取选区。";
pub fn read_notice(error: ReadError) -> &'static str {
    match error {
        #[cfg(windows)]
        ReadError::Elevated => ELEVATED,
        #[cfg(windows)]
        ReadError::AccessDenied => {
            "Windows 拒绝访问当前窗口。该窗口可能以管理员权限运行或受系统保护，请手动输入文字。"
        }
        ReadError::Unsupported => UNAVAILABLE,
        _ => "无法安全读取选区。请重新选择较短的文字，或在独立翻译窗口中粘贴。",
    }
}
pub fn hotkey_input(selection: Option<Selection>, clipboard: impl FnOnce() -> String) -> Selection {
    match selection {
        None => Ok(String::new()),
        Some(Ok(text)) if text.is_empty() => Ok(clipboard()),
        Some(Err(ReadError::Empty)) => Ok(clipboard()),
        Some(other) => other,
    }
}
