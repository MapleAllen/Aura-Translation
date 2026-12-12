use gtk::gio;
use gtk::glib::{self, variant::ToVariant};
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewWindow};

pub struct TrayAvailable(pub bool);

pub fn tray_available(app: &AppHandle) -> bool {
    app.try_state::<TrayAvailable>()
        .is_some_and(|state| state.0)
}

pub fn is_x11_session() -> bool {
    let has_display = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    x11_session(
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
        has_display("DISPLAY"),
        has_display("WAYLAND_DISPLAY") || has_display("WAYLAND_SOCKET"),
    )
}

fn x11_session(session_type: Option<&str>, x11_display: bool, wayland_display: bool) -> bool {
    x11_display
        && match session_type {
            Some("wayland") => false,
            Some("x11") => true,
            _ => !wayland_display,
        }
}

pub fn has_tray_host() -> bool {
    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return false;
    };
    bus.call_sync(
        Some(WATCHER),
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        500,
        gio::Cancellable::NONE,
    )
    .ok()
    .and_then(|reply| reply.get::<(glib::Variant,)>())
    .and_then(|(value,)| value.get::<bool>())
    .unwrap_or(false)
}

pub async fn copy_from_focused_window(app: &AppHandle, text: String) -> Result<(), String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let result = desktop_clipboard().map(|clipboard| clipboard.set_text(&text));
        let _ = sender.send(result);
    })
    .map_err(|err| err.to_string())?;
    receiver.await.map_err(|err| err.to_string())?
}

pub async fn read_editor_clipboard(window: &WebviewWindow) -> Result<Option<String>, String> {
    if !window.is_focused().map_err(|err| err.to_string())? {
        return Err("请先将焦点切换到翻译窗口。".to_string());
    }

    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || match desktop_clipboard() {
            Ok(clipboard) => clipboard.request_text(move |_, text| {
                let _ = sender.send(Ok(text.map(str::to_owned)));
            }),
            Err(err) => {
                let _ = sender.send(Err(err));
            }
        })
        .map_err(|err| err.to_string())?;
    tokio::time::timeout(Duration::from_secs(3), receiver)
        .await
        .map_err(|_| "读取剪贴板超时。".to_string())?
        .map_err(|err| err.to_string())?
}

fn desktop_clipboard() -> Result<gtk::Clipboard, String> {
    gtk::gdk::Display::default()
        .and_then(|display| gtk::Clipboard::default(&display))
        .ok_or_else(|| "无法访问当前桌面的剪贴板。".to_string())
}

#[cfg(test)]
mod tests {
    use super::x11_session;

    #[test]
    fn xwayland_does_not_enable_x11_desktop_features() {
        assert!(!x11_session(Some("wayland"), true, true));
        assert!(!x11_session(None, true, true));
        assert!(x11_session(Some("x11"), true, false));
        assert!(x11_session(None, true, false));
        assert!(!x11_session(None, false, false));
    }
}
