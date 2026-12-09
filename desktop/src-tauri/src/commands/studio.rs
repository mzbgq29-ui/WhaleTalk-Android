use super::{safe_error, validate_identifier};
use crate::state::AppState;
use crate::studio_api::StudioService;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use tauri::State;
use whaletalk_core::tavern;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaSummary {
    pub id: String,
    pub name: String,
    pub source: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportResult {
    pub persona_id: String,
    pub system_prompt: String,
    pub begin_dialogs: Vec<String>,
}

#[tauri::command]
pub fn studio_builtin_personas(state: State<'_, AppState>) -> Result<Vec<PersonaSummary>, String> {
    let path = state.paths.resources.join("shared/persona-library.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_slice(
        &crate::paths::read_bounded(&path, 4 * 1024 * 1024).map_err(safe_error)?,
    )
    .map_err(safe_error)?;
    Ok(value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(PersonaSummary {
                id: item["id"].as_str()?.to_owned(),
                name: item["name"].as_str()?.to_owned(),
                source: item["source"].as_str().unwrap_or("bundled").to_owned(),
            })
        })
        .collect())
}

#[tauri::command]
pub fn studio_import_character(
    path: String,
    _state: State<'_, AppState>,
) -> Result<ImportResult, String> {
    let path = safe_file(&path)?;
    let card = tavern::decode(&fs::read(path).map_err(safe_error)?).map_err(safe_error)?;
    let persona = tavern::convert(&card, "用户").map_err(safe_error)?;
    Ok(ImportResult {
        persona_id: persona.persona_id,
        system_prompt: persona.system_prompt,
        begin_dialogs: persona.begin_dialogs,
    })
}

#[tauri::command]
pub fn studio_preview_character(
    path: String,
    _state: State<'_, AppState>,
) -> Result<Value, String> {
    let path = safe_file(&path)?;
    let card = tavern::decode(&fs::read(path).map_err(safe_error)?).map_err(safe_error)?;
    let persona = tavern::convert(&card, "用户").map_err(safe_error)?;
    Ok(
        json!({"personaId": persona.persona_id, "opening": persona.begin_dialogs.get(1), "promptLength": persona.system_prompt.chars().count()}),
    )
}

#[tauri::command]
pub fn studio_apply_persona(id: String, state: State<'_, AppState>) -> Result<(), String> {
    validate_identifier(&id, "人设")?;
    whaletalk_core::files::atomic_write(
        &state
            .paths
            .persistent("astrbot")
            .join("data/current-persona.json"),
        serde_json::to_vec(&json!({"personaId":id}))
            .map_err(safe_error)?
            .as_slice(),
    )
    .map_err(safe_error)
}

#[tauri::command]
pub fn studio_export_persona(
    id: String,
    destination: String,
    _state: State<'_, AppState>,
) -> Result<String, String> {
    validate_identifier(&id, "人设")?;
    let destination = safe_file(&destination)?;
    whaletalk_core::files::atomic_write(
        destination,
        serde_json::to_vec_pretty(&json!({"persona_id":id}))
            .map_err(safe_error)?
            .as_slice(),
    )
    .map_err(safe_error)?;
    Ok(destination.display().to_string())
}

#[tauri::command]
pub async fn studio_list_plugins(state: State<'_, AppState>) -> Result<Value, String> {
    state
        .api
        .get(StudioService::AstrBot, "/api/plugin/get")
        .await
        .map_err(safe_error)
}
#[tauri::command]
pub async fn studio_list_knowledge(state: State<'_, AppState>) -> Result<Value, String> {
    state
        .api
        .get(StudioService::AstrBot, "/api/kb/list")
        .await
        .map_err(safe_error)
}
#[tauri::command]
pub async fn studio_list_tasks(state: State<'_, AppState>) -> Result<Value, String> {
    state
        .api
        .get(StudioService::AstrBot, "/api/cron/jobs")
        .await
        .map_err(safe_error)
}
#[tauri::command]
pub async fn studio_usage(state: State<'_, AppState>) -> Result<Value, String> {
    state
        .api
        .get(StudioService::AstrBot, "/api/stat/get")
        .await
        .map_err(safe_error)
}

fn safe_file(raw: &str) -> Result<&Path, String> {
    let path = Path::new(raw);
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("文件路径无效".into());
    }
    crate::paths::validate_absolute(path).map_err(safe_error)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn paths_reject_relative_and_parent() {
        assert!(super::safe_file("a.json").is_err());
        assert!(super::safe_file("C:\\a\\..\\b").is_err());
    }
}
