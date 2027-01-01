//! Windows desktop shell. Access to a foreground selection is opt-in.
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

#[cfg(feature = "standalone-package")]
mod activation;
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

// Keep the development renderer and timing harness out of both release binaries.
const PACKAGED: bool = cfg!(all(
    not(test),
    any(feature = "standalone-package", feature = "dsh-package")
));

#[derive(Default, Clone, Copy)]
struct Preferences {
    dark: bool,
    system: bool,
    long: bool,
    english: bool,
    paused: bool,
    mock: bool,
    clipboard: bool,
    shortcut: Option<usize>,
    conflict: bool,
    input_conflict: bool,
    display_failed: bool,
}
impl Preferences {
    fn is_dark(self, system_dark: bool) -> bool {
        if self.system { system_dark } else { self.dark }
    }
    fn read(&mut self, c: &aura_runtime::config::AppConfig) {
        self.paused = c.desktop.paused();
        self.clipboard = c.aura_mode_enabled;
        self.dark = c.desktop.theme == "dark";
        self.system = c.desktop.theme == "system";
        self.english = c.desktop.language == "en";
    }
    fn language(self) -> &'static str {
        if self.english { "en" } else { "zh-CN" }
    }
    fn text(self, key: &'static str) -> &'static str {
        i18n::text(self.language(), key)
    }
}

#[derive(Clone, Copy)]
struct Options {
    launch: Option<&'static str>,
    editor: bool,
    input: bool,
    editor_check: bool,
    prefs: Preferences,
    delay: Duration,
    source_pid: Option<u32>,
    port: Option<u16>,
    remote: bool,
    stdio: bool,
    fixture: Option<u64>,
    sdk_idle: bool,
    companion: bool,
    manage: bool,
    theme: Option<&'static str>,
}
impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let first = args.next();
        let companion = cfg!(feature = "dsh-companion") && first.is_none();
        let sdk_idle = cfg!(feature = "dsh-companion") && first.as_deref() == Some("--stage2-idle");
        let manage = cfg!(feature = "standalone") && first.as_deref() == Some("--manage");
        let fixture = first
            .as_deref()
            .and_then(|arg| arg.strip_prefix("--stage2-fixture="))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n <= 340);
        let editor_check = first.as_deref() == Some("--editor-check");
        let input = first.as_deref() == Some("--input") && cfg!(feature = "standalone");
        let editor = first.as_deref() == Some("--editor") || editor_check || input;
        if first.as_deref() != Some("--listen")
            && !editor
            && !companion
            && !sdk_idle
            && !manage
            && fixture.is_none()
        {
            return None;
        }
        let mut opts = Self {
            launch: None,
            editor,
            input,
            editor_check,
            prefs: Preferences::default(),
            delay: Duration::from_millis(380),
            source_pid: None,
            port: None,
            remote: false,
            stdio: false,
            fixture,
            sdk_idle,
            companion,
            manage,
            theme: None,
        };
        for arg in args {
            match arg.as_str() {
                _ if sdk_idle => return None,
                "--dark" if opts.theme.is_none() => opts.theme = Some("dark"),
                "--light" if opts.theme.is_none() => opts.theme = Some("light"),
                "--system" if opts.theme.is_none() => opts.theme = Some("system"),
                "--en" if !opts.prefs.english => opts.prefs.english = true,
                _ if manage => return None,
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
        if (editor_check || input) && (opts.port.is_none() || opts.stdio || opts.remote) {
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
    fn managed(self) -> bool {
        !self.editor
            && !self.sdk_idle
            && self.fixture.is_none()
            && !self.prefs.mock
            && self.port.is_none()
    }
    #[cfg(any(test, feature = "standalone-package"))]
    fn installed(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let launch = match args.next().as_deref() {
            None | Some("--settings") => "center",
            Some("--login") => "login",
            Some("--translate") => "editor",
            _ => return None,
        };
        if args.next().is_some() {
            return None;
        }
        let mut opts = Self::parse(["--listen".to_owned()].into_iter())?;
        // The installed app uses the persisted privacy policy and per-command
        // MCP approvals. Development sessions additionally require CLI opt-ins.
        opts.remote = true;
        opts.stdio = true;
        opts.launch = Some(launch);
        Some(opts)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Edit,
    Theme(bool),
    Pin,
    Copy,
    Close,
}

enum Event {
    #[cfg(feature = "standalone-package")]
    Install(Box<aura_runtime::updates::Installer>),
    #[cfg(feature = "standalone-package")]
    ReviewedInstall(Box<aura_runtime::updates::Installer>, bool),
    Center(Box<center::Message>),
    #[cfg(feature = "dsh-companion")]
    Probed(u64, bool),
    Editor(Box<editor::Command>),
    Started,
    DisplayFailed(u64),
    Exercise(u8),
    Wake,
    Hotkey(triggers::Binding, u64),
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
    fn claim() -> Result<Option<Self>, String> {
        use windows::{
            Win32::{
                Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
                System::Threading::CreateMutexW,
            },
            core::w,
        };
        // Only one instance of each product can own its desktop triggers.
        let lock = unsafe {
            Self(
                CreateMutexW(
                    None,
                    false,
                    if cfg!(feature = "dsh-package") {
                        w!("Local\\aura-translation-dsh-rune")
                    } else if cfg!(feature = "standalone-package") {
                        w!("Local\\aura-translation-rune")
                    } else if cfg!(feature = "dsh-companion") {
                        w!("Local\\aura-translation-dsh-native-dev")
                    } else {
                        w!("Local\\aura-translation-native-dev")
                    },
                )
                .map_err(|_| "Cannot create instance lock")?,
            )
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Ok(None);
        }
        Ok(Some(lock))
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
    // The isolated preview and profile editor have no runtime. A companion must
    // always handshake before opening storage or creating any window.
    #[cfg(feature = "standalone")]
    if !cfg!(feature = "standalone-package") {
        match std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(std::ffi::OsStr::to_str)
        {
            Some("--center-preview") => {
                return center::run(std::env::args().skip(2), center::Mode::Preview);
            }
            Some("--profiles") => {
                return center::run(std::env::args().skip(2), center::Mode::Profiles);
            }
            _ => {}
        }
    }
    #[cfg(all(
        debug_assertions,
        feature = "standalone",
        not(feature = "standalone-package")
    ))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--verify-shortcut")) {
        triggers::verify_registration();
        return Ok(());
    }
    #[cfg(feature = "dsh-companion")]
    if (cfg!(feature = "dsh-package") && std::env::args_os().nth(2).is_some())
        || !aura_runtime::host::handshake()
    {
        return Err("Invalid host handshake".into());
    }
    #[cfg(feature = "standalone-package")]
    let mut opts = Options::installed(std::env::args().skip(1)).ok_or("Invalid launch option")?;
    #[cfg(not(feature = "standalone-package"))]
    let Some(mut opts) =
        Options::parse(std::env::args().skip(if cfg!(feature = "dsh-companion") {
            2
        } else {
            1
        }))
    else {
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--manage")) {
            return Err("Invalid management preview option".into());
        }
        return Err("Start explicitly with --listen or --editor.".into());
    };
    if !PACKAGED && (opts.fixture.is_some() || opts.editor_check) {
        workload::init();
    }
    #[cfg(feature = "standalone-package")]
    let activation = activation::Signals::new()?;
    let Some(_lock) = Instance::claim()? else {
        #[cfg(feature = "standalone-package")]
        return activation.notify(opts.launch);
        #[cfg(not(feature = "standalone-package"))]
        return Err("Aura is already running.".into());
    };
    let (service, book) = service::Service::open(&mut opts)?;
    let (tx, rx) = mpsc::channel();
    #[cfg(feature = "standalone-package")]
    let _activation = activation.listen(tx.clone())?;
    rune::orderly_exit();
    rune::set_app_icon(center::MARK)?;
    let mut app = editor::application(service.editor_seed(!opts.manage), opts, tx.clone());
    let center = book.map(|book| center::Link::attach(&mut app, book, opts, tx.clone()));
    let (windows, logo) = overlay::Windows::attach(&mut app, opts.prefs, tx.clone())?;
    let menu_tx = tx.clone();
    let tray = Tray::new(
        TraySpec::new(service.scope.folder(), "Aura Translation", logo)
            .tooltip(if cfg!(feature = "dsh-package") {
                "Aura Translation · DeepSeek Harness"
            } else if cfg!(feature = "standalone-package") {
                "Aura Translation"
            } else {
                "Aura Translation · Native Dev"
            })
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
        .spawn(move || desktop::run(windows, tray, opts, worker_tx, rx, service, center))
        .map_err(|e| e.to_string())?;
    let result = app.try_run();
    let _ = tx.send(Event::Shutdown);
    worker
        .join()
        .map_err(|_| "Selection task failed".to_owned())?;
    result.map_err(|_| "Rune event loop or rendering failed".to_owned())
}
