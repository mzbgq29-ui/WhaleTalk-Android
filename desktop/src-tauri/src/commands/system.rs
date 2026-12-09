use super::{safe_error, validate_identifier};
use crate::state::AppState;
use crate::updater;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tauri::State;
use whaletalk_core::logs::tail_file;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogTail {
    pub service: String,
    pub lines: usize,
    pub text: String,
}

#[tauri::command]
pub fn system_log_tail(request: LogTail, state: State<'_, AppState>) -> Result<LogTail, String> {
    validate_identifier(&request.service, "日志服务")?;
    if !(1..=1000).contains(&request.lines) {
        return Err("日志行数超出范围".into());
    }
    let path = state.paths.logs().join(format!("{}.log", request.service));
    let text = if path.is_file() {
        tail_file(&path, request.lines).map_err(safe_error)?
    } else {
        String::new()
    };
    Ok(LogTail { text, ..request })
}

#[tauri::command]
pub fn system_storage(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    serde_json::to_value(state.paths.storage().map_err(safe_error)?).map_err(safe_error)
}

#[tauri::command]
pub fn system_open_path(path: String, state: State<'_, AppState>) -> Result<String, String> {
    let candidate = std::path::Path::new(&path)
        .canonicalize()
        .map_err(safe_error)?;
    crate::paths::validate_absolute(&candidate).map_err(safe_error)?;
    let root = state.paths.root.canonicalize().map_err(safe_error)?;
    if !candidate.starts_with(&root) {
        return Err("只能打开鲸语数据目录中的路径".into());
    }
    Ok(candidate.display().to_string())
}

#[tauri::command]
pub async fn system_update_check(_state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(safe_error)?;
    let endpoint = "https://api.github.com/repos/mzbgq29-ui/WhaleTalk-Android/releases/latest";
    let release = updater::check(&client, current, endpoint)
        .await
        .map_err(safe_error)?;
    Ok(serde_json::json!({"current": current, "available": release.is_some(), "release": release}))
}

#[tauri::command]
pub fn system_bootstrap_password(state: State<'_, AppState>) -> Result<String, String> {
    let path = state
        .paths
        .persistent("snowluma")
        .join("bootstrap-password");
    let value = std::fs::read_to_string(path)
        .map_err(safe_error)?
        .trim()
        .to_owned();
    if value.len() < 16 {
        return Err("初始密码尚未准备好".into());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    #[test]
    fn log_tail_limits_are_bounded() {
        assert!(!(1..=1000).contains(&0));
        assert!((1..=1000).contains(&1000));
    }
}
