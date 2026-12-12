use serde::Serialize;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum FeatureCapability {
    Ready,
    Unsupported,
}

#[derive(Serialize, Clone, Copy, Debug)]
pub struct SystemCapabilities {
    pub aura_mode: FeatureCapability,
    pub global_shortcut: FeatureCapability,
    pub manual_translation_in_settings: bool,
    pub updater: bool,
}

pub fn native_shortcuts_supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::linux_desktop::is_x11_session()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(not(any(target_os = "android", target_os = "ios")))
    }
}

pub fn automatic_clipboard_supported() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos"))
        || (cfg!(target_os = "linux") && native_shortcuts_supported())
}

#[tauri::command]
pub fn get_system_capabilities() -> SystemCapabilities {
    let availability = |supported| {
        if supported {
            FeatureCapability::Ready
        } else {
            FeatureCapability::Unsupported
        }
    };
    SystemCapabilities {
        aura_mode: availability(automatic_clipboard_supported()),
        global_shortcut: availability(native_shortcuts_supported()),
        manual_translation_in_settings: cfg!(target_os = "linux"),
        updater: cfg!(all(windows, target_arch = "x86_64")),
    }
}
