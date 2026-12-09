use super::safe_error;
use crate::diagnostics;
use crate::state::AppState;
use serde_json::json;
use std::path::Path;
use tauri::State;
#[tauri::command]
pub fn diagnostics_export(
    destination: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let path = Path::new(&destination);
    crate::paths::validate_absolute(path).map_err(safe_error)?;
    if path.extension().and_then(|v| v.to_str()) != Some("zip") {
        return Err("诊断包必须使用 .zip 扩展名".into());
    }
    diagnostics::export(
        &state.paths,
        path,
        json!({"runtime": state.paths.storage().map_err(safe_error)?}),
    )
    .map(|v| v.display().to_string())
    .map_err(safe_error)
}
