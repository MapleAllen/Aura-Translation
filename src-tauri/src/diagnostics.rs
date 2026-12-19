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
    Network,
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
    dirs::data_local_dir().map(|p| p.join("aura-translation").join("logs"))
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
            .map(|c| format!("{c:?}"))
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
    record(match kind {
        FrontendError::Error => Code::FrontendError,
        FrontendError::Rejection => Code::FrontendRejection,
    });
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
        assert_eq!(Log::new(Some(dir)).summary_codes(), "Panic");
        assert!(serde_json::from_str::<FrontendError>("\"user input\"").is_err());
        assert_eq!(numeric_version("123.0.1.0"), "123.0.1.0");
        assert_eq!(numeric_version("123.0 private"), "unknown");
    }
}
