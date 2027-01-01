use tauri::{AppHandle, Manager, WebviewWindow};

pub use aura_runtime::recovery::{Pending, Target};
const FAILED: &str = "recovery_failed";
#[tauri::command]
pub(super) async fn recover_data_file(
    app: AppHandle,
    window: WebviewWindow,
    target: Target,
    expected_revision: u64,
) -> Result<String, String> {
    if window.label() != crate::SETTINGS_WINDOW_LABEL {
        return Err(FAILED.into());
    }
    let mutations = app.state::<crate::SettingsMutationState>();
    let mut revision = mutations.0.lock().await;
    if *revision != expected_revision {
        return Err("settings_conflict".into());
    }
    let (name, updated, warning) = {
        let history = app.state::<crate::HistoryState>();
        let mut history = history.lock().await;
        let config = app.state::<crate::ConfigState>();
        let mut config = config.write().unwrap();
        let profiles = app.state::<crate::ProfilesState>();
        let mut profiles = profiles.write().unwrap();
        let name =
            app.state::<Pending>()
                .repair(target, &mut config, &mut profiles, &mut history)?;
        let warning = if target != Target::History {
            crate::secrets::hydrate_api_key(&mut config).err()
        } else {
            None
        };
        *revision += 1;
        (name, config.clone(), warning)
    };
    if target == Target::History {
        crate::emit_history_changed(&app);
    } else {
        crate::invalidate_readiness_probe_cache(app.state::<crate::ReadinessState>().inner());
        crate::publish_config_update(&app, &updated);
    }
    if let Some(error) = warning {
        crate::emit_daemon_error(&app, "secret-storage-init-failed", error, true);
    }
    Ok(name)
}
