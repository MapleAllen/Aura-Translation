// Rune's Win32 event loop must run on the executable's main thread.
#[cfg(all(
    debug_assertions,
    feature = "standalone",
    not(feature = "standalone-package")
))]
#[test]
fn windows_conflict_keeps_the_previous_rune_chord_registered() {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_aura-desktop"))
        .arg("--verify-shortcut")
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Rune shortcut check timed out")
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
