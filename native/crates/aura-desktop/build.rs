#[cfg(not(any(feature = "dsh-package", feature = "standalone-package")))]
fn main() {}

#[cfg(any(feature = "dsh-package", feature = "standalone-package"))]
fn main() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-changed=../../../package.json");
    println!("cargo:rerun-if-changed=../../../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed=windows.rc.in");
    // Keep the Windows file version tied to the desktop sources. The plugin
    // archive and its optional native packages have their own preview version.
    let package: serde_json::Value =
        serde_json::from_str(include_str!("../../../package.json")).unwrap();
    let version = package["version"].as_str().unwrap();
    println!("cargo:rustc-env=AURA_VERSION={version}");
    let (release, rc) = version.split_once("-rc.").unwrap_or((version, "0"));
    let parts: Vec<u16> = release
        .split('.')
        .chain([rc])
        .map(|v| v.parse().expect("Windows version component"))
        .collect();
    assert_eq!(parts.len(), 4);
    let numbers = parts
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("aura.rc");
    let (name, exe) = if cfg!(feature = "dsh-package") {
        ("Aura Translation for DSH (Rune)", "aura-dsh.exe")
    } else {
        ("Aura Translation", "aura-translation.exe")
    };
    fs::write(
        &resource,
        include_str!("windows.rc.in")
            .replace("@NAME@", name)
            .replace("@EXE@", exe)
            .replace("@NUMBERS@", &numbers)
            .replace("@VERSION@", version),
    )
    .unwrap();
    // find_windows_sdk expects a bare architecture. The build script and rc
    // both run on the host even when cross-compiling for Windows ARM64.
    let rc = find_msvc_tools::find_windows_sdk(env::consts::ARCH)
        .and_then(|sdk| sdk.path().map(|p| p.join("rc.exe")).find(|p| p.is_file()))
        .unwrap_or_else(|| "rc.exe".into());
    let res = resource.with_extension("res");
    let status = std::process::Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(resource)
        .status()
        .expect("Windows resource compiler required");
    assert!(status.success(), "Windows resource compilation failed");
    println!("cargo:rustc-link-arg-bin=aura-desktop={}", res.display());
}
