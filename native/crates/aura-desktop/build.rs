#[cfg(not(feature = "dsh-package"))]
fn main() {}

#[cfg(feature = "dsh-package")]
fn main() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-changed=../../../package.json");
    println!("cargo:rerun-if-changed=../../../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed=dsh.rc.in");
    // Keep the Windows file version tied to the desktop sources. The plugin
    // archive and its optional native packages have their own preview version.
    let package: serde_json::Value =
        serde_json::from_str(include_str!("../../../package.json")).unwrap();
    let version = package["version"].as_str().unwrap();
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
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("aura-dsh.rc");
    fs::write(
        &resource,
        include_str!("dsh.rc.in")
            .replace("@NUMBERS@", &numbers)
            .replace("@VERSION@", version),
    )
    .unwrap();
    // rc runs on the build host, including when targeting Windows ARM64.
    let rc = find_msvc_tools::find_windows_sdk(&env::var("HOST").unwrap())
        .and_then(|sdk| sdk.path().map(|p| p.join("rc.exe")).find(|p| p.is_file()))
        .unwrap_or_else(|| "rc.exe".into());
    let res = resource.with_extension("res");
    let status = std::process::Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(resource)
        .status()
        .expect("Windows resource compiler required for DSH");
    assert!(status.success(), "DSH resource compilation failed");
    println!("cargo:rustc-link-arg-bin=aura-desktop={}", res.display());
}
