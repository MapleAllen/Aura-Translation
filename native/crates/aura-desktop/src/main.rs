//! Native development shell. Access to a foreground selection is opt-in.
#![deny(unsafe_op_in_unsafe_fn)]
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Native selection currently supports Windows only.");
#[cfg(any(
    all(feature = "standalone", feature = "dsh-companion"),
    not(any(feature = "standalone", feature = "dsh-companion"))
))]
compile_error!("Choose exactly one product");

use aura_runtime::{aura_guard as guard, selection as shared};

#[cfg(any(feature = "standalone", test))]
mod center;
mod desktop;
mod editor;
mod mock;
mod overlay;
mod selection;
mod service;
mod session;
mod triggers;
mod workload;

use rune::{Tray, TrayEvent, TraySpec};
use std::{sync::mpsc, thread, time::Duration};

#[derive(Default, Clone, Copy)]
struct Preferences {
    dark: bool,
    long: bool,
    english: bool,
    paused: bool,
    mock: bool,
    clipboard: bool,
    shortcut: Option<usize>,
    conflict: bool,
    display_failed: bool,
}
impl Preferences {
    fn language(self) -> &'static str {
        if self.english { "en" } else { "zh-CN" }
    }
    fn text(self, key: &'static str) -> &'static str {
        i18n::text(self.language(), key)
    }
}

#[derive(Clone, Copy)]
struct Options {
    editor: bool,
    editor_check: bool,
    prefs: Preferences,
    delay: Duration,
    source_pid: Option<u32>,
    port: Option<u16>,
    remote: bool,
    stdio: bool,
    fixture: Option<u64>,
    dormant: bool,
}
impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let first = args.next();
        let dormant = cfg!(feature = "dsh-companion") && first.is_none();
        let fixture = first
            .as_deref()
            .and_then(|arg| arg.strip_prefix("--stage2-fixture="))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n <= 340);
        let editor_check = first.as_deref() == Some("--editor-check");
        let editor = first.as_deref() == Some("--editor") || editor_check;
        if first.as_deref() != Some("--listen") && !editor && !dormant && fixture.is_none() {
            return None;
        }
        let mut opts = Self {
            editor,
            editor_check,
            prefs: Preferences::default(),
            delay: Duration::from_millis(380),
            source_pid: None,
            port: None,
            remote: false,
            stdio: false,
            fixture,
            dormant,
        };
        for arg in args {
            match arg.as_str() {
                "--dark" => opts.prefs.dark = true,
                "--en" => opts.prefs.english = true,
                "--long" => opts.prefs.long = true,
                "--mock" => opts.prefs.mock = true,
                "--allow-remote" => opts.remote = true,
                "--approve-stdio" => opts.stdio = true,
                _ => {
                    if let Some(ms) = arg.strip_prefix("--delay-ms=") {
                        opts.delay = Duration::from_millis(ms.parse::<u64>().ok()?.min(5000));
                    } else if let Some(port) = arg.strip_prefix("--local-port=") {
                        opts.port = Some(port.parse::<std::num::NonZeroU16>().ok()?.get());
                    } else {
                        let pid = arg.strip_prefix("--source-pid=")?;
                        opts.source_pid = Some(pid.parse::<std::num::NonZeroU32>().ok()?.get());
                    }
                }
            }
        }
        if editor && (opts.prefs.mock || opts.source_pid.is_some()) {
            return None;
        }
        if editor_check && (opts.port.is_none() || opts.stdio || opts.remote) {
            return None;
        }
        if cfg!(feature = "dsh-companion")
            && (opts.port.is_some() || opts.prefs.mock || opts.stdio || opts.remote)
        {
            return None;
        }
        if opts.fixture.is_some()
            && (opts.port.is_none() != cfg!(feature = "dsh-companion")
                || opts.prefs.mock
                || opts.remote
                || opts.stdio)
        {
            return None;
        }
        Some(opts)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Theme,
    Pin,
    Copy,
    Close,
}

enum Event {
    Editor(Box<editor::Command>),
    Started,
    DisplayFailed(u64),
    Exercise(u8),
    Wake,
    Hotkey(u64),
    Menu(String),
    Read(selection::Reading),
    Accept(u64),
    Chunk(mock::Chunk),
    Delta(u64, service::Buffer),
    Retry(u64, u8),
    Complete(
        u64,
        Result<aura_runtime::translate::StreamCompletion, String>,
    ),
    Control(u64, Action),
    Copied(u64, bool),
    Shutdown,
}

struct Instance(windows::Win32::Foundation::HANDLE);
impl Instance {
    fn claim() -> Result<Self, String> {
        use windows::{
            Win32::{
                Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
                System::Threading::CreateMutexW,
            },
            core::w,
        };
        // Only one native development shell can own real desktop triggers.
        let lock = unsafe {
            Self(
                CreateMutexW(
                    None,
                    false,
                    if cfg!(feature = "dsh-companion") {
                        w!("Local\\aura-translation-dsh-native-dev")
                    } else {
                        w!("Local\\aura-translation-native-dev")
                    },
                )
                .map_err(|_| "Cannot create development instance lock")?,
            )
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err("Aura native development shell is already running.".into());
        }
        Ok(lock)
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: Instance owns the mutex handle.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

mod i18n;

fn main() -> Result<(), String> {
    // Management windows run without desktop triggers or translation services.
    // Only explicit development modes bind storage. A companion must handshake first.
    #[cfg(feature = "standalone")]
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--center-preview") => {
            return center::run(std::env::args().skip(2), center::Mode::Preview);
        }
        Some("--profiles") => return center::run(std::env::args().skip(2), center::Mode::Profiles),
        Some("--manage") => return center::run(std::env::args().skip(2), center::Mode::Manage),
        _ => {}
    }
    #[cfg(all(debug_assertions, feature = "standalone"))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--verify-shortcut")) {
        triggers::verify_registration();
        return Ok(());
    }
    #[cfg(feature = "dsh-companion")]
    if !aura_runtime::host::handshake() {
        return Err("Invalid host handshake".into());
    }
    let Some(mut opts) =
        Options::parse(std::env::args().skip(if cfg!(feature = "dsh-companion") {
            2
        } else {
            1
        }))
    else {
        return Err("Start explicitly with --listen or --editor.".into());
    };
    if opts.fixture.is_some() || opts.editor_check {
        workload::init();
    }
    let _lock = Instance::claim()?;
    let service = service::Service::open(&mut opts)?;
    let (tx, rx) = mpsc::channel();
    rune::orderly_exit();
    let mut app = editor::application(service.editor_seed(), opts, tx.clone());
    let (windows, logo) = overlay::Windows::attach(&mut app, opts.prefs, tx.clone())?;
    let menu_tx = tx.clone();
    let tray = Tray::new(
        TraySpec::new(service.scope.folder(), "Aura Translation", logo)
            .tooltip("Aura Translation · Native Dev")
            .menu(desktop::menu(opts))
            .menu_on_primary_click(true),
        move |ev| {
            if let TrayEvent::Menu(id) = ev {
                let _ = menu_tx.send(Event::Menu(id));
            }
        },
    )
    .map_err(|e| e.to_string())?;
    #[cfg(feature = "dsh-companion")]
    {
        let quit = tx.clone();
        aura_runtime::host::attach(move || {
            let _ = quit.send(Event::Shutdown);
        })
        .map_err(|_| "Host startup failed")?;
    }
    let started = tx.clone();
    app.handle().update_if(move |_, _| {
        let _ = started.send(Event::Started);
        false
    });
    let worker_tx = tx.clone();
    let worker = thread::Builder::new()
        .name("aura-selection".into())
        .spawn(move || desktop::run(windows, tray, opts, worker_tx, rx, service))
        .map_err(|e| e.to_string())?;
    let result = app.try_run();
    let _ = tx.send(Event::Shutdown);
    worker
        .join()
        .map_err(|_| "Selection task failed".to_owned())?;
    result.map_err(|_| "Rune event loop or rendering failed".to_owned())
}
