use super::safe_error;
use crate::error::{HostError, Result as HostResult};
use crate::paths::{read_bounded, validate_absolute, AppPaths};
use crate::prefs::read_json;
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

fn roots(paths: &AppPaths) -> Vec<PathBuf> {
    let plugin = paths
        .persistent("astrbot")
        .join("data/plugin_data/astrbot_plugin_whaletalk_workbench");
    vec![
        plugin.join("workbench"),
        plugin,
        paths.persistent("manager").join("workbench"),
        paths.manager().join("workbench"),
    ]
}

fn owner(paths: &AppPaths) -> HostResult<String> {
    for path in [
        paths.persistent("manager").join("bigfish-setup.json"),
        paths.manager().join("bigfish-setup.json"),
    ] {
        if path.try_exists()? {
            let value = read_json(&path)?;
            if let Some(owner) = value["owner"].as_str().filter(|owner| !owner.is_empty()) {
                return Ok(owner.to_owned());
            }
        }
    }
    let config = paths.persistent("astrbot").join("data/cmd_config.json");
    if config.try_exists()? {
        let value = read_json(&config)?;
        if let Some(owner) = value["admins_id"].as_array().and_then(|ids| ids.first()) {
            return Ok(owner
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| owner.to_string()));
        }
    }
    Ok(String::new())
}

fn json_files(directory: &Path, maximum: u64) -> HostResult<Vec<Value>> {
    validate_absolute(directory)?;
    if !directory.try_exists()? {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for (index, entry) in fs::read_dir(directory)?.take(5001).enumerate() {
        if index == 5000 {
            return Err(HostError::message("鱼鱼记录过多，请先整理本地收件箱"));
        }
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let bytes = read_bounded(&path, maximum)?;
        let value: Value = serde_json::from_slice(&bytes)?;
        entries.push(value);
    }
    Ok(entries)
}

fn letters(paths: &AppPaths, owner: &str) -> HostResult<Vec<Value>> {
    if owner.is_empty() {
        return Ok(Vec::new());
    }
    let mut records = BTreeMap::new();
    for root in roots(paths) {
        for mut card in json_files(&root.join("letters"), 8192)? {
            let id = card["id"].as_str().unwrap_or_default().to_owned();
            if card["owner"] != owner || !valid_letter(&card) {
                continue;
            }
            if let Some(object) = card.as_object_mut() {
                object.remove("thumbnailPath");
            }
            let thumbnail = root.join("letters").join(format!("{id}.jpg"));
            if card["thumbnail"] == true && thumbnail.is_file() {
                validate_absolute(&thumbnail)?;
                let file = whaletalk_core::files::open_regular(&thumbnail)?;
                if file.metadata()?.len() <= 512_000 {
                    card["thumbnailPath"] = json!(thumbnail.display().to_string());
                }
            }
            records.entry(id).or_insert(card);
        }
    }
    let mut records: Vec<_> = records.into_values().collect();
    records.sort_by(|left, right| {
        right["createdAtMs"]
            .as_u64()
            .cmp(&left["createdAtMs"].as_u64())
            .then_with(|| right["id"].as_str().cmp(&left["id"].as_str()))
    });
    Ok(records)
}

fn valid_letter(card: &Value) -> bool {
    let id = card["id"].as_str().unwrap_or_default();
    let title = card["title"].as_str().unwrap_or_default();
    let author = card["author"].as_str().unwrap_or_default();
    if id.len() != 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !(1..=240).contains(&title.chars().count())
        || !(1..=120).contains(&author.chars().count())
        || !matches!(card["schema"].as_u64(), Some(1 | 2))
        || card["body"].as_str().is_none()
        || card["createdAtMs"].as_u64().is_none()
    {
        return false;
    }
    let raw = card["url"].as_str().unwrap_or_default();
    match card["platform"].as_str() {
        Some("bilibili") => {
            let video = card["videoId"].as_str().unwrap_or_default();
            video.len() == 12
                && video.starts_with("BV")
                && video.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && raw == format!("https://www.bilibili.com/video/{video}")
        }
        Some("douyin") => {
            let topic = card["topicId"].as_str().unwrap_or_default();
            if card["schema"] != 2
                || card["contentType"] != "hot_topic"
                || topic.is_empty()
                || topic.len() > 64
                || !topic
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return false;
            }
            reqwest::Url::parse(raw).is_ok_and(|url| {
                let mut query = url.query_pairs();
                let keyword_matches = query
                    .next()
                    .is_some_and(|(key, value)| key == "keyword" && value == title)
                    && query.next().is_none();
                url.scheme() == "https"
                    && url.host_str() == Some("www.douyin.com")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.port().is_none()
                    && url.fragment().is_none()
                    && url.path() == "/search"
                    && keyword_matches
            })
        }
        _ => false,
    }
}

fn activity(paths: &AppPaths, owner: &str) -> HostResult<Value> {
    let mut latest = json!(null);
    if owner.is_empty() {
        return Ok(latest);
    }
    for root in roots(paths) {
        let path = root.join("status.json");
        if path.try_exists()? {
            let value: Value = serde_json::from_slice(&read_bounded(&path, 4096)?)?;
            if value["letterOwner"] == owner
                && value["id"].is_string()
                && value["state"].is_string()
                && value["updatedAtMs"].as_u64() > latest["updatedAtMs"].as_u64()
            {
                latest = value;
            }
        }
    }
    Ok(latest)
}

#[tauri::command]
pub fn studio_fish_letters_list(state: State<'_, AppState>) -> Result<Value, String> {
    let owner = owner(&state.paths).map_err(safe_error)?;
    let letters = letters(&state.paths, &owner).map_err(safe_error)?;
    let status = activity(&state.paths, &owner).map_err(safe_error)?;
    Ok(json!({"owner": owner, "items": letters, "status": status}))
}

#[tauri::command]
pub fn studio_fish_discover(platform: String, state: State<'_, AppState>) -> Result<Value, String> {
    if !matches!(platform.as_str(), "bilibili" | "douyin") {
        return Err("发现平台必须为 bilibili 或 douyin".into());
    }
    let owner = owner(&state.paths).map_err(safe_error)?;
    discover(&state.paths, &platform, &owner).map_err(safe_error)
}

fn discover(paths: &AppPaths, platform: &str, owner: &str) -> HostResult<Value> {
    if owner.is_empty() {
        return Ok(json!({"owner": owner, "platform": platform, "items": [], "history": []}));
    }
    let letters = letters(paths, owner)?;
    let mut items: Vec<_> = letters
        .into_iter()
        .filter(|card| card["platform"] == platform)
        .collect();
    let mut history = Vec::new();
    for root in roots(paths) {
        for document in json_files(&root.join("watch-history"), 1024 * 1024)? {
            if document["owner"] == owner {
                for id in document["platforms"][platform]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if id.is_string() && !history.contains(id) {
                        history.push(id.clone());
                    }
                }
            }
        }
        for relative in [
            format!("discover/{platform}.json"),
            format!("{platform}-discover.json"),
        ] {
            let path = root.join(relative);
            if !path.try_exists()? {
                continue;
            }
            let value = read_json(&path)?;
            if value.get("owner").is_some_and(|value| value != owner) {
                continue;
            }
            for record in value
                .as_array()
                .or_else(|| value["items"].as_array())
                .into_iter()
                .flatten()
            {
                // Unscoped legacy caches may contain several owners' records.
                if record.get("owner").is_some_and(|value| value != owner)
                    || (value["owner"] != owner && record["owner"] != owner)
                {
                    continue;
                }
                let mut record = record.clone();
                if let Some(object) = record.as_object_mut() {
                    object.remove("thumbnailPath");
                }
                if !items.contains(&record) {
                    items.push(record);
                }
            }
        }
    }
    Ok(json!({"owner": owner, "platform": platform, "items": items, "history": history}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::write_json;

    #[test]
    fn untrusted_thumbnail_paths_are_removed_and_owners_are_isolated() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let root = paths.manager().join("workbench");
        let id = "a".repeat(64);
        let card = json!({
            "schema": 1, "id": id, "owner": "12345", "platform": "bilibili",
            "videoId": "BV1234567890", "url": "https://www.bilibili.com/video/BV1234567890",
            "title": "海洋", "author": "作者", "body": "来信", "createdAtMs": 1,
            "thumbnail": false, "thumbnailPath": "C:/private/secret.jpg"
        });
        write_json(&root.join(format!("letters/{id}.json")), &card).unwrap();
        let records = letters(&paths, "12345").unwrap();
        assert_eq!(records.len(), 1);
        assert!(records[0].get("thumbnailPath").is_none());
        assert!(letters(&paths, "54321").unwrap().is_empty());
        write_json(
            &root.join("discover/bilibili.json"),
            &json!([card, {"owner": "54321", "title": "private"}, {"title": "unscoped"}]),
        )
        .unwrap();
        let found = discover(&paths, "bilibili", "12345").unwrap();
        assert_eq!(found["items"].as_array().unwrap().len(), 1);
        assert!(found["items"][0].get("thumbnailPath").is_none());
        let empty = discover(&paths, "bilibili", "").unwrap();
        assert!(empty["items"].as_array().unwrap().is_empty());
    }
}
