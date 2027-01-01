use crate::selection::valid_token;
use crate::{config::Provider, history::TranslationUsage};
pub use aura_runtime::request::{CancellationRegistry, RegisteredTranslation};
pub use aura_runtime::translate::TrialTranslationResult;
use aura_runtime::{request::RegistrationError, translate::*};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
const ABANDONED_TRANSLATION: &str = "本次翻译已被取消或替换。";
#[derive(Clone, Serialize)]
struct TranslationChunkPayload {
    request_id: u64,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_lang: Option<String>,
}

#[derive(Clone, Serialize)]
struct TranslationDonePayload {
    request_id: u64,
}

#[derive(Clone, Serialize)]
struct TranslationRetryPayload {
    request_id: u64,
    attempt: u8,
}

#[derive(Clone, Serialize)]
struct TranslationUsagePayload {
    request_id: u64,
    usage: TranslationUsage,
}

#[derive(Clone)]
struct TauriEventSink {
    app: AppHandle,
    window: tauri::WebviewWindow,
    lifetime: crate::WindowLifetime,
    token: Option<u64>,
    first_chunk_target: Option<String>,
}

impl TauriEventSink {
    fn emit<S: Serialize + Clone + Send + 'static>(&self, event: &'static str, payload: S) {
        let window = self.window.clone();
        let lifetime = self.lifetime.clone();
        let token = self.token;
        let _ = self.window.run_on_main_thread(move || {
            // The receiver's request IDs restart on recreation. A same-label replacement
            // must not receive queued events from this window.
            if !lifetime.window.readiness.borrow().destroyed
                && window.is_visible().is_ok()
                && token.is_none_or(|t| valid_token(window.app_handle(), t))
            {
                let _ = window.emit_to(
                    tauri::EventTarget::webview_window(window.label()),
                    event,
                    payload,
                );
            }
        });
    }
}

impl TranslationEventSink for TauriEventSink {
    fn emit_chunk(&mut self, request_id: u64, content: String) {
        let target_lang = self.first_chunk_target.take();
        self.emit(
            "translation-chunk",
            TranslationChunkPayload {
                request_id,
                content,
                target_lang,
            },
        );
    }

    fn emit_done(&mut self, request_id: u64) {
        self.emit("translation-done", TranslationDonePayload { request_id });
    }

    fn emit_error(&mut self, payload: TranslationErrorPayload) {
        self.emit("translation-error", payload);
    }

    fn emit_retry(&mut self, request_id: u64, attempt: u8) {
        self.emit(
            "translation-retry",
            TranslationRetryPayload {
                request_id,
                attempt,
            },
        );
    }

    fn emit_usage(&mut self, request_id: u64, usage: TranslationUsage) {
        self.emit(
            "translation-usage",
            TranslationUsagePayload { request_id, usage },
        );
    }

    fn notify_background_success(&mut self) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(
            &self.app,
            "翻译完成",
            "最新译文已准备好。左键点击托盘图标可重新打开 Aura。",
        );
    }

    fn notify_background_error(&mut self, _message: &str) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(&self.app, "翻译失败", "请打开翻译窗口查看原因并重试。");
    }

    fn notify_background_retry(&mut self, attempt: u8) {
        if self.token.is_some() {
            return;
        }
        notify_translation_background(
            &self.app,
            "正在重试翻译",
            format!("Aura 正在后台重试上一次请求（第 {} 次）。", attempt),
        );
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn notify_translation_background(app: &AppHandle, title: &str, body: impl Into<String>) {
    if !background_notifications_enabled(app) {
        return;
    }

    crate::notify_shell_background(app, title, body, &[crate::TRANSLATION_WINDOW_LABEL]);
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn notify_translation_background(_app: &AppHandle, _title: &str, _body: impl Into<String>) {}

/// Whether the user allows background translation notifications.
///
/// This gates translation chatter only. Startup configuration failures are reported through the
/// separate `lib.rs` path and stay unconditional, because those describe a broken install rather
/// than routine translation activity.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn background_notifications_enabled(app: &AppHandle) -> bool {
    app.try_state::<crate::ConfigState>()
        .map(|state| {
            state
                .read()
                .map(|config| config.notifications_enabled)
                .unwrap_or(true)
        })
        .unwrap_or(true)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EditorRequest {
    text: String,
    source_lang: String,
    target_lang: String,
    credential_ref: String,
    model: String,
    request_id: u64,
    dispatch_id: Option<u32>,
    api_base_url: String,
    provider: Provider,
    profile_id: Option<String>,
    automatic: Option<bool>,
    automatic_token: Option<u64>,
    history_stdio_binding: Option<String>,
}

impl EditorRequest {
    fn parse(body: &tauri::ipc::InvokeBody) -> Result<Self, String> {
        let tauri::ipc::InvokeBody::Json(value) = body else {
            return Err("无效的翻译请求".into());
        };
        // Keep the flat IPC shape. Serde errors may quote private request data.
        Self::deserialize(value).map_err(|_| "无效的翻译请求".into())
    }
}

/// Emits request-scoped `translation-error` on failure.
#[tauri::command]
pub async fn translate_text(
    app: AppHandle,
    window: tauri::WebviewWindow,
    history: State<'_, crate::HistoryState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let EditorRequest {
        text,
        source_lang,
        target_lang,
        credential_ref,
        model,
        request_id,
        dispatch_id,
        api_base_url,
        provider,
        profile_id,
        automatic,
        automatic_token,
        history_stdio_binding,
    } = EditorRequest::parse(request.body())?;
    let epoch = app
        .state::<crate::selection::SelectionState>()
        .settings_epoch
        .load(std::sync::atomic::Ordering::SeqCst);
    let mut config = crate::current_config(&app);
    let auto = automatic.unwrap_or(false);
    // X11 uses a reservation ticket because there is no cross-app selection source.
    let legacy_copy = cfg!(target_os = "linux")
        && auto
        && dispatch_id.is_some()
        && automatic_token.is_none()
        && window.label() == crate::TRANSLATION_WINDOW_LABEL;
    if (!legacy_copy && auto != automatic_token.is_some())
        || (legacy_copy && (!config.aura_mode_enabled || !automatic_allowed(&config, &text)))
        || (window.label() == "aura" && (!auto || config.desktop.mode != "aura"))
        || (automatic_token.is_some() && config.desktop.mode == "aura" && window.label() != "aura")
        || automatic_token.is_some_and(|t| {
            !valid_token(&app, t)
                || !automatic_allowed(&config, &text)
                || crate::automatic_clipboard_guard(&app).0
        })
    {
        return Err(ABANDONED_TRANSLATION.into());
    }
    if text.trim().is_empty() {
        return Err("请先输入原文".into());
    }
    if let Some(id) = profile_id.as_ref() {
        if id != &config.active_profile_id {
            let profile = app
                .state::<crate::ProfilesState>()
                .read()
                .unwrap()
                .find(id)
                .ok_or("翻译方案已移除")?;
            profile.apply_to_config(&mut config);
            crate::secrets::hydrate_api_key(&mut config)?;
        }
    }
    if automatic_token.is_some_and(|t| !crate::selection::authorizes(&app, t, &text, &config)) {
        return Err(ABANDONED_TRANSLATION.into());
    }
    check_binding(&config, &provider, &api_base_url, &model, auto)?;
    if let Some(binding) = history_stdio_binding.as_deref() {
        crate::history::verify_stdio_binding(&config, Some(binding))?;
    }
    crate::desktop::validate_model(&config.desktop, &model)?;
    if crate::secrets::credential_ref(&config) != credential_ref {
        return Err("服务凭据已更改，请刷新后重试".into());
    }
    if let Some(message) = validate_trial_inputs(&provider, &config.api_key, &model) {
        return Err(message.into());
    }
    let prefs = config.desktop.clone();

    config.model = model.clone();
    let target_lang = if source_lang == "auto" && target_lang == config.target_lang {
        crate::desktop::choose_language(&text, &target_lang, &config.recipe).to_owned()
    } else {
        target_lang
    };

    let api_base_url = provider.canonical_base_url(&api_base_url);
    let lifetime = crate::translation_window_lifetime(&window)
        .ok_or_else(|| ABANDONED_TRANSLATION.to_owned())?;
    let (registration, cancel_rx) = match lifetime.window.requests.register(request_id) {
        Ok(active) => active,
        Err(RegistrationError::Cancelled) => {
            if let Some(dispatch_id) = dispatch_id {
                crate::clear_pending_dispatch(&app, dispatch_id).await;
            }
            return Err(ABANDONED_TRANSLATION.to_owned());
        }
        // A duplicate must not release the ticket or replace the active registration.
        Err(RegistrationError::AlreadyActive) => return Err(ABANDONED_TRANSLATION.to_owned()),
    };

    // Record the identity of the request that is really being sent.
    //
    // Every path funnels through here — the hotkey, the automatic clipboard monitor, an in-window
    // draft re-translation, and a history replay with an original configuration. Recording it at
    // any earlier point left the stored identity describing a request that was never dispatched,
    // so a later hotkey press could collapse the wrong result or re-send text that was already
    // translated.
    let mut identity = crate::interaction::RequestIdentity::from_request(
        &text,
        &source_lang,
        &target_lang,
        provider.as_str(),
        &model,
        api_base_url,
        profile_id.as_deref(),
    );
    identity.recipe = config.recipe.clone();
    identity.dictionary = config.desktop.dictionary;
    let recorded = if window.label() == "aura" {
        Ok(true)
    } else {
        crate::record_request_identity(&app, lifetime.clone(), &registration, identity, dispatch_id)
            .await
    };
    if !matches!(recorded, Ok(true)) {
        if let Some(dispatch_id) = dispatch_id {
            crate::clear_pending_dispatch(&app, dispatch_id).await;
        }
        return Err(recorded
            .err()
            .unwrap_or_else(|| ABANDONED_TRANSLATION.to_owned()));
    }

    if automatic_token.is_some_and(|t| {
        !app.state::<crate::selection::SelectionState>()
            .claim_submission(t)
    }) {
        return Err(ABANDONED_TRANSLATION.into());
    }
    let sink = TauriEventSink {
        app: app.clone(),
        window: window.clone(),
        lifetime: lifetime.clone(),
        token: automatic_token,
        first_chunk_target: Some(target_lang.clone()),
    };
    let snapshot = config.clone();
    let app_guard = app.clone();
    let checked_text = text.clone();
    let revision = epoch;
    let allowed = move || {
        let app = &app_guard;
        let text = &checked_text;
        let api_base_url = &snapshot.api_base_url;
        let provider = &snapshot.provider;
        let prefs = &snapshot.desktop;
        if app
            .state::<crate::selection::SelectionState>()
            .settings_epoch
            .load(std::sync::atomic::Ordering::SeqCst)
            != revision
        {
            return false;
        }
        let latest = crate::current_config(app);
        crate::desktop::validate(&latest.desktop, provider, api_base_url).is_ok()
            && latest.desktop.proxy == prefs.proxy
            && (!latest.desktop.local_only || prefs.local_only)
            && (!legacy_copy
                || (latest.aura_mode_enabled
                    && automatic_allowed(&latest, text)
                    && !crate::automatic_clipboard_guard(app).0))
            && automatic_token.is_none_or(|t| {
                valid_token(app, t)
                    && !crate::automatic_clipboard_guard(app).0
                    && automatic_allowed(&latest, text)
            })
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.state::<aura_runtime::Runtime>().submit(
        cancel_rx,
        Intent {
            config: config.clone(),
            text: text.clone(),
            source_lang: source_lang.clone(),
            target_lang: target_lang.clone(),
            automatic: auto,
        },
        sink.clone(),
        allowed.clone(),
        move |result| {
            let _ = tx.send(result);
        },
    )?;
    let result = rx.await.map_err(|_| ABANDONED_TRANSLATION.to_owned())?;
    let mut reusable = result.as_ref().is_ok_and(|r| {
        !r.cancelled && crate::aura_guard::detect_sensitive_clipboard(&r.translated_text).is_none()
    }) && allowed()
        && prefs.history != "none"
        && crate::current_config(&app).desktop.history != "none"
        && crate::aura_guard::detect_sensitive_clipboard(&text).is_none();
    if window.label() != "aura" {
        let runtime = app.state::<crate::RuntimeState>();
        let mut state = runtime.lock().await;
        if let Some(last) = state
            .translation
            .last_request_identity
            .as_ref()
            .filter(|last| last.request_id == request_id && last.lifetime.same_window(&lifetime))
        {
            reusable &= last.cacheable;
            if !reusable {
                state.translation.discard_displayed_request();
            }
        }
    }
    let completion = result?;
    if !reusable || !prefs.records(auto) {
        return Ok(());
    }
    let mut store = history.lock().await;
    let latest = crate::current_config(&app);
    if latest.desktop.records(auto) && allowed() && registration.claim_history() {
        let saved = store
            .set_policy(&latest.desktop)
            .map_err(|_| crate::history::WRITE_WARNING)
            .and_then(|_| {
                store.record_success(
                    &text,
                    &completion.translated_text,
                    &source_lang,
                    &target_lang,
                    &config,
                    completion.usage,
                )
            });
        drop(store);
        match saved {
            Ok(()) => crate::emit_history_changed(&app),
            Err(message) => sink.emit(
                "daemon-error",
                crate::DaemonErrorPayload {
                    request_id: Some(request_id),
                    code: "history-write-failed".into(),
                    message: message.into(),
                    recoverable: true,
                },
            ),
        }
    }
    Ok(())
}

/// Cancel this window's current request and any older requests that have not ended yet.
/// Remember the cutoff if the cancel IPC reached Rust before the translate IPC.
#[tauri::command]
pub async fn cancel_translate(window: tauri::WebviewWindow, request_id: u64) -> Result<(), String> {
    if let Some(lifetime) = crate::translation_window_lifetime(&window) {
        lifetime.window.requests.cancel(request_id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::AppConfig;
    #[cfg(windows)]
    #[test]
    fn shell_loopback_selection() {
        use aura_runtime::{fixture, Runtime};
        let (config, text, server) = fixture::local();
        let request = EditorRequest::parse(&tauri::ipc::InvokeBody::Json(serde_json::json!({
            "text":text,"model":config.model,"apiBaseUrl":config.api_base_url,
            "provider":"compatible","sourceLang":"auto","targetLang":"Chinese",
            "credentialRef":"","requestId":1,"profileId":"default"
        })))
        .unwrap();
        check_binding(
            &config,
            &request.provider,
            &request.api_base_url,
            &request.model,
            false,
        )
        .unwrap();
        struct Sink;
        impl TranslationEventSink for Sink {
            fn emit_chunk(&mut self, _: u64, _: String) {}
            fn emit_done(&mut self, _: u64) {}
            fn emit_retry(&mut self, _: u64, _: u8) {
                panic!()
            }
            fn emit_error(&mut self, _: TranslationErrorPayload) {
                panic!()
            }
        }
        let rt = Runtime::isolated().unwrap();
        let window = CancellationRegistry::default();
        let (_registration, signal) = window.register(request.request_id).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        rt.submit(
            signal,
            Intent {
                config,
                text: request.text,
                source_lang: request.source_lang,
                target_lang: request.target_lang,
                automatic: false,
            },
            Sink,
            || true,
            move |result| tx.send(result).unwrap(),
        )
        .unwrap();
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(result.translated_text, fixture::OUTPUT);
        assert_eq!(result.usage.unwrap().total_tokens, 6);
        server.join().unwrap();
    }
    use super::*;
    use std::sync::Arc;
    #[test]
    fn history_replay_deduplicates_pending_and_active_but_not_completed_requests() {
        use crate::interaction::RequestIdentity;
        use crate::{DispatchOrigin, ReplayApproval, TranslationRuntimeState, WindowLifetime};

        let mut config = AppConfig::default();
        let window = Arc::new(crate::WindowState::default());
        let lifetime = WindowLifetime::new(window.clone());
        let mut state = TranslationRuntimeState::default();
        let identity = RequestIdentity::from_config("sample", &config);
        let (first, _) = window.requests.register(1).unwrap();
        state
            .record(identity.clone(), None, lifetime.clone(), 1)
            .unwrap();
        drop(first);
        assert!(state
            .reserve(identity.clone(), &lifetime, DispatchOrigin::Explicit)
            .is_none());

        config.desktop.history = "none".into();
        let approval = ReplayApproval {
            entry_id: "saved".into(),
            current: serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap(),
        };
        let replay = DispatchOrigin::History(&approval);
        let ticket = state
            .reserve(identity.clone(), &lifetime, replay)
            .expect("a completed translation must not swallow a new history replay");
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        let (second, _) = window.requests.register(2).unwrap();
        state
            .record(identity.clone(), Some(ticket.id), lifetime.clone(), 2)
            .unwrap();
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        state.enter_incognito();
        assert!(state.reserve(identity.clone(), &lifetime, replay).is_none());
        drop(second);
        assert!(state.reserve(identity, &lifetime, replay).is_some());
    }

    #[test]
    fn destroyed_window_cancellation_and_cleanup_do_not_reach_its_replacement() {
        let old = crate::WindowState::default();
        let replacement = crate::WindowState::default();
        old.requests.cancel(10);
        let (old_request, mut old_receiver) = old.requests.register(11).unwrap();
        let (new_request, mut new_receiver) = replacement.requests.register(11).unwrap();
        let (_restart, mut first_receiver) = replacement.requests.register(1).unwrap();

        old.close();
        drop(old_request);

        assert!(old_receiver.cancelled());
        assert!(matches!(
            old.requests.register(12),
            Err(RegistrationError::Cancelled)
        ));
        assert!(new_request.while_active(|| ()).is_some());
        assert!(!new_receiver.cancelled());
        assert!(!first_receiver.cancelled());
    }
    #[test]
    fn editor_ipc_accepts_credential_references_and_rejects_raw_keys() {
        let mut data = serde_json::json!({
            "text": "sample", "sourceLang": "auto", "targetLang": "Chinese",
            "credentialRef": "opaque", "model": "demo", "requestId": 1, "profileId": "default",
            "apiBaseUrl": "https://example.invalid/v1", "provider": "compatible"
        });
        let request = EditorRequest::parse(&tauri::ipc::InvokeBody::Json(data.clone())).unwrap();
        assert_eq!(request.credential_ref, "opaque");
        data["apiKey"] = "synthetic-secret".into();
        let error = EditorRequest::parse(&tauri::ipc::InvokeBody::Json(data))
            .err()
            .unwrap();
        assert_eq!(error, "无效的翻译请求");
    }
}
