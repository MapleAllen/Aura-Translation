//! Only the settings window may request checks or approve a previously offered build.
//! The release feed receives no translation, provider, credential or clipboard data.
use super::*;
use std::sync::Mutex as SyncMutex;
use tauri_plugin_updater::{Update, UpdaterExt};

const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const FAILURE: &str = "无法检查更新，请稍后重试。";

#[derive(Clone, Copy, Default, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    Available,
    Installing,
    Failed,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Status {
    phase: Phase,
    version: Option<String>,
}

#[derive(Default)]
struct Session {
    phase: Phase,
    offer: Option<Update>,
    exit: Option<(u32, oneshot::Sender<bool>)>,
}

impl Session {
    fn status(&self) -> Status {
        Status {
            phase: self.phase,
            version: self.offer.as_ref().map(|u| u.version.clone()),
        }
    }
    fn publish(&mut self, app: &AppHandle, phase: Phase) {
        self.phase = phase;
        let _ = app.emit_to(
            tauri::EventTarget::webview_window(SETTINGS_WINDOW_LABEL),
            "update-status",
            self.status(),
        );
    }
}

struct Updates {
    session: SyncMutex<Session>,
    enabled: watch::Sender<bool>,
}

pub fn preference_changed(app: &AppHandle, enabled: bool) {
    if let Some(state) = app.try_state::<Updates>() {
        state.enabled.send_if_modified(|previous| {
            let changed = *previous != enabled;
            *previous = enabled;
            changed
        });
    }
}

pub fn start(app: &AppHandle, enabled: bool) {
    let (tx, mut rx) = watch::channel(enabled);
    app.manage(Updates {
        session: SyncMutex::default(),
        enabled: tx,
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let enabled = *rx.borrow_and_update();
            if enabled {
                let _ = check(&app, true).await;
                tokio::select! {
                    result = rx.changed() => if result.is_err() {break},
                    _ = tokio::time::sleep(INTERVAL) => {}
                }
            } else if rx.changed().await.is_err() {
                break;
            }
        }
    });
}

fn authorize(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != SETTINGS_WINDOW_LABEL {
        return Err("请在设置窗口中检查或安装更新。".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn update_status(window: WebviewWindow) -> Result<Status, String> {
    authorize(&window)?;
    let state = window.state::<Updates>();
    let status = state.session.lock().unwrap().status();
    Ok(status)
}

#[tauri::command]
pub(crate) async fn check_for_update(window: WebviewWindow) -> Result<(), String> {
    authorize(&window)?;
    check(window.app_handle(), false).await
}

fn trusted_asset(version: &str, url: &url::Url) -> bool {
    !version.is_empty() && version.bytes().all(|c| c.is_ascii_digit() || c == b'.') &&
        url.as_str() == format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v{version}/Aura-Translation_{version}_x64-setup.exe")
}

async fn check(app: &AppHandle, automatic: bool) -> Result<(), String> {
    let state = app.state::<Updates>();
    {
        let mut s = state.session.lock().unwrap();
        if (automatic && !*state.enabled.borrow())
            || matches!(s.phase, Phase::Checking | Phase::Installing)
        {
            return Ok(());
        }
        s.publish(app, Phase::Checking);
    }
    let result = async {
        let updater = app
            .updater_builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        updater.check().await
    }
    .await;
    let mut s = state.session.lock().unwrap();
    if automatic && !*state.enabled.borrow() {
        let phase = if s.offer.is_some() {
            Phase::Available
        } else {
            Phase::Idle
        };
        s.publish(app, phase);
        return Ok(());
    }
    match result {
        Ok(Some(mut update))
            if trusted_asset(&update.version, &update.download_url)
                && !update.signature.is_empty() =>
        {
            let notify = automatic
                && s.offer
                    .as_ref()
                    .is_none_or(|old| old.version != update.version);
            update.timeout = Some(Duration::from_secs(240));
            s.offer = Some(update);
            s.publish(app, Phase::Available);
            drop(s);
            if notify && current_config(app).notifications_enabled {
                notify_shell_background(
                    app,
                    "Aura Translation 有新版本",
                    "打开「关于」查看并确认安装。",
                    &[SETTINGS_WINDOW_LABEL],
                );
            }
        }
        Ok(None) => {
            s.offer = None;
            s.publish(app, Phase::Current);
        }
        _ => {
            s.offer = None;
            s.publish(app, Phase::Failed);
            return Err(FAILURE.into());
        }
    }
    Ok(())
}

// Match the editor's normal unsaved-draft prompt to this particular installation.
// A rejection (or an unrelated future exit) must never install a cached update.
pub fn resolve_exit(app: &AppHandle, id: u32, decision: ExitDecision) -> bool {
    if decision == ExitDecision::Prompt {
        return false;
    }
    let state = app.state::<Updates>();
    let mut s = state.session.lock().unwrap();
    if s.exit.as_ref().is_some_and(|(pending, _)| *pending == id) {
        if let Some((_, tx)) = s.exit.take() {
            let _ = tx.send(decision == ExitDecision::Exit);
        }
        return true;
    }
    false
}

async fn approved_exit(app: &AppHandle) -> bool {
    let Some(editor) = app.get_webview_window(TRANSLATION_WINDOW_LABEL) else {
        return true;
    };
    let (tx, rx) = oneshot::channel();
    request_editor_exit(app, &editor, |id| {
        app.state::<Updates>().session.lock().unwrap().exit = Some((id, tx));
    });
    rx.await.unwrap_or(false)
}

#[tauri::command]
pub(crate) async fn install_update(window: WebviewWindow, version: String) -> Result<(), String> {
    authorize(&window)?;
    let app = window.app_handle();
    let state = app.state::<Updates>();
    let update = {
        let mut s = state.session.lock().unwrap();
        let offer = s
            .offer
            .as_ref()
            .filter(|u| s.phase == Phase::Available && u.version == version)
            .cloned()
            .ok_or("版本已变化，请重新检查。")?;
        s.publish(app, Phase::Installing);
        offer
    };
    // The plugin checks the downloaded bytes against the embedded public key.
    let result = match update.download(|_, _| {}, || {}).await {
        Ok(bytes) if approved_exit(app).await => update
            .install(bytes)
            .map_err(|_| "安装程序未能启动，请稍后重试。".into()),
        Ok(_) => Ok(()),
        Err(_) => Err("下载或签名验证失败，未安装更新。".into()),
    };
    state.session.lock().unwrap().publish(app, Phase::Available);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_and_only_own_versioned_windows_installer() {
        let prefs: desktop::Preferences = serde_json::from_str("{}").unwrap();
        assert!(!prefs.check_updates);
        let asset = "https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.1/Aura-Translation_0.4.1_x64-setup.exe";
        assert!(trusted_asset("0.4.1", &asset.parse().unwrap()));
        assert!(!trusted_asset("0.4.0", &asset.parse().unwrap()));
        for bad in [
            asset.replace("https:", "http:"),
            asset.replace("github.com", "example.org"),
            asset.replace("MapleAllen", "other"),
            asset.replace(".exe", ".zip"),
            format!("{asset}?url=x"),
        ] {
            assert!(!trusted_asset("0.4.1", &bad.parse().unwrap()));
        }
    }
}
