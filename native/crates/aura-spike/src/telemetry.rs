//! Probe-only structured log. Never write diagnostics to the host protocol pipe.
use rune::{Cx, GpuEvent, RendererKind};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

struct Log {
    origin: Instant,
    file: Mutex<File>,
    expect_cpu: bool,
}

static LOG: OnceLock<Log> = OnceLock::new();
static FAILED: AtomicBool = AtomicBool::new(false);
static STARTS: AtomicUsize = AtomicUsize::new(0);
static VIEWS: AtomicUsize = AtomicUsize::new(0);
static FRAMES: AtomicUsize = AtomicUsize::new(0);

pub fn init(path: &Path, expect_cpu: bool) -> io::Result<()> {
    let file = File::create_new(path)?;
    let _ = LOG.set(Log {
        origin: Instant::now(),
        file: Mutex::new(file),
        expect_cpu,
    });
    rune::on_gpu(|event| {
        log("gpu", json!({"state":format!("{event:?}")}));
        if matches!(event, GpuEvent::Starting) {
            STARTS.fetch_add(1, Ordering::Relaxed);
            if cpu_required() {
                fail("GPU initialization in CPU-only scenario");
            }
        }
    });
    Ok(())
}

fn cpu_required() -> bool {
    LOG.get().is_some_and(|l| l.expect_cpu)
}

pub fn log(event: &str, data: Value) {
    let Some(l) = LOG.get() else { return };
    let mut file = l.file.lock().unwrap_or_else(|e| e.into_inner());
    let elapsed = l.origin.elapsed().as_micros();
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let row = json!({"us":elapsed,"wall_ms":wall,"event":event,"data":data});
    // A complete line becomes visible to external samplers on each write.
    let mut bytes = serde_json::to_vec(&row).expect("valid log event");
    bytes.push(b'\n');
    if file.write_all(&bytes).is_err() {
        FAILED.store(true, Ordering::Relaxed);
    }
}

pub fn fail(message: &str) {
    FAILED.store(true, Ordering::Relaxed);
    log("failure", json!({"message":message}));
}

pub fn has_failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}

pub fn view<T: 'static>(cx: &Cx<T>, surface: &str, index: usize) {
    let kind = cx.renderer_kind();
    let info = cx.gpu_adapter_info();
    let (w, h) = cx.window_size();
    VIEWS.fetch_add(1, Ordering::Relaxed);
    log(
        "view",
        json!({
            "surface":surface, "index":index, "width":w, "height":h,"scale":cx.env().scale,
            "renderer":format!("{kind:?}"), "tier":format!("{:?}",cx.render_tier()),
            "adapter":info.map(|i|i.name.as_str()),"backend":info.map(|i|format!("{:?}",i.backend)),
            "device":info.map(|i|format!("{:?}",i.device_type)), "vendor":info.map(|i|i.vendor)
        }),
    );
    if cpu_required() && (kind != RendererKind::Cpu || info.is_some()) {
        fail("unexpected GPU renderer in CPU-only scenario");
    }
}

pub fn drawn(index: usize, y: Option<f64>, max_y: Option<f64>, zoom: f32) {
    FRAMES.fetch_add(1, Ordering::Relaxed);
    log(
        "drawn",
        json!({"index":index,"scroll_y":y,"max_y":max_y,"zoom":zoom}),
    );
}
pub fn frames() -> usize {
    FRAMES.load(Ordering::Relaxed)
}

pub fn finish() -> bool {
    let ready = rune::gpu_ready_instant().is_some();
    if cpu_required() && ready {
        fail("unexpected GPU device");
    }
    log(
        "exit",
        json!({"gpu_starts":STARTS.load(Ordering::Relaxed),"gpu_ready":ready,
         "views":VIEWS.load(Ordering::Relaxed),"frames":frames(),"failed":FAILED.load(Ordering::Relaxed)}),
    );
    !FAILED.load(Ordering::Relaxed)
}
