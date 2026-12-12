//! Login items are created only by an explicit preference change in the dashboard.
use tauri::WebviewWindow;

#[tauri::command]
pub fn get_autostart() -> Result<bool, String> {
    platform::current().map_err(|e| format!("读取开机启动设置失败 · {e}"))
}

#[tauri::command]
pub fn set_autostart(window: WebviewWindow, enabled: bool) -> Result<(), String> {
    if window.label() != "settings" {
        return Err("请从仪表盘更改开机启动".into());
    }
    platform::set(enabled).map_err(|e| format!("更改开机启动失败 · {e}"))
}

#[cfg(windows)]
mod platform {
    use std::io::{self, ErrorKind};
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
        RegKey,
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Aura Translation";
    fn command() -> io::Result<String> {
        Ok(format!(
            "\"{}\" --login",
            std::env::current_exe()?.display()
        ))
    }

    pub fn current() -> io::Result<bool> {
        let key = RegKey::predef(HKEY_CURRENT_USER);
        match key
            .open_subkey_with_flags(RUN, KEY_READ)
            .and_then(|k| k.get_value::<String, _>(NAME))
        {
            Ok(value) => Ok(value == command()?),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn set(enabled: bool) -> io::Result<()> {
        let key = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            key.create_subkey_with_flags(RUN, KEY_SET_VALUE)?
                .0
                .set_value(NAME, &command()?)
        } else if current()? {
            key.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                .delete_value(NAME)
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use std::{
        fs,
        io::{self, ErrorKind},
        path::PathBuf,
    };

    fn entry() -> io::Result<(PathBuf, String)> {
        let path = std::env::current_exe()?;
        let exe = path
            .to_str()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "程序路径无效"))?;
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir()
                .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "未找到用户目录"))?;
            let exe = exe
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let body = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>com.aura.translation</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--login</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
            );
            Ok((
                home.join("Library/LaunchAgents/com.aura.translation.plist"),
                body,
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let root = dirs::config_dir()
                .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "未找到用户目录"))?;
            if exe.contains(['\n', '\r']) {
                return Err(io::Error::new(ErrorKind::InvalidData, "程序路径无效"));
            }
            let exe = exe
                .replace('\\', r"\\\\")
                .replace('"', r#"\\""#)
                .replace('$', r"\\$")
                .replace('%', "%%")
                .replace('`', r"\\`");
            let body=format!("[Desktop Entry]\nType=Application\nName=Aura Translation\nExec=\"{exe}\" --login\nTerminal=false\n");
            Ok((root.join("autostart/com.aura.translation.desktop"), body))
        }
    }
    pub fn current() -> io::Result<bool> {
        let (path, body) = entry()?;
        match fs::read_to_string(path) {
            Ok(value) => Ok(value == body),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    pub fn set(enabled: bool) -> io::Result<()> {
        let (path, body) = entry()?;
        if enabled {
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, body)?;
        } else if current()? {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}
