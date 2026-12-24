//! Local operational diagnostics. Only closed enums and numbers can reach disk.
//! Never format a payload, panic message, stack, path, exception or server response.
use crate::{desktop, RuntimeState, SETTINGS_WINDOW_LABEL};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

const MAX_BYTES: u64 = 256 * 1024;
const FILES: [&str; 3] = ["aura.log", "aura.1.log", "aura.2.log"];
const RECENT: usize = 8;
static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code)]
pub(crate) enum Code {
    Started,
    Panic,
    FrontendError,
    FrontendRejection,
    ClipboardWrite,
    ClipboardListener,
    ForegroundListener,
    Config,
    Profiles,
    History,
    Tray,
    Window,
    Selection,
    Hotkey,
    CredentialOpen,
    CredentialRead,
    CredentialWrite,
    CredentialDelete,
    CredentialCommit,
    UpdateCheck,
    UpdateAsset,
    UpdateDownload,
    UpdateSignature,
    UpdateInstall,
    UpdateTimeout,
    UpdateTls,
    UpdateProxy,
    Network,
    NetworkTimeout,
    NetworkTls,
    NetworkProxy,
    Autostart,
    McpJob,
    Daemon,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    time: u64,
    code: Code,
}

struct Log {
    directory: Option<PathBuf>,
    recent: VecDeque<Code>,
}

fn logs_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|p| p.join(crate::config::data_folder()).join("logs"))
}

impl Log {
    fn new(directory: Option<PathBuf>) -> Self {
        let mut log = Self {
            directory,
            recent: VecDeque::new(),
        };
        if let Some(dir) = log.directory.clone() {
            for name in FILES.iter().rev() {
                let Ok(file) = fs::File::open(dir.join(name)) else {
                    continue;
                };
                let mut bytes = Vec::new();
                if file.take(MAX_BYTES).read_to_end(&mut bytes).is_err() {
                    continue;
                }
                // Treat existing files as untrusted. Only re-use recognised codes.
                for line in bytes.split(|b| *b == b'\n') {
                    if let Ok(entry) = serde_json::from_slice::<Entry>(line) {
                        log.remember(entry.code);
                    }
                }
            }
        }
        log
    }

    fn remember(&mut self, code: Code) {
        if code != Code::Started {
            if self.recent.len() == RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back(code);
        }
    }

    fn append(&mut self, code: Code) -> io::Result<()> {
        self.remember(code);
        let Some(dir) = &self.directory else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        let mut line = serde_json::to_vec(&Entry {
            time: desktop::now(),
            code,
        })?;
        line.push(b'\n');
        let path = dir.join(FILES[0]);
        if fs::metadata(&path).is_ok_and(|m| m.len().saturating_add(line.len() as u64) > MAX_BYTES)
        {
            for pair in FILES.windows(2).rev() {
                if let Err(e) = fs::rename(dir.join(pair[0]), dir.join(pair[1])) {
                    if e.kind() != io::ErrorKind::NotFound {
                        return Err(e);
                    }
                }
            }
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(&line)
    }

    fn summary_codes(&self) -> String {
        self.recent
            .iter()
            .rev()
            .filter_map(|code| match serde_json::to_value(code) {
                Ok(serde_json::Value::String(name)) => Some(name),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub(crate) fn start() {
    LOG.get_or_init(|| Mutex::new(Log::new(logs_dir())));
    record(Code::Started);
}

pub(crate) fn record(code: Code) {
    if let Some(log) = LOG.get() {
        if let Ok(mut writer) = log.lock() {
            let _ = writer.append(code);
        }
    }
}

pub(crate) fn install_panic_hook() {
    #[cfg(debug_assertions)]
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |_info| {
        // Never wait for the panicking thread's own lock.
        if let Some(log) = LOG.get() {
            if let Ok(mut writer) = log.try_lock() {
                let _ = writer.append(Code::Panic);
            }
        } else {
            let _ = Log {
                directory: logs_dir(),
                recent: VecDeque::new(),
            }
            .append(Code::Panic);
        }
        #[cfg(debug_assertions)]
        previous(_info);
    }));
}

pub(crate) fn daemon(code: &str) {
    record(match code.split('-').next() {
        Some("config") => Code::Config,
        Some("profile" | "profiles") => Code::Profiles,
        Some("history") => Code::History,
        Some("secret" | "credential") => Code::CredentialCommit,
        Some("selection") => Code::Selection,
        Some("hotkey") => Code::Hotkey,
        Some("tray") => Code::Tray,
        Some("translation" | "settings" | "exit") => Code::Window,
        _ => Code::Daemon,
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FrontendError {
    Error,
    Rejection,
}

#[tauri::command]
pub(crate) fn report_frontend_error(kind: FrontendError) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !admit_frontend_error(&LAST, Instant::now()) {
        return;
    }
    record(match kind {
        FrontendError::Error => Code::FrontendError,
        FrontendError::Rejection => Code::FrontendRejection,
    });
}

fn admit_frontend_error(last: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let Ok(mut last) = last.try_lock() else {
        return false;
    };
    if last.is_some_and(|time| now.saturating_duration_since(time) < Duration::from_secs(30)) {
        return false;
    }
    *last = Some(now);
    true
}

// Inspect typed errors only. Never format a URL, OS error, header, certificate
// or message. TLS can be nested inside an io::Error from the connector.
fn is_tls_error(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if current.is::<native_tls::Error>() {
            return true;
        }
        if let Some(io) = current.downcast_ref::<io::Error>() {
            if let Some(inner) = io.get_ref() {
                cause = Some(inner);
                continue;
            }
        }
        cause = current.source();
    }
    false
}

pub(crate) fn transport_code(
    error: &reqwest::Error,
    route: Option<&crate::network::Route>,
    fallback: Code,
) -> Code {
    let update = matches!(fallback, Code::UpdateCheck | Code::UpdateDownload);
    if error.is_timeout() {
        if update {
            Code::UpdateTimeout
        } else {
            Code::NetworkTimeout
        }
    } else if is_tls_error(error) {
        if update {
            Code::UpdateTls
        } else {
            Code::NetworkTls
        }
    } else if error.status() == Some(reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED)
        || (error.is_connect()
            && route.is_some_and(|r| error.url().is_some_and(|u| r.uses_proxy(u))))
    {
        if update {
            Code::UpdateProxy
        } else {
            Code::NetworkProxy
        }
    } else {
        fallback
    }
}

pub(crate) fn service_failure(error: &reqwest::Error, config: Option<&crate::AppConfig>) {
    let route = config
        .filter(|_| error.is_connect())
        .and_then(|c| crate::network::Route::for_service(c).ok());
    record(transport_code(error, route.as_ref(), Code::Network));
}

pub(crate) fn http_status(status: reqwest::StatusCode) {
    if status == reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        record(Code::NetworkProxy);
    }
}

#[cfg(windows)]
fn platform() -> String {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let version = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build = version
        .as_ref()
        .ok()
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_default();
    let revision = version
        .ok()
        .and_then(|k| k.get_value::<u32, _>("UBR").ok())
        .unwrap_or_default();
    format!("Windows build {build}.{revision}")
}

fn numeric_version(value: &str) -> &str {
    if !value.is_empty() && value.len() <= 40 && value.split('.').all(|n| n.parse::<u32>().is_ok())
    {
        value
    } else {
        "unknown"
    }
}

fn authorize(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == SETTINGS_WINDOW_LABEL {
        Ok(())
    } else {
        Err("请从设置窗口操作。".into())
    }
}

#[tauri::command]
pub(crate) async fn copy_diagnostics(window: WebviewWindow) -> Result<(), String> {
    authorize(&window)?;
    #[cfg(windows)]
    let os = platform();
    #[cfg(not(windows))]
    let os = std::env::consts::OS;
    let webview = tauri::webview_version().unwrap_or_default();
    let scale = window
        .scale_factor()
        .map(|v| format!("{:.0}%", v * 100.))
        .unwrap_or_else(|_| "unknown".into());
    let codes = LOG
        .get()
        .and_then(|log| log.lock().ok().map(|log| log.summary_codes()))
        .unwrap_or_default();
    let summary = format!(
        "Aura Translation {} ({})\n{os}\n{} {}\nScale {scale}\nRecent [{}]",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        if cfg!(windows) { "WebView2" } else { "WebView" },
        numeric_version(&webview),
        codes
    );
    crate::copy_result_to_clipboard(
        window.app_handle().clone(),
        window.state::<RuntimeState>(),
        summary,
    )
    .await
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Folder {
    Logs,
    Data,
}

#[cfg(windows)]
#[tauri::command]
pub(crate) fn open_local_folder(window: WebviewWindow, folder: Folder) -> Result<(), String> {
    authorize(&window)?;
    let dir = match folder {
        Folder::Logs => logs_dir(),
        Folder::Data => Some(crate::config::settings_dir()),
    }
    .filter(|path| path.is_absolute())
    .ok_or("目录不可用")?;
    open_folder(&dir)
}

#[cfg(windows)]
fn open_folder(dir: &Path) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").ok_or("未找到资源管理器")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建目录")?;
    std::process::Command::new(PathBuf::from(windows).join("explorer.exe"))
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|_| "无法打开目录".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_reopens_after_thirty_seconds_without_blocking_concurrent_calls() {
        let now = Instant::now();
        let last = Mutex::new(None);
        assert!(admit_frontend_error(&last, now));
        assert!(!admit_frontend_error(&last, now + Duration::from_secs(29)));
        assert!(admit_frontend_error(&last, now + Duration::from_secs(30)));
        let _busy = last.lock().unwrap();
        assert!(!admit_frontend_error(&last, now + Duration::from_secs(60)));
    }

    #[test]
    fn native_frontend_error_limit_is_shared_across_windows_and_event_kinds() {
        const CHILD: &str = "AURA_DIAGNOSTIC_RATE_FIXTURE";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "diagnostics::tests::native_frontend_error_limit_is_shared_across_windows_and_event_kinds", "--nocapture"])
                .env(CHILD, "1").output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("verified rate limit"));
            return;
        }
        let dir = crate::config::TestDirectory::new();
        assert!(LOG.set(Mutex::new(Log::new(Some(dir.0.clone())))).is_ok());
        for _ in 0..32 {
            report_frontend_error(FrontendError::Error);
            report_frontend_error(FrontendError::Rejection);
        }
        record(Code::Hotkey);
        let contents = fs::read_to_string(dir.0.join(FILES[0])).unwrap();
        assert_eq!(
            contents.lines().count(),
            2,
            "a burst should write one frontend event and preserve backend errors"
        );
        assert!(contents.contains("FRONTEND_ERROR") && contents.contains("HOTKEY"));
        println!("verified rate limit");
    }

    async fn failed_request(kind: &str) -> (reqwest::Error, crate::network::Route) {
        use crate::network::{ProxySettings, Route};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let route = if kind == "proxy" {
            Route::resolve(
                &ProxySettings::Custom {
                    url: format!("http://{address}"),
                },
                false,
            )
            .unwrap()
        } else {
            Route::Direct
        };
        let target = match kind {
            "proxy" => "https://example.invalid/private-test-only".to_string(),
            "tls" => format!("https://{address}/private-test-only"),
            _ => format!("http://{address}/private-test-only"),
        };
        let client = route
            .apply(reqwest::Client::builder())
            .timeout(if kind == "timeout" {
                Duration::from_millis(500)
            } else {
                Duration::from_secs(4)
            })
            .build()
            .unwrap();
        let worker =
            async {
                let (mut connection, _) = server.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                assert!(connection.read(&mut buf).await.unwrap() > 0);
                match kind {
                "proxy" => connection
                    .write_all(
                        b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                    )
                    .await
                    .unwrap(),
                "tls" => connection.write_all(&[21, 3, 3, 0, 2, 2, 40]).await.unwrap(),
                _ => tokio::time::sleep(Duration::from_millis(650)).await,
            }
            };
        let (response, ()) = tokio::time::timeout(Duration::from_secs(6), async {
            tokio::join!(client.get(target).send(), worker)
        })
        .await
        .expect("loopback request did not finish");
        (response.unwrap_err(), route)
    }

    #[tokio::test]
    async fn transport_failures_only_produce_fixed_service_and_update_codes() {
        for kind in ["timeout", "proxy", "tls"] {
            let (error, route) = failed_request(kind).await;
            for (stage, prefix) in [
                (Code::Network, "NETWORK"),
                (Code::UpdateCheck, "UPDATE"),
                (Code::UpdateDownload, "UPDATE"),
            ] {
                let code = transport_code(&error, Some(&route), stage);
                assert_eq!(
                    serde_json::to_value(code).unwrap(),
                    format!("{prefix}_{}", kind.to_ascii_uppercase())
                );
            }
        }
    }

    #[test]
    fn panic_hook_records_only_the_time_and_event_code() {
        // The panic hook and LOG are process-wide. Keep them out of every other
        // test, and never write this fixture to the user's actual logs.
        const CHILD: &str = "AURA_DIAGNOSTIC_HOOK_FIXTURE";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "diagnostics::tests::panic_hook_records_only_the_time_and_event_code",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("panic hook fixture checked"));
            return;
        }
        let dir = crate::config::TestDirectory::new();
        assert!(LOG.set(Mutex::new(Log::new(Some(dir.0.clone())))).is_ok());
        install_panic_hook();
        let result = std::panic::catch_unwind(|| panic!("synthetic-key-and-private-clipboard"));
        assert!(result.is_err());
        let line = fs::read_to_string(dir.0.join(FILES[0])).unwrap();
        let entry: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(entry.as_object().unwrap().len(), 2);
        assert!(entry["time"].is_u64());
        assert_eq!(entry["code"], "PANIC");
        println!("panic hook fixture checked");
    }

    #[test]
    fn rotation_and_recovery_never_replay_file_contents() {
        let dir = crate::config::settings_dir().join("diagnostics");
        fs::create_dir_all(&dir).unwrap();
        let mut log = Log::new(Some(dir.clone()));
        for i in 0..5 {
            fs::File::create(dir.join(FILES[0]))
                .unwrap()
                .set_len(MAX_BYTES)
                .unwrap();
            log.append(if i == 4 { Code::Panic } else { Code::History })
                .unwrap();
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), FILES.len());
        let path = dir.join(FILES[0]);
        let output = fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<Entry>(&output).unwrap().code,
            Code::Panic
        );
        fs::write(
            &path,
            format!("{output}{{\"time\":0,\"code\":\"sk-never-echo\"}}\n"),
        )
        .unwrap();
        let mut recovered = Log::new(Some(dir));
        recovered.remember(Code::NetworkTls);
        recovered.remember(Code::UpdateProxy);
        assert_eq!(
            recovered.summary_codes(),
            "UPDATE_PROXY, NETWORK_TLS, PANIC"
        );
        assert!(serde_json::from_str::<FrontendError>("\"user input\"").is_err());
        assert_eq!(numeric_version("123.0.1.0"), "123.0.1.0");
        assert_eq!(numeric_version("123.0 private"), "unknown");
    }
}
