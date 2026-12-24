//! Login items are created only by an explicit preference change in the dashboard.
use tauri::WebviewWindow;

#[derive(serde::Serialize, Debug, Default, PartialEq, Eq)]
pub(crate) struct LoginItem {
    enabled: bool,
    registered: bool,
    stale: bool,
    blocked: bool,
}

fn failure(_: std::io::Error) -> String {
    crate::diagnostics::record(crate::diagnostics::Code::Autostart);
    "无法访问开机启动设置。请检查系统权限或同名启动项。".into()
}

#[tauri::command]
pub(crate) fn get_autostart() -> Result<LoginItem, String> {
    if crate::capabilities::harness_managed() {
        return Ok(LoginItem::default());
    }
    #[cfg(windows)]
    return platform::current().map_err(failure);
    #[cfg(not(windows))]
    platform::current()
        .map(|enabled| LoginItem {
            enabled,
            registered: enabled,
            ..Default::default()
        })
        .map_err(failure)
}

#[tauri::command]
pub fn set_autostart(window: WebviewWindow, enabled: bool) -> Result<(), String> {
    if crate::capabilities::harness_managed() {
        return Err("请在 DeepSeek Harness 中管理 Aura 插件。".into());
    }
    if crate::capabilities::scoop_managed() {
        return Err("请通过 Windows 启动文件夹管理 Scoop 快捷方式。".into());
    }
    if window.label() != "settings" {
        return Err("请从仪表盘更改开机启动".into());
    }
    platform::set(enabled).map_err(failure)
}

#[cfg(windows)]
mod platform {
    use super::LoginItem;
    use std::io::{self, ErrorKind};
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY},
        RegKey,
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Aura Translation";

    fn command() -> io::Result<String> {
        let exe = std::env::current_exe()?;
        let path = exe
            .to_str()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "程序路径无效"))?;
        Ok(format!("\"{path}\" --login"))
    }

    fn inspect(
        value: Option<&str>,
        current: &str,
        approval: Option<&[u8]>,
    ) -> io::Result<LoginItem> {
        let Some(value) = value else {
            return Ok(LoginItem::default());
        };
        let stale = !value.eq_ignore_ascii_case(current);
        if stale {
            // Never replace or erase a different command using the same value name.
            let owned = value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix("\" --login"))
                .filter(|s| !s.contains('"') && std::path::Path::new(s).is_absolute())
                .and_then(|s| std::path::Path::new(s).file_name()?.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("aura-translation.exe"));
            if !owned {
                return Err(io::Error::new(ErrorKind::AlreadyExists, "同名启动项"));
            }
        }
        // StartupApproved is an implementation detail. Never edit it to bypass
        // a user's choice. Treat unfamiliar values as unconfirmed, not enabled.
        let blocked = approval.is_some_and(|v| !matches!(v, [2 | 6, 0, 0, 0, ..]));
        Ok(LoginItem {
            enabled: !stale && !blocked,
            registered: true,
            stale,
            blocked,
        })
    }

    fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn current() -> io::Result<LoginItem> {
        let key = RegKey::predef(HKEY_CURRENT_USER);
        let value: Option<String> = optional(
            key.open_subkey_with_flags(RUN, KEY_READ)
                .and_then(|k| k.get_value(NAME)),
        )?;
        if value.is_none() {
            return Ok(LoginItem::default());
        }
        let approval = optional(
            key.open_subkey_with_flags(APPROVED, KEY_READ)
                .and_then(|k| k.get_raw_value(NAME)),
        )?;
        let bytes = approval.as_ref().map(|v| {
            if v.vtype == REG_BINARY {
                v.bytes.as_slice()
            } else {
                &[]
            }
        });
        inspect(value.as_deref(), &command()?, bytes)
    }

    pub fn set(enabled: bool) -> io::Result<()> {
        let key = RegKey::predef(HKEY_CURRENT_USER);
        let item = current()?;
        if enabled {
            key.create_subkey_with_flags(RUN, KEY_SET_VALUE)?
                .0
                .set_value(NAME, &command()?)
        } else if item.registered {
            optional(
                key.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                    .delete_value(NAME),
            )
            .map(|_| ())
        } else {
            Ok(())
        }
    }

    #[test]
    fn recognizes_stale_login_without_overwriting_unrelated_commands() {
        let now = r#""D:\New\Aura-Translation.exe" --login"#;
        let old = r#""C:\Old Folder\aura-translation.exe" --login"#;
        assert!(inspect(Some(now), now, None).unwrap().enabled);
        assert!(
            inspect(Some(&now.to_lowercase()), now, Some(&[2, 0, 0, 0]))
                .unwrap()
                .enabled
        );
        assert_eq!(
            inspect(Some(old), now, Some(&[3, 0, 0, 0])).unwrap(),
            LoginItem {
                enabled: false,
                registered: true,
                stale: true,
                blocked: true
            }
        );
        assert!(
            !inspect(Some(now), now, Some(&[7, 0, 0, 0]))
                .unwrap()
                .enabled
        );
        assert!(!inspect(Some(now), now, Some(&[])).unwrap().enabled);
        assert!(!inspect(None, now, None).unwrap().registered);
        for other in [
            r#""C:\other.exe" --login"#,
            r#""C:\aura-translation.exe" --other"#,
            r#""C:\other.exe" "C:\aura-translation.exe" --login"#,
        ] {
            assert!(inspect(Some(other), now, None).is_err());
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
