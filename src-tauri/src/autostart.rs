//! Keep WebView permissions in the legacy shell; both products share OS ownership checks.
use aura_runtime::autostart::{self, LoginItem};
use tauri::WebviewWindow;

fn failure(_: std::io::Error) -> String {
    crate::diagnostics::record(crate::diagnostics::Code::Autostart);
    "无法访问开机启动设置。请检查系统权限或同名启动项。".into()
}

#[tauri::command]
pub(crate) fn get_autostart() -> Result<LoginItem, String> {
    if crate::capabilities::host_managed() {
        return Ok(LoginItem::default());
    }
    autostart::current().map_err(failure)
}

#[tauri::command]
pub fn set_autostart(window: WebviewWindow, enabled: bool) -> Result<(), String> {
    if crate::capabilities::host_managed() {
        return Err("请在宿主应用中管理 Aura 插件。".into());
    }
    if crate::capabilities::scoop_managed() {
        return Err("请通过 Windows 启动文件夹管理 Scoop 快捷方式。".into());
    }
    if window.label() != "settings" {
        return Err("请从仪表盘更改开机启动".into());
    }
    autostart::set(enabled).map_err(failure)
}
