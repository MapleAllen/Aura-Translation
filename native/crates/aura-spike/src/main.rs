//! Aura Stage 0. A is the small link baseline, B/C exercise the same live UI.
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

use rune::{App, CpuFirst, OverlaySpec, RendererKind};

const _: fn(OverlaySpec<()>, RendererKind) -> OverlaySpec<()> = OverlaySpec::renderer;
const _: fn(OverlaySpec<()>) -> OverlaySpec<()> = OverlaySpec::release_gpu_when_hidden;
const _: RendererKind = RendererKind::Cpu;
const _: fn(App<()>, CpuFirst) -> App<()> = App::cpu_first;
const _: CpuFirst = CpuFirst::Only;

#[cfg(not(feature = "probe-b"))]
fn main() {
    App::new(rune::AppSpec::new(
        "Aura Translation",
        (480., 400.),
        || (),
        |_, _| {
            rune::col()
                .w_full()
                .h_full()
                .center()
                .child(rune::text("Aura Translation"))
                .child(rune::text("桌面翻译"))
        },
    ))
    .run();
}

#[cfg(feature = "probe-b")]
mod editor;
#[cfg(feature = "probe-b")]
mod overlay;
#[cfg(feature = "probe-b")]
mod telemetry;
#[cfg(feature = "probe-b")]
use driver::{Mode, PROFILE, is_warp};
#[cfg(feature = "probe-b")]
fn main() -> std::process::ExitCode {
    match driver::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aura-spike: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(feature = "probe-b")]
mod driver {
    use super::{
        editor::{self, Editor},
        overlay, telemetry as t,
    };
    use rune::{
        App, AppHandle, AppSpec, CpuFirst, GpuMemoryPolicy, Tray, TrayEvent, TrayIcon, TrayItem,
        TraySpec, wgpu,
    };
    use serde_json::{Value, json};
    use std::{
        env, fs,
        io::{self, BufRead, Read, Write},
        path::PathBuf,
        sync::mpsc,
        thread,
        time::Duration,
    };

    pub const PROFILE: &str = if cfg!(feature = "probe-c") { "C" } else { "B" };

    #[derive(Copy, Clone, PartialEq)]
    pub enum Mode {
        Tray,
        Cpu,
        Dx12,
        Only,
        Auto,
        Warp,
        Manual,
        Compare,
        Dsh,
    }
    impl Mode {
        fn parse(arg: &str) -> Result<Self, String> {
            Ok(match arg {
                "tray" => Self::Tray,
                "cpu" => Self::Cpu,
                "dx12" => Self::Dx12,
                "only" => Self::Only,
                "auto" => Self::Auto,
                "warp" => Self::Warp,
                "manual" => Self::Manual,
                "compare" => Self::Compare,
                "--aura-companion" => Self::Dsh,
                _ => {
                    return Err(
                        "expected tray, cpu, dx12, only, auto, warp, manual or compare".into(),
                    );
                }
            })
        }
        pub fn name(self) -> &'static str {
            match self {
                Self::Tray => "tray",
                Self::Cpu => "cpu",
                Self::Dx12 => "dx12",
                Self::Only => "only",
                Self::Auto => "auto",
                Self::Warp => "warp",
                Self::Manual => "manual",
                Self::Compare => "compare",
                Self::Dsh => "dsh",
            }
        }
        pub fn scaled(self) -> bool {
            matches!(self, Self::Only | Self::Auto | Self::Warp)
        }
        pub fn editor(self) -> bool {
            self.scaled() || matches!(self, Self::Manual | Self::Compare | Self::Dsh)
        }
        fn manual(self) -> bool {
            matches!(self, Self::Manual | Self::Compare)
        }
    }

    pub fn is_warp(info: &wgpu::AdapterInfo) -> bool {
        info.backend == wgpu::Backend::Dx12
            && info.device_type == wgpu::DeviceType::Cpu
            && info.vendor == 0x1414
            && (info.device == 0x8c
                || info.name.contains("Basic Render Driver")
                || info.name.contains("WARP"))
    }

    fn tray(app: AppHandle<Editor>) -> Result<Tray, String> {
        let mut pixels = vec![0u8; 32 * 32 * 4];
        for y in 0..32i32 {
            for x in 0..32i32 {
                let i = ((32 * y + x) * 4) as usize;
                if (x - 16).pow(2) + (y - 16).pow(2) <= 225 {
                    let stroke = ((x - 16).abs() * 2 - (y - 7)).abs() <= 3 && (6..=24).contains(&y);
                    let bar = (17..=19).contains(&y) && (11..=21).contains(&x);
                    pixels[i..i + 4].copy_from_slice(if stroke || bar {
                        &[255; 4]
                    } else {
                        &[13, 130, 122, 255]
                    });
                }
            }
        }
        let spec = TraySpec::new(
            format!("dev.aura.spike.{}", std::process::id()),
            "Aura Spike",
            TrayIcon::rgba(32, 32, pixels),
        )
        .tooltip("Aura · Rune probe")
        .menu(vec![TrayItem::action("quit", "退出探针")]);
        Tray::new(spec, move |ev| {
            if let TrayEvent::Menu(id) = ev
                && id == "quit"
            {
                app.quit();
            }
        })
        .map_err(|e| e.to_string())
    }

    fn host_message() -> Option<Value> {
        let mut line = Vec::new();
        io::stdin()
            .lock()
            .take(1024)
            .read_until(b'\n', &mut line)
            .ok()?;
        if line.last() != Some(&b'\n') {
            return None;
        }
        serde_json::from_slice(&line).ok()
    }

    fn check_fixture() -> Result<(), String> {
        // No real plugin data or credentials. Only the locally staged SDK fixture may run this.
        if fs::read_to_string("probe.fixture").as_deref().ok() != Some("aura-spike-v2")
            || host_message() != Some(json!({"type":"hello","protocol":2,"host":"dsh"}))
        {
            return Err("missing test fixture or invalid handshake".into());
        }
        Ok(())
    }

    fn host_environment() -> Result<(), String> {
        let root = PathBuf::from(env::var_os("SystemRoot").ok_or("SystemRoot")?);
        let path = PathBuf::from(env::var_os("PATH").ok_or("PATH")?);
        let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA")?);
        let system_only = path == root.join("System32");
        let sentinel = env::var_os("AURA_SPIKE_NOT_FOR_CHILD").is_some();
        let cache = local.join("AuraSpike").join("Cache");
        let attempt = fs::create_dir_all(&cache)
            .and_then(|_| fs::File::create_new(cache.join("write-test")))
            .and_then(|mut f| f.write_all(b"probe"));
        t::log(
            "environment",
            json!({"system32_only":system_only,"sentinel_leaked":sentinel,
            "cache_write":attempt.is_ok(),"os_error":attempt.err().and_then(|e|e.raw_os_error())}),
        );
        if !system_only || sentinel {
            return Err("SDK environment mismatch".into());
        }
        Ok(())
    }

    fn host_session(app: &AppHandle<Editor>) {
        if writeln!(
            io::stdout(),
            "{}",
            json!({"type":"ready","protocol":2,"host":"dsh"})
        )
        .is_err()
            || io::stdout().flush().is_err()
        {
            t::fail("cannot signal ready");
            return;
        }
        t::log("host_ready", json!({}));
        app.open();
        let reason = match host_message() {
            None => "eof",
            Some(msg) if msg == json!({"type":"shutdown"}) => "shutdown",
            _ => {
                t::fail("unexpected host command");
                "invalid"
            }
        };
        t::log("host_end", json!({"reason":reason}));
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<_> = env::args().skip(1).collect();
        let mode = Mode::parse(args.first().map(String::as_str).unwrap_or("manual"))?;
        let hold = match args.get(1) {
            Some(s) => s.parse::<u64>().map_err(|_| "invalid hold duration")?,
            None => 0,
        };
        if mode == Mode::Dsh {
            check_fixture()?;
        }
        let expect_cpu = matches!(mode, Mode::Tray | Mode::Cpu | Mode::Only | Mode::Manual);
        // Allow the final telemetry checks and error status to run after the event loop.
        rune::orderly_exit();
        t::init(std::path::Path::new("telemetry.jsonl"), expect_cpu).map_err(|e| e.to_string())?;
        t::log(
            "start",
            json!({"pid":std::process::id(),"profile":PROFILE,"case":mode.name(),"hold":hold,
                "crt_static":cfg!(target_feature="crt-static")}),
        );
        if mode == Mode::Dsh {
            host_environment()?;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let trigger = (mode == Mode::Manual).then_some(tx);
        let title = if PROFILE == "B" {
            "Aura Spike · B"
        } else {
            "Aura Spike · C"
        };
        let size = if mode.manual() {
            (796., 674.)
        } else if mode.scaled() {
            (1120., 820.)
        } else {
            (680., 500.)
        };
        let spec = AppSpec::new(title, size, || Editor::new(Mode::Tray, None), editor::view);
        let mut app = App::new_with(spec, move || Editor::new(mode, trigger))
            .args(vec![])
            .gpu_memory_policy(GpuMemoryPolicy::MemoryUsage)
            .gpu_power_preference(wgpu::PowerPreference::LowPower)
            .cpu_first(match mode {
                Mode::Warp | Mode::Dsh | Mode::Dx12 => CpuFirst::Off,
                Mode::Only | Mode::Cpu | Mode::Tray | Mode::Manual => CpuFirst::Only,
                _ => CpuFirst::Auto,
            });
        if mode == Mode::Warp {
            app = app.gpu_adapter(|infos| {
                let found = infos.iter().position(is_warp);
                t::log(
                    "warp_selection",
                    json!({"index":found,"adapters":infos.iter()
                    .map(|info|format!("{} {:?} {:?} {:04x}:{:04x}",info.name,info.backend,
                        info.device_type,info.vendor,info.device)).collect::<Vec<_>>()}),
                );
                if found.is_none() {
                    t::fail("no DX12 WARP adapter");
                }
                found
            });
        }
        if mode.editor() {
            app = editor::observe(app);
        }
        let background = !mode.editor() || mode == Mode::Dsh;
        if background {
            app = app.windowless();
        }
        if !mode.manual() {
            app = app.keep_running();
        }
        let handle = app.handle();
        if mode.manual() {
            handle.set_position(if mode == Mode::Manual {
                (24, 65)
            } else {
                (842, 65)
            });
        }
        let _tray = if background {
            let icon = tray(handle.clone())?;
            t::log("tray_created", json!({}));
            Some(icon)
        } else {
            None
        };
        if mode == Mode::Manual {
            overlay::manual_driver(handle.clone(), overlay::attach(&mut app, true), rx);
        }
        if !mode.manual() {
            let bubble = matches!(mode, Mode::Cpu | Mode::Dx12)
                .then(|| overlay::attach(&mut app, mode == Mode::Cpu));
            let (signal, ready) = mpsc::sync_channel(1);
            handle.update(move |_, _| {
                let _ = signal.try_send(());
            });
            thread::spawn(move || {
                if ready.recv_timeout(Duration::from_secs(20)).is_err() {
                    t::fail("event loop unavailable");
                    handle.quit();
                    return;
                }
                t::log("loop_ready", json!({}));
                if mode == Mode::Dsh {
                    host_session(&handle);
                } else {
                    if let Some(h) = bubble {
                        thread::sleep(Duration::from_secs(4));
                        overlay::run(&handle, h, mode == Mode::Cpu);
                    } else if mode.editor() {
                        editor::exercise(&handle, mode);
                    }
                    t::log(
                        "hold",
                        json!({"seconds":hold,"gpu_ready":rune::gpu_ready_instant().is_some()}),
                    );
                    if !t::has_failed() {
                        thread::sleep(Duration::from_secs(hold));
                    }
                }
                handle.quit();
            });
        }
        if let Err(e) = app.try_run() {
            t::fail(&e);
        }
        if t::finish() {
            Ok(())
        } else {
            Err("probe assertions failed".into())
        }
    }
}
