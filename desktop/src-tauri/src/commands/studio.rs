use super::{safe_error, tavern as library, validate_identifier};
use crate::state::AppState;
use crate::studio_api::StudioService;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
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
pub async fn studio_import_character(
    path: String,
    state: State<'_, AppState>,
) -> Result<ImportResult, String> {
    let path = safe_file(&path)?;
    let bytes = crate::paths::read_bounded(path, tavern::MAX_FILE as u64).map_err(safe_error)?;
    let card = tavern::decode(&bytes).map_err(safe_error)?;
    let persona = tavern::convert(&card, "用户").map_err(safe_error)?;
    let _guard = state.mutations.lock().await;
    library::save_card(&state.paths, card).map_err(safe_error)?;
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
    let bytes = crate::paths::read_bounded(path, tavern::MAX_FILE as u64).map_err(safe_error)?;
    let card = tavern::decode(&bytes).map_err(safe_error)?;
    let persona = tavern::convert(&card, "用户").map_err(safe_error)?;
    Ok(json!({
        "personaId": persona.persona_id,
        "opening": persona.begin_dialogs.get(1),
        "promptLength": persona.system_prompt.chars().count()
    }))
}

#[tauri::command]
pub async fn studio_apply_persona(id: String, state: State<'_, AppState>) -> Result<(), String> {
    validate_identifier(&id, "人设")?;
    let _guard = state.mutations.lock().await;
    let entry = library::find(&state.paths, &id).map_err(safe_error)?;
    let mut persona_id = id.clone();
    let builtin = state.paths.resources.join("shared/persona-library.json");
    let preset = if entry.is_none() && builtin.is_file() {
        let value = crate::prefs::read_json(&builtin).map_err(safe_error)?;
        value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["id"] == id)
            .cloned()
    } else {
        None
    };
    let persona = if let Some(entry) = entry {
        let card = library::selected_card(&entry).map_err(safe_error)?;
        let persona = tavern::convert(&card, "用户").map_err(safe_error)?;
        Some(serde_json::to_value(persona).map_err(safe_error)?)
    } else {
        preset.map(|item| {
            json!({
                "persona_id": item["name"], "system_prompt": item["prompt"],
                "begin_dialogs": []
            })
        })
    };
    let list = state
        .api
        .bot_request("GET", "/api/persona/list", None)
        .await
        .map_err(safe_error)?;
    let personas = list.as_array().or_else(|| list["items"].as_array());
    if let Some(persona) = persona {
        let name = persona["persona_id"].as_str().ok_or("人设名称无效")?;
        persona_id = name.to_owned();
        let exists = personas
            .into_iter()
            .flatten()
            .any(|item| item["persona_id"] == persona_id);
        state
            .api
            .bot_request(
                "POST",
                if exists {
                    "/api/persona/update"
                } else {
                    "/api/persona/create"
                },
                Some(persona),
            )
            .await
            .map_err(safe_error)?;
    } else if !personas
        .into_iter()
        .flatten()
        .any(|item| item["persona_id"] == id)
    {
        return Err("人设不存在".into());
    }
    let profile = state
        .api
        .bot_request("GET", "/api/v1/config-profiles/default", None)
        .await
        .map_err(safe_error)?;
    let mut config = profile["config"].clone();
    if !config.is_object() {
        return Err("引擎未返回默认配置".into());
    }
    if !config["agent_runner"].is_object() {
        config["agent_runner"] = json!({"runner_type": "local", "config": {}});
    }
    if config["agent_runner"]["runner_type"]
        .as_str()
        .unwrap_or("local")
        != "local"
    {
        return Err("请先在引擎设置中选择本机模型执行方式".into());
    }
    if !config["agent_runner"]["config"].is_object() {
        config["agent_runner"]["config"] = json!({});
    }
    if !config["agent_runner"]["config"]["persona"].is_object() {
        config["agent_runner"]["config"]["persona"] = json!({});
    }
    config["agent_runner"]["config"]["persona"]["persona_id"] = json!(persona_id);
    state
        .api
        .bot_request("PUT", "/api/v1/config-profiles/default", Some(config))
        .await
        .map_err(safe_error)?;
    Ok(())
}

#[tauri::command]
pub async fn studio_export_persona(
    id: String,
    destination: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    validate_identifier(&id, "人设")?;
    let destination = safe_file(&destination)?;
    let _guard = state.mutations.lock().await;
    let card = if let Some(entry) = library::find(&state.paths, &id).map_err(safe_error)? {
        library::selected_card(&entry).map_err(safe_error)?
    } else {
        let list = state
            .api
            .bot_request("GET", "/api/persona/list", None)
            .await
            .map_err(safe_error)?;
        let persona = list
            .as_array()
            .or_else(|| list["items"].as_array())
            .into_iter()
            .flatten()
            .find(|item| item["persona_id"] == id)
            .ok_or("人设不存在")?;
        json!({"name": persona["persona_id"], "description": persona["system_prompt"],
            "first_mes": persona["begin_dialogs"][1].as_str().unwrap_or_default(),
            "personality": "", "scenario": "", "mes_example": "",
            "system_prompt": "", "post_history_instructions": "",
            "alternate_greetings": [], "tags": [], "creator": "WhaleTalk",
            "character_version": "1.0", "extensions": {}})
    };
    let exported = library::export_v2(&card);
    crate::prefs::write_json(destination, &exported).map_err(safe_error)?;
    Ok(destination.display().to_string())
}

#[tauri::command]
pub async fn studio_bot_request(
    method: String,
    path: String,
    payload: Option<Value>,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    let _lifecycle = state.supervisor.config_guard().await;
    state
        .api
        .bot_request(&method, &path, payload)
        .await
        .map_err(safe_error)
}

#[tauri::command]
pub async fn studio_bot_upload(
    path: String,
    file_path: String,
    field_name: Option<String>,
    extra_fields: Option<BTreeMap<String, String>>,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    let _lifecycle = state.supervisor.config_guard().await;
    state
        .api
        .bot_upload(
            &path,
            safe_file(&file_path)?,
            field_name.as_deref().unwrap_or("file"),
            &extra_fields.unwrap_or_default(),
        )
        .await
        .map_err(safe_error)
}

#[tauri::command]
pub async fn studio_bot_login(
    username: String,
    password: String,
    code: Option<String>,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    state
        .api
        .bot_login(&username, &password, code.as_deref().unwrap_or_default())
        .await
        .map_err(safe_error)
}

#[tauri::command]
pub async fn studio_bot_initial_credentials(state: State<'_, AppState>) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    crate::credentials::manage(&state.paths, "read")
        .await
        .map_err(safe_error)
}

#[tauri::command]
pub async fn studio_bot_reset_credentials(state: State<'_, AppState>) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    let _stopped = state.supervisor.stopped_guard().await.map_err(safe_error)?;
    let result = crate::credentials::manage(&state.paths, "reset")
        .await
        .map_err(safe_error)?;
    state.api.clear_tokens(StudioService::AstrBot).await;
    Ok(result)
}

#[tauri::command]
pub async fn studio_snowluma_request(
    method: String,
    path: String,
    payload: Option<Value>,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    state
        .api
        .snowluma_request(&method, &path, payload)
        .await
        .map_err(safe_error)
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
