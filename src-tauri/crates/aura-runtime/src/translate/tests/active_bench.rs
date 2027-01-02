//! Opt-in Windows development measurements. Run this case alone, in release
//! mode. The HTTP workload uses loopback and a private settings fixture.
use super::*;
use crate::{network::Route, profiles::TranslationProfilesStore, scope::SettingsVersion};
use std::{
    hint::black_box,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::Instant,
};
use windows::Win32::System::{
    Threading::GetCurrentProcess, WindowsProgramming::QueryProcessCycleTime,
};

fn cycles() -> u64 {
    // CPU time from GetProcessTimes is too coarse for these short bursts.
    let mut count = 0;
    // SAFETY: valid pseudo handle and writable counter for the current process.
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut count).unwrap() };
    count
}

fn cost(name: &str, f: impl Fn()) {
    const COUNT: u32 = 1000;
    f();
    let start = Instant::now();
    for _ in 0..COUNT {
        f();
    }
    println!(
        "{name}: {} ns/check ({COUNT} checks)",
        (start.elapsed() / COUNT).as_nanos()
    );
}

#[tokio::test]
#[ignore = "development measurement; run alone with --release --ignored --nocapture"]
async fn active_request_cost() {
    const CHUNKS: usize = 240;
    let mut config = AppConfig {
        provider: Provider::Compatible,
        model: "fixture".into(),
        ..Default::default()
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    config.api_base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    config.save().unwrap();
    TranslationProfilesStore::default()
        .ensure_seeded_from_config(&mut config)
        .unwrap();
    let version = SettingsVersion::capture().unwrap();
    let runtime = crate::Runtime::isolated().unwrap();
    let registry = crate::request::CancellationRegistry::default();
    let remote = AppConfig {
        api_base_url: "https://example.invalid/v1".into(),
        ..config.clone()
    };
    let proxy = Route::for_service(&remote).expect("read Windows proxy policy");
    let frame = "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n";
    let end = "data: [DONE]\n\n";
    for run in 1..=3 {
        cost("settings", || assert!(black_box(version).current()));
        // Resolve policy only. No requests are ever sent to this address.
        cost("system proxy", || {
            assert!(Route::for_service(black_box(&remote)).as_ref() == Ok(&proxy))
        });
        let (_registration, signal) = registry.register(run).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let checks = calls.clone();
        let spent = Arc::new(AtomicU64::new(0));
        let elapsed = spent.clone();
        let (tx, rx) = oneshot::channel();
        let start = Instant::now();
        let cpu = cycles();
        runtime
            .submit(
                signal,
                Intent {
                    config: config.clone(),
                    text: "fixture".into(),
                    source_lang: "auto".into(),
                    target_lang: "Chinese".into(),
                    automatic: false,
                },
                TestSink::default(),
                move || {
                    checks.fetch_add(1, Ordering::Relaxed);
                    let started = Instant::now();
                    let current = version.current();
                    elapsed.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    current
                },
                move |result| {
                    let _ = tx.send(result);
                },
            )
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(10), async {
            let mut stream = accept_translation_request(&listener).await.into_inner();
            stream.set_nodelay(true).unwrap();
            let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", CHUNKS * frame.len() + end.len());
            stream.write_all(headers.as_bytes()).await.unwrap();
            let mut ticks = tokio::time::interval(Duration::from_millis(8));
            for _ in 0..CHUNKS {
                ticks.tick().await;
                stream.write_all(frame.as_bytes()).await.unwrap();
            }
            stream.write_all(end.as_bytes()).await.unwrap();
            rx.await.unwrap().unwrap()
        }).await.unwrap();
        let millions = (cycles() - cpu) as f64 / 1_000_000.;
        let check_ms = spent.load(Ordering::Relaxed) as f64 / 1_000_000.;
        assert!(!result.cancelled);
        assert_eq!(result.translated_text, "x".repeat(CHUNKS));
        println!("run {run}: {CHUNKS} SSE frames, {} checks ({check_ms:.2} ms), {millions:.1} M process cycles, {} ms wall", calls.load(Ordering::Relaxed), start.elapsed().as_millis());
    }
}
