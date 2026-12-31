use super::*;
pub use aura_runtime::desktop::*;
#[tauri::command]
pub async fn discover_models(app: AppHandle, config: AppConfig) -> Result<Vec<String>, String> {
    app.state::<aura_runtime::Runtime>()
        .discover(config, current_config(&app))
        .await
}
