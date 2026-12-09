use super::safe_error;
use crate::state::AppState;
use crate::supervisor::RuntimeSnapshot;
use serde::Serialize;
use tauri::State;
use whaletalk_core::policy::ServiceId;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeActionResult {
    pub snapshot: RuntimeSnapshot,
    pub message: String,
}

#[tauri::command]
pub async fn runtime_snapshot(state: State<'_, AppState>) -> Result<RuntimeSnapshot, String> {
    state.supervisor.snapshot().await.map_err(safe_error)
}

#[tauri::command]
pub async fn runtime_prepare(state: State<'_, AppState>) -> Result<RuntimeSnapshot, String> {
    state.supervisor.prepare().await.map_err(safe_error)
}

#[tauri::command]
pub async fn runtime_start(state: State<'_, AppState>) -> Result<RuntimeActionResult, String> {
    let snapshot = state.supervisor.start_all().await.map_err(safe_error)?;
    Ok(RuntimeActionResult {
        snapshot,
        message: "运行服务已启动".into(),
    })
}

#[tauri::command]
pub async fn runtime_stop(state: State<'_, AppState>) -> Result<String, String> {
    state.supervisor.stop_all().await.map_err(safe_error)?;
    Ok("运行服务已停止".into())
}

#[tauri::command]
pub async fn runtime_restart(
    service: String,
    state: State<'_, AppState>,
) -> Result<RuntimeActionResult, String> {
    let service = ServiceId::from_stored(&service).ok_or_else(|| "服务标识无效".to_owned())?;
    let supervisor = &state.supervisor;
    let snapshot = supervisor.restart(service).await.map_err(safe_error)?;
    Ok(RuntimeActionResult {
        snapshot,
        message: "服务已重启".into(),
    })
}

#[tauri::command]
pub async fn runtime_service_status(
    service: String,
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let service = ServiceId::from_stored(&service).ok_or_else(|| "服务标识无效".to_owned())?;
    state
        .supervisor
        .service_status(service)
        .await
        .map_err(safe_error)
}

#[tauri::command]
pub async fn runtime_wake_qq(state: State<'_, AppState>) -> Result<String, String> {
    state
        .supervisor
        .restart(ServiceId::Qq)
        .await
        .map_err(safe_error)?;
    Ok("已请求唤起托管 QQ".into())
}

#[tauri::command]
pub async fn runtime_health_once(state: State<'_, AppState>) -> Result<RuntimeSnapshot, String> {
    state.supervisor.health_once().await.map_err(safe_error)
}

#[cfg(test)]
mod tests {
    use whaletalk_core::policy::ServiceId;

    #[test]
    fn stored_service_names_match_android_aliases() {
        assert_eq!(ServiceId::from_stored("NAPCAT"), Some(ServiceId::SnowLuma));
        assert_eq!(ServiceId::from_stored("QQ"), Some(ServiceId::Qq));
        assert!(ServiceId::from_stored("invalid").is_none());
    }
}
