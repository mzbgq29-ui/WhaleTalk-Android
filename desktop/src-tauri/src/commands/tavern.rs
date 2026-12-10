use super::{safe_error, validate_identifier};
use crate::error::{HostError, Result as HostResult};
use crate::paths::AppPaths;
use crate::prefs::{read_json, write_json};
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tauri::State;
use whaletalk_core::tavern;

pub(crate) fn library(paths: &AppPaths) -> HostResult<Value> {
    let mut items = BTreeMap::new();
    let bundled = paths.resources.join("shared/tavern-library.json");
    if bundled.try_exists()? {
        let value = read_json(&bundled)?;
        for entry in rows(&value)? {
            let id = entry["id"]
                .as_str()
                .ok_or_else(|| HostError::message("内置角色卡缺少 ID"))?;
            items.insert(id.to_owned(), entry.clone());
        }
    }
    let custom = saved(paths)?;
    for entry in rows(&custom)? {
        let id = entry["id"]
            .as_str()
            .ok_or_else(|| HostError::message("本地角色卡缺少 ID"))?;
        items.insert(id.to_owned(), entry.clone());
    }
    for id in custom["deleted_ids"].as_array().into_iter().flatten() {
        if let Some(id) = id.as_str() {
            items.remove(id);
        }
    }
    Ok(json!({"schema": 1, "items": items.into_values().collect::<Vec<_>>()}))
}

fn saved_path(paths: &AppPaths) -> std::path::PathBuf {
    paths
        .persistent("astrbot")
        .join("data/whaletalk-tavern-cards.json")
}

fn saved(paths: &AppPaths) -> HostResult<Value> {
    let path = saved_path(paths);
    if path.try_exists()? {
        read_json(&path)
    } else {
        Ok(json!({"schema": 1, "items": [], "deleted_ids": []}))
    }
}

fn rows(value: &Value) -> HostResult<&Vec<Value>> {
    value["items"]
        .as_array()
        .filter(|items| items.len() <= 5000)
        .ok_or_else(|| HostError::message("角色卡仓库格式无效或数量过多"))
}

pub(crate) fn find(paths: &AppPaths, id: &str) -> HostResult<Option<Value>> {
    let value = library(paths)?;
    Ok(rows(&value)?
        .iter()
        .find(|entry| entry["id"] == id)
        .cloned())
}

pub(crate) fn save_card(paths: &AppPaths, card: Value) -> HostResult<Value> {
    let raw = card.get("card").unwrap_or(&card);
    let raw = tavern::decode(&serde_json::to_vec(raw)?)?;
    let persona = tavern::convert(&raw, "用户")?;
    let id = card["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("local-{}", uuid::Uuid::new_v4().simple()));
    validate_identifier(&id, "角色卡").map_err(HostError::message)?;
    let selected = card["selected_greeting"].as_u64().unwrap_or(0);
    if selected > 0
        && tavern::data(&raw)["alternate_greetings"]
            .as_array()
            .and_then(|values| values.get((selected - 1) as usize))
            .and_then(Value::as_str)
            .is_none()
    {
        return Err(HostError::message("备用开场索引无效"));
    }
    let mut entry = if card.get("card").is_some() {
        card
    } else {
        json!({})
    };
    entry["id"] = json!(id);
    entry["name"] = json!(persona.persona_id);
    entry["card"] = raw;
    entry["favorite"] = json!(entry["favorite"].as_bool().unwrap_or(false));
    entry["selected_greeting"] = json!(selected);
    if entry.get("source").is_none() {
        entry["source"] = json!("local");
    }
    let mut value = saved(paths)?;
    let mut items = rows(&value)?.clone();
    items.retain(|item| item["id"] != id);
    items.push(entry.clone());
    if items.len() > 5000 {
        return Err(HostError::message("角色卡数量已达上限"));
    }
    value["items"] = json!(items);
    let mut deleted = value["deleted_ids"].as_array().cloned().unwrap_or_default();
    deleted.retain(|item| item != &id);
    value["deleted_ids"] = json!(deleted);
    write_json(&saved_path(paths), &value)?;
    Ok(entry)
}

pub(crate) fn selected_card(entry: &Value) -> HostResult<Value> {
    let mut card = entry["card"].clone();
    if !card.is_object() {
        return Err(HostError::message("角色卡缺少原始内容"));
    }
    let selected = entry["selected_greeting"].as_u64().unwrap_or(0);
    if selected > 0 {
        let data = if card["data"].is_object() {
            &mut card["data"]
        } else {
            &mut card
        };
        let greeting = data["alternate_greetings"]
            .as_array()
            .and_then(|values| values.get((selected - 1) as usize))
            .and_then(Value::as_str)
            .ok_or_else(|| HostError::message("备用开场索引无效"))?
            .to_owned();
        data["first_mes"] = json!(greeting);
    }
    Ok(card)
}

pub(crate) fn export_v2(card: &Value) -> Value {
    let mut data = tavern::data(card).clone();
    for key in [
        "name",
        "description",
        "personality",
        "scenario",
        "first_mes",
        "mes_example",
        "creator_notes",
        "system_prompt",
        "post_history_instructions",
        "creator",
        "character_version",
    ] {
        if !data[key].is_string() {
            data[key] = json!("");
        }
    }
    for key in ["alternate_greetings", "tags"] {
        if !data[key].is_array() {
            data[key] = json!([]);
        }
    }
    if !data["extensions"].is_object() {
        data["extensions"] = json!({});
    }
    json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data})
}

#[tauri::command]
pub async fn studio_tavern_library(state: State<'_, AppState>) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    library(&state.paths).map_err(safe_error)
}

#[tauri::command]
pub async fn studio_save_tavern_card(
    card: Value,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    save_card(&state.paths, card).map_err(safe_error)
}

#[tauri::command]
pub async fn studio_delete_tavern_card(
    id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    validate_identifier(&id, "角色卡")?;
    let _guard = state.mutations.lock().await;
    if find(&state.paths, &id).map_err(safe_error)?.is_none() {
        return Err("角色卡不存在".into());
    }
    let mut value = saved(&state.paths).map_err(safe_error)?;
    let mut items = rows(&value).map_err(safe_error)?.clone();
    items.retain(|item| item["id"] != id);
    value["items"] = json!(items);
    let mut deleted = value["deleted_ids"].as_array().cloned().unwrap_or_default();
    if !deleted.contains(&json!(id)) {
        deleted.push(json!(id));
    }
    value["deleted_ids"] = json!(deleted);
    write_json(&saved_path(&state.paths), &value).map_err(safe_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_and_selected_opening_survive_reload_and_export() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let entry = save_card(
            &paths,
            json!({
                "id": "local-whale", "favorite": true, "selected_greeting": 1,
                "card": {"spec": "chara_card_v2", "data": {
                    "name": "鲸鱼", "description": "深海图书馆", "first_mes": "你好",
                    "alternate_greetings": ["晚上好"]
                }}
            }),
        )
        .unwrap();
        assert_eq!(find(&paths, "local-whale").unwrap(), Some(entry.clone()));
        assert_eq!(entry["favorite"], true);
        let card = selected_card(&entry).unwrap();
        assert_eq!(
            tavern::convert(&card, "用户").unwrap().begin_dialogs[1],
            "晚上好"
        );
        let exported = export_v2(&card);
        assert_eq!(exported["spec"], "chara_card_v2");
        assert_eq!(exported["data"]["first_mes"], "晚上好");
        assert_eq!(entry["card"]["data"]["first_mes"], "你好");
    }
}
