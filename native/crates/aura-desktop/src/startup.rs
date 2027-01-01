//! Errors before storage binding must not access the profile. Use only fixed
//! messages here, including on a GUI launch with no stderr attached.
use aura_runtime::diagnostics::{self, Code};

pub fn language() -> &'static str {
    // SAFETY: this Win32 query has no parameters or lifetime requirements.
    let lang = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if lang & 0x3ff == 4 { "zh-CN" } else { "en" }
}

pub fn message(code: Code) -> &'static str {
    match code {
        Code::Instance => "无法取得单实例锁。请先从托盘退出其他版本的 Aura，再重新启动。",
        Code::Storage => "无法安全访问 Aura 数据目录。请检查目录权限、符号链接和联接后重试。",
        Code::SettingsConflict => {
            "配置与翻译方案不一致或已更改。请保留原文件，核对同一次备份中的 config.json 和 profiles.json 后重新启动。"
        }
        Code::Config | Code::Profiles => {
            "无法读取设置或方案。请保留原文件，检查文件权限、版本和本机备份后重新启动。"
        }
        Code::Window => "无法显示 Aura 窗口。请重新启动应用，或检查显示设置。",
        Code::Tray => "无法创建 Aura 托盘图标。请重新启动资源管理器后重试。",
        _ => "Aura 启动失败。请退出其他实例后重试，并检查本机诊断日志。",
    }
}

pub fn report(code: Code, login: bool) -> String {
    diagnostics::record(code);
    let text = crate::i18n::text(language(), message(code));
    if cfg!(feature = "standalone-package") && !login {
        use windows::{
            Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
            core::{HSTRING, w},
        };
        // SAFETY: both strings remain alive throughout this synchronous dialog.
        unsafe {
            let _ = MessageBoxW(
                None,
                &HSTRING::from(text),
                w!("Aura Translation"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    text.to_owned()
}
