use super::{safe_error, validate_identifier};
use crate::config_journal as journal;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;
use whaletalk_core::config_sync::{preview_onebot_sync, ConfigDiffPreview};
use whaletalk_core::rules::{
    BigFishInput, BigFishSetup, ReplyRuleInput, ReplyRulePreview, ReplyRuleResult,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigDocument {
    pub value: Value,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub model_revision: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConfigRequest {
    pub owner: String,
    pub endpoint: String,
    pub model: String,
    pub key: String,
    #[serde(default)]
    pub friends: String,
    #[serde(default)]
    pub groups: String,
    #[serde(default)]
    pub options: whaletalk_core::rules::BigFishOptions,
    #[serde(default)]
    pub custom_headers: Vec<(String, String)>,
}

impl std::fmt::Debug for ModelConfigRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ModelConfigRequest([private])")
    }
}

#[tauri::command]
pub fn config_read(state: State<'_, AppState>) -> Result<ConfigDocument, String> {
    let value = journal::disk(&state.paths).map_err(safe_error)?;
    let scope = journal::revision(&serde_json::json!([
        state.paths.root.to_string_lossy(),
        value["dashboard"]["username"]
    ]));
    Ok(ConfigDocument {
        revision: Some(journal::revision(&value)),
        pending: journal::pending(&state.paths).map_err(safe_error)?,
        scope,
        model_revision: journal::model_revision(&value),
        value,
    })
}

#[tauri::command]
pub async fn config_write(
    document: ConfigDocument,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _guard = state.mutations.lock().await;
    let _lifecycle = state.supervisor.config_guard().await;
    let current = journal::disk(&state.paths).map_err(safe_error)?;
    if document.revision.as_deref() != Some(journal::revision(&current).as_str()) {
        return Err("配置已变化，请重新预览".into());
    }
    journal::begin(&state.paths, &current, &document.value, true).map_err(safe_error)?;
    journal::recover_stopped(&state.paths).map_err(safe_error)
}

#[tauri::command]
pub async fn config_transaction(
    action: String,
    base: Value,
    target: Value,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _guard = state.mutations.lock().await;
    let _lifecycle = state.supervisor.config_guard().await;
    match action.as_str() {
        "begin" => journal::begin(&state.paths, &base, &target, false).map_err(safe_error),
        "confirm" => {
            if !journal::pending(&state.paths).map_err(safe_error)? {
                return Ok(());
            }
            let live = state
                .api
                .bot_request("GET", "/api/v1/config-profiles/default", None)
                .await
                .map_err(safe_error)?;
            state
                .supervisor
                .astrbot()
                .sync_workbench_owner()
                .map_err(safe_error)?;
            journal::finish(&state.paths, &live["config"]).map_err(safe_error)
        }
        _ => Err("不支持的设置操作".into()),
    }
}

#[tauri::command]
pub fn config_preview_onebot(
    document: ConfigDocument,
    state: State<'_, AppState>,
) -> Result<ConfigDiffPreview, String> {
    if whaletalk_core::config_sync::extract_onebot_bridge(&document.value)
        .map_err(safe_error)?
        .is_none()
    {
        return Ok(ConfigDiffPreview::default());
    }
    let target = state.paths.persistent("snowluma").join("config");
    let prefs = crate::prefs::DesktopPrefs::load(&state.paths).map_err(safe_error)?;
    preview_onebot_sync(&document.value, &target, prefs.status_command_enabled)
        .map(|plan| plan.preview)
        .map_err(safe_error)
}

#[tauri::command]
pub fn config_validate_model(request: ModelConfigRequest) -> Result<(), String> {
    let setup = BigFishSetup {
        owner: request.owner,
        endpoint: request.endpoint,
        model: request.model,
        key: request.key,
        friends: request.friends,
        groups: request.groups,
        options: request.options,
        custom_headers: request.custom_headers,
    };
    BigFishInput::new(setup).map(|_| ()).map_err(safe_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyRuleRequest {
    pub owner: String,
    pub friends: String,
    pub groups: String,
    pub options: whaletalk_core::rules::BigFishOptions,
    pub recipient: String,
    pub group: bool,
    pub mentions_bot: bool,
    pub message: String,
}
#[tauri::command]
pub fn config_preview_reply_rule(request: ReplyRuleRequest) -> Result<ReplyRuleResult, String> {
    validate_identifier(&request.recipient, "QQ")?;
    ReplyRulePreview::evaluate(ReplyRuleInput {
        owner: &request.owner,
        friends: &request.friends,
        groups: &request.groups,
        options: &request.options,
        recipient: &request.recipient,
        group: request.group,
        mentions_bot: request.mentions_bot,
        message: &request.message,
    })
    .map_err(safe_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_request_serializes_without_implicit_secret_logging() {
        let request = ModelConfigRequest {
            owner: "100001".into(),
            endpoint: "https://api.example.com/v1".into(),
            model: "model".into(),
            key: "private-key-value".into(),
            friends: String::new(),
            groups: String::new(),
            options: Default::default(),
            custom_headers: Vec::new(),
        };
        assert!(!format!("{request:?}").contains("private-key"));
    }
}
