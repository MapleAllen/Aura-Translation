//! Shared by both shells after binding their storage scope. Paths, errors,
//! provider messages and panic payloads are never part of a log entry.
use super::Code;
use crate::scope;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

const MAX_BYTES: u64 = 256 * 1024;
const FILES: [&str; 3] = ["aura.log", "aura.1.log", "aura.2.log"];
const RECENT: usize = 8;
static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

#[derive(Serialize, Deserialize)]
struct Entry {
    time: u64,
    code: Code,
}

#[derive(Default)]
struct Log {
    recent: VecDeque<Code>,
}

fn files() -> io::Result<[PathBuf; 3]> {
    let dir = scope::logs_dir().ok_or(io::ErrorKind::PermissionDenied)?;
    // A leaf may itself be a link even when the directory was safe at startup.
    let paths = FILES.map(|name| dir.join(name));
    for path in &paths {
        scope::check(path).map_err(io::Error::other)?;
    }
    Ok(paths)
}

impl Log {
    fn load() -> Self {
        let mut log = Self::default();
        if let Ok(paths) = files() {
            for path in paths.iter().rev() {
                let Ok(file) = fs::File::open(path) else {
                    continue;
                };
                let mut bytes = Vec::new();
                if file.take(MAX_BYTES).read_to_end(&mut bytes).is_err() {
                    continue;
                }
                for line in bytes.split(|byte| *byte == b'\n') {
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
        fs::create_dir_all(scope::logs_dir().ok_or(io::ErrorKind::PermissionDenied)?)?;
        let paths = files()?;
        let mut line = serde_json::to_vec(&Entry {
            time: crate::desktop::now(),
            code,
        })?;
        line.push(b'\n');
        if fs::metadata(&paths[0])
            .is_ok_and(|m| m.len().saturating_add(line.len() as u64) > MAX_BYTES)
        {
            for pair in paths.windows(2).rev() {
                if let Err(e) = fs::rename(&pair[0], &pair[1]) {
                    if e.kind() != io::ErrorKind::NotFound {
                        return Err(e);
                    }
                }
            }
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&paths[0])?
            .write_all(&line)
    }

    fn summary(&self) -> String {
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

pub fn start() {
    LOG.get_or_init(|| Mutex::new(Log::load()));
    record(Code::Started);
}

pub fn record(code: Code) {
    if let Some(log) = LOG.get() {
        if let Ok(mut writer) = log.lock() {
            let _ = writer.append(code);
        }
    }
}

pub fn summary_codes() -> String {
    LOG.get()
        .and_then(|log| log.lock().ok().map(|writer| writer.summary()))
        .unwrap_or_default()
}

/// Install only after scope binding. Never block on the panicking writer's lock.
pub fn install_panic_hook() {
    #[cfg(debug_assertions)]
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |_info| {
        if let Some(log) = LOG.get() {
            if let Ok(mut writer) = log.try_lock() {
                let _ = writer.append(Code::Panic);
            }
        } else {
            let _ = Log::default().append(Code::Panic);
        }
        #[cfg(debug_assertions)]
        previous(_info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_panic_log_contains_only_time_and_code() {
        const CHILD: &str = "AURA_DIAGNOSTIC_HOOK_FIXTURE";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "diagnostics::log::tests::scoped_panic_log_contains_only_time_and_code",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("panic hook fixture checked"));
            return;
        }
        start();
        install_panic_hook();
        let result = std::panic::catch_unwind(|| panic!("synthetic-key-and-private-clipboard"));
        assert!(result.is_err());
        let contents = fs::read_to_string(&files().unwrap()[0]).unwrap();
        let entries: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["code"], "STARTED");
        assert_eq!(entries[1]["code"], "PANIC");
        assert!(entries
            .iter()
            .all(|e| e.as_object().unwrap().len() == 2 && e["time"].is_u64()));
        assert_eq!(summary_codes(), "PANIC");
        println!("panic hook fixture checked");
    }

    #[test]
    fn rotation_and_recovery_never_replay_file_contents() {
        let dir = scope::logs_dir().unwrap();
        fs::create_dir_all(&dir).unwrap();
        let mut log = Log::load();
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
        let mut recovered = Log::load();
        recovered.remember(Code::NetworkTls);
        recovered.remember(Code::UpdateProxy);
        assert_eq!(recovered.summary(), "UPDATE_PROXY, NETWORK_TLS, PANIC");
    }
}
