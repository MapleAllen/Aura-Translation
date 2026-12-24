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
    Downloading,
    Installing,
    Failed,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Status {
    phase: Phase,
    version: Option<String>,
    notes: Option<String>,
    downloaded: u64,
    total: Option<u64>,
    transfer: u32,
    retry: bool,
}

#[derive(Default)]
struct Session {
    phase: Phase,
    offer: Option<Update>,
    transfer: u32,
    downloaded: u64,
    total: Option<u64>,
    cancel: Option<oneshot::Sender<()>>,
    retry: bool,
    route: Option<network::Route>,
    exit: Option<(u32, oneshot::Sender<bool>)>,
}

impl Session {
    fn matches_route(&self, current: Result<network::Route, String>) -> bool {
        // The plugin reuses the client configurator from the check. Windows
        // Internet Settings may have changed even with "System" still selected.
        current.is_ok_and(|route| self.route.as_ref() == Some(&route))
    }

    fn decide_exit(&mut self, id: u32, decision: ExitDecision) -> bool {
        if decision == ExitDecision::Prompt {
            return false;
        }
        let Some((_, tx)) = self.exit.take_if(|(pending, _)| *pending == id) else {
            return false;
        };
        let _ = tx.send(decision == ExitDecision::Exit);
        true
    }

    fn status(&self) -> Status {
        Status {
            phase: self.phase,
            version: self.offer.as_ref().map(|u| u.version.clone()),
            notes: self.offer.as_ref().and_then(|u| u.body.clone()),
            downloaded: self.downloaded,
            total: self.total,
            transfer: self.transfer,
            retry: self.retry,
        }
    }
    fn begin_download(&mut self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.cancel = Some(tx);
        self.transfer = self.transfer.wrapping_add(1);
        self.downloaded = 0;
        self.total = None;
        self.retry = false;
        self.phase = Phase::Downloading;
        rx
    }

    fn cancel_download(&mut self, transfer: u32) {
        if self.phase == Phase::Downloading && transfer == self.transfer {
            if let Some(tx) = self.cancel.take() {
                let _ = tx.send(());
            }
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
    if crate::capabilities::scoop_managed() || crate::capabilities::harness_managed() {
        return;
    }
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
    if crate::capabilities::harness_managed() {
        return Err("请在 DeepSeek Harness 中更新 Aura 插件。".into());
    }
    if crate::capabilities::scoop_managed() {
        return Err("请通过 Scoop 更新 Aura。".into());
    }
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

const ASSET_ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};

fn trusted_asset(version: &str, url: &url::Url) -> bool {
    let parts = version.split('.');
    parts.clone().count() == 3
        && parts.into_iter().all(|part| part.parse::<u16>().is_ok_and(|n| n.to_string() == part))
        && url.as_str() == format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v{version}/Aura-Translation_{version}_{ASSET_ARCH}-setup.exe")
}

async fn check(app: &AppHandle, automatic: bool) -> Result<(), String> {
    let state = app.state::<Updates>();
    {
        let mut s = state.session.lock().unwrap();
        if (automatic && !*state.enabled.borrow())
            || matches!(
                s.phase,
                Phase::Checking | Phase::Downloading | Phase::Installing
            )
        {
            return Ok(());
        }
        s.retry = false;
        s.publish(app, Phase::Checking);
    }
    let policy = current_config(app).desktop.proxy;
    let result = async {
        let route =
            network::Route::resolve(&policy, false).map_err(|_| diagnostics::Code::UpdateProxy)?;
        let client_route = route.clone();
        let updater = app
            .updater_builder()
            .configure_client(move |client| client_route.apply(client))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| update_code(&e, Some(&route), diagnostics::Code::UpdateCheck))?;
        updater
            .check()
            .await
            .map_err(|e| update_code(&e, Some(&route), diagnostics::Code::UpdateCheck))
            .map(|offer| (offer, route))
    }
    .await;
    let mut s = state.session.lock().unwrap();
    if policy != current_config(app).desktop.proxy || (automatic && !*state.enabled.borrow()) {
        let phase = if s.offer.is_some() {
            Phase::Available
        } else {
            Phase::Idle
        };
        s.publish(app, phase);
        return Ok(());
    }
    match result {
        Ok((Some(mut update), route))
            if trusted_asset(&update.version, &update.download_url)
                && !update.signature.is_empty() =>
        {
            let notify = automatic
                && s.offer
                    .as_ref()
                    .is_none_or(|old| old.version != update.version);
            update.body = update.body.map(|text| text.chars().take(4096).collect());
            update.timeout = Some(Duration::from_secs(240));
            s.route = Some(route);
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
        Ok((None, _)) => {
            s.offer = None;
            s.publish(app, Phase::Current);
        }
        other => {
            diagnostics::record(other.err().unwrap_or(diagnostics::Code::UpdateAsset));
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
    app.try_state::<Updates>()
        .is_some_and(|state| state.session.lock().unwrap().decide_exit(id, decision))
}

async fn approved_exit(app: &AppHandle) -> bool {
    let Some(editor) = app.get_webview_window(TRANSLATION_WINDOW_LABEL) else {
        return true;
    };
    let (tx, rx) = oneshot::channel();
    let Some(id) = request_editor_exit(app, &editor, |id| {
        app.state::<Updates>().session.lock().unwrap().exit = Some((id, tx));
    }) else {
        return false;
    };
    if let Ok(approved) = tokio::time::timeout(Duration::from_secs(300), rx).await {
        return approved.unwrap_or(false);
    }
    // A stalled renderer must not block future installs or allow a delayed
    // acknowledgement to be interpreted as an ordinary app exit.
    update_live_window(&editor, |state| {
        state.accept_exit_decision(id, ExitDecision::Cancel);
    });
    resolve_exit(app, id, ExitDecision::Cancel);
    false
}

#[tauri::command]
pub(crate) fn cancel_update(window: WebviewWindow, transfer: u32) -> Result<(), String> {
    authorize(&window)?;
    window
        .state::<Updates>()
        .session
        .lock()
        .unwrap()
        .cancel_download(transfer);
    Ok(())
}

fn update_code(
    error: &tauri_plugin_updater::Error,
    route: Option<&network::Route>,
    fallback: diagnostics::Code,
) -> diagnostics::Code {
    use tauri_plugin_updater::Error::*;
    match error {
        Reqwest(error) => diagnostics::transport_code(error, route, fallback),
        Minisign(_)
        | Base64(_)
        | SignatureUtf8(_)
        | SignedVersionMismatch { .. }
        | MissingSignedVersion => diagnostics::Code::UpdateSignature,
        _ => fallback,
    }
}

#[tauri::command]
pub(crate) async fn install_update(window: WebviewWindow, version: String) -> Result<(), String> {
    authorize(&window)?;
    let app = window.app_handle();
    let state = app.state::<Updates>();
    let route = network::Route::resolve(&current_config(app).desktop.proxy, false);
    let (update, canceled) = {
        let mut s = state.session.lock().unwrap();
        let offer = s
            .offer
            .as_ref()
            .filter(|u| s.phase == Phase::Available && u.version == version)
            .cloned()
            .ok_or("版本已变化，请重新检查。")?;
        if !s.matches_route(route) {
            s.offer = None;
            s.route = None;
            s.publish(app, Phase::Idle);
            return Err("代理设置已变更，请重新检查。".into());
        }
        let cancel = s.begin_download();
        s.publish(app, Phase::Downloading);
        (offer, cancel)
    };
    let mut last = Instant::now();
    // Dropping the plugin future closes the HTTP stream. Only verified bytes
    // from a transfer that still owns its cancellation sender may reach install.
    let download = tokio::select! {
        biased;
        _ = canceled => None,
        result = update.download(|count, total| {
            let mut s = state.session.lock().unwrap();
            s.downloaded = s.downloaded.saturating_add(count as u64);
            s.total = total.filter(|size| *size > 0);
            if last.elapsed() >= Duration::from_millis(100) || s.total == Some(s.downloaded) {
                last = Instant::now();
                s.publish(app, Phase::Downloading);
            }
        }, || {}) => Some(result)
    };
    let bytes = {
        let mut s = state.session.lock().unwrap();
        let active = s.cancel.take().is_some();
        match download {
            Some(Ok(bytes)) if active => {
                s.publish(app, Phase::Installing);
                bytes
            }
            Some(Err(error)) if active => {
                s.retry = true;
                s.publish(app, Phase::Available);
                diagnostics::record(update_code(
                    &error,
                    s.route.as_ref(),
                    diagnostics::Code::UpdateDownload,
                ));
                return Err("下载或签名验证失败，未安装更新。".into());
            }
            _ => {
                s.publish(app, Phase::Available);
                return Ok(());
            }
        }
    };
    let result = if approved_exit(app).await {
        update.install(bytes).map_err(|_| {
            diagnostics::record(diagnostics::Code::UpdateInstall);
            "安装程序未能启动，请稍后重试。".into()
        })
    } else {
        Ok(())
    };
    let mut s = state.session.lock().unwrap();
    s.retry = result.is_err();
    s.publish(app, Phase::Available);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_offer_cannot_keep_using_an_obsolete_windows_proxy() {
        let route = |port| {
            network::Route::resolve(
                &network::ProxySettings::Custom {
                    url: format!("http://proxy.local:{port}"),
                },
                false,
            )
        };
        let mut session = Session::default();
        assert!(!session.matches_route(route(3128)));
        session.route = route(3128).ok();
        assert!(session.matches_route(route(3128)));
        assert!(!session.matches_route(route(3129)));
        assert!(!session.matches_route(Ok(network::Route::Automatic)));
        assert!(!session.matches_route(Err("registry unavailable".into())));
    }

    #[test]
    fn a_superseded_exit_never_authorizes_an_install() {
        let mut session = Session::default();
        let (tx, mut rx) = oneshot::channel();
        session.exit = Some((41, tx));
        assert!(!session.decide_exit(40, ExitDecision::Exit));
        assert!(!session.decide_exit(41, ExitDecision::Prompt));
        assert!(session.decide_exit(41, ExitDecision::Cancel));
        assert_eq!(rx.try_recv(), Ok(false));
        assert!(!session.decide_exit(41, ExitDecision::Exit));
    }

    #[test]
    fn cancellation_is_scoped_to_the_transfer_and_stops_at_install() {
        let mut session = Session::default();
        let mut first = session.begin_download();
        let old = session.transfer;
        session.cancel_download(old);
        assert!(first.try_recv().is_ok());
        let mut next = session.begin_download();
        session.cancel_download(old);
        assert!(session.cancel.is_some());
        session.phase = Phase::Installing;
        session.cancel_download(session.transfer);
        assert!(matches!(
            next.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
    }

    #[test]
    fn rejects_partial_version_and_repeated_dots() {
        for version in ["1", "1..2", "0.1", "01.0.0", "1.2.3.4", "1.0.0-rc.1"] {
            let url = format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v{version}/Aura-Translation_{version}_{ASSET_ARCH}-setup.exe");
            assert!(
                !trusted_asset(version, &url.parse().unwrap()),
                "accepted {version}"
            );
        }
    }

    #[test]
    fn opt_in_and_only_own_versioned_windows_installer() {
        let prefs: desktop::Preferences = serde_json::from_str("{}").unwrap();
        assert!(!prefs.check_updates);
        let asset = format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.1/Aura-Translation_0.4.1_{ASSET_ARCH}-setup.exe");
        assert!(trusted_asset("0.4.1", &asset.parse().unwrap()));
        assert!(!trusted_asset("0.4.0", &asset.parse().unwrap()));
        for bad in [
            asset.replace(
                ASSET_ARCH,
                if ASSET_ARCH == "x64" { "arm64" } else { "x64" },
            ),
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
