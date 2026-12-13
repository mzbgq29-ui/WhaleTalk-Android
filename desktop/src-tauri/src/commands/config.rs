use super::{safe_error, validate_identifier};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;
use whaletalk_core::config_sync::{preview_onebot_sync, ConfigDiffPreview};
use whaletalk_core::files::atomic_write;
use whaletalk_core::rules::{
    BigFishInput, BigFishSetup, ReplyRuleInput, ReplyRulePreview, ReplyRuleResult,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigDocument {
    pub value: Value,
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

fn config_path(state: &AppState) -> std::path::PathBuf {
    state
        .paths
        .persistent("astrbot")
        .join("data/cmd_config.json")
}

#[tauri::command]
pub fn config_read(state: State<'_, AppState>) -> Result<ConfigDocument, String> {
    let path = config_path(&state);
    let value = if path.try_exists().map_err(safe_error)? {
        crate::prefs::read_json(&path).map_err(safe_error)?
    } else {
        Value::Object(serde_json::Map::new())
    };
    Ok(ConfigDocument { value })
}

#[tauri::command]
pub fn config_write(document: ConfigDocument, state: State<'_, AppState>) -> Result<(), String> {
    if !document.value.is_object() {
        return Err("配置必须是 JSON 对象".into());
    }
    let bytes = serde_json::to_vec_pretty(&document.value).map_err(safe_error)?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("配置文件超过 16 MiB 限制".into());
    }
    atomic_write(&config_path(&state), &bytes).map_err(safe_error)
}

#[tauri::command]
pub fn config_preview_onebot(
    document: ConfigDocument,
    state: State<'_, AppState>,
) -> Result<ConfigDiffPreview, String> {
    if whaletalk_core::config_sync::extract_onebot_bridge(&document.value)
        .map_err(safe_error)?.is_none() {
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
