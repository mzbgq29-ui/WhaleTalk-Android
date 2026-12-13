//! Crash recovery for the four independent AstrBot config APIs. Never restore an old profile wholesale.
use crate::error::{HostError, Result};
use crate::paths::AppPaths;
use crate::prefs::{read_json, write_json};
use serde_json::{json, Value};
use std::path::PathBuf;
use whaletalk_core::files::sha256_bytes;

fn file(paths: &AppPaths) -> PathBuf {
    paths.manager().join("config-update.json")
}
fn config(paths: &AppPaths) -> PathBuf {
    paths.persistent("astrbot").join("data/cmd_config.json")
}
fn conflict() -> HostError {
    HostError::message("配置已在其他位置修改，请重新预览后保存")
}
pub fn revision(value: &Value) -> String {
    sha256_bytes(value.to_string().as_bytes())
}
pub fn model_revision(doc: &Value) -> String {
    let id = &doc["agent_runner"]["config"]["model"]["provider_id"];
    if !id.is_string() {
        return String::new();
    }
    let Some(model) = doc["provider"]
        .as_array()
        .and_then(|v| v.iter().find(|p| &p["id"] == id))
    else {
        return String::new();
    };
    let source = doc["provider_sources"]
        .as_array()
        .and_then(|v| v.iter().find(|p| p["id"] == model["provider_source_id"]))
        .unwrap_or(&Value::Null);
    let projection = |v: &Value| {
        serde_json::json!([
            v["id"],
            v["enable"],
            v["model"],
            v["api_base"],
            v["key"],
            v["custom_headers"],
            v["modalities"]
        ])
    };
    revision(&json!([
        projection(model),
        projection(source),
        model["provider_source_id"]
    ]))
}
pub fn pending(paths: &AppPaths) -> Result<bool> {
    Ok(file(paths).try_exists()?)
}
pub fn disk(paths: &AppPaths) -> Result<Value> {
    let path = config(paths);
    if path.try_exists()? {
        read_json(&path)
    } else {
        Ok(json!({}))
    }
}

// Named arrays are registries. Merge a changed provider by ID, never by its position.
fn merge(
    field: &str,
    before: Option<&Value>,
    after: Option<&Value>,
    live: Option<&Value>,
) -> Result<Option<Value>> {
    if before == after || live == after {
        return Ok(live.cloned());
    }
    if live == before {
        return Ok(after.cloned());
    }
    if let (Some(Value::Object(next)), Some(Value::Object(current))) = (after, live) {
        let mut result = current.clone();
        let old = before
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for key in old
            .keys()
            .chain(next.keys().filter(|key| !old.contains_key(*key)))
        {
            let updated = merge(key, old.get(key), next.get(key), current.get(key))?;
            if let Some(value) = updated {
                result.insert(key.clone(), value);
            } else {
                result.remove(key);
            }
        }
        return Ok(Some(Value::Object(result)));
    }
    if matches!(field, "platform" | "provider" | "provider_sources") {
        if let (Some(Value::Array(next)), Some(Value::Array(current))) = (after, live) {
            let mut result = current.clone();
            for entry in next {
                let id = entry["id"].as_str().ok_or_else(conflict)?;
                let old = before
                    .and_then(Value::as_array)
                    .and_then(|items| items.iter().find(|v| v["id"] == id));
                if Some(entry) == old {
                    continue;
                }
                let index = current.iter().position(|v| v["id"] == id);
                let value = merge("entry", old, Some(entry), index.map(|i| &current[i]))?
                    .ok_or_else(conflict)?;
                if let Some(i) = index {
                    result[i] = value;
                } else {
                    result.push(value);
                }
            }
            return Ok(Some(Value::Array(result)));
        }
    }
    Err(conflict())
}

fn target(journal: &Value, current: &Value) -> Result<Value> {
    if journal["schema"] != 1 || !journal["base"].is_object() || !journal["target"].is_object() {
        return Err(conflict());
    }
    merge(
        "",
        Some(&journal["base"]),
        Some(&journal["target"]),
        Some(current),
    )?
    .ok_or_else(conflict)
}
pub fn begin(paths: &AppPaths, base: &Value, next: &Value, offline: bool) -> Result<()> {
    if !base.is_object() || !next.is_object() {
        return Err(conflict());
    }
    let current = disk(paths)?;
    let existing = file(paths);
    let mut record = json!({"schema":1,"base":base,"target":next,"offline":offline});
    if existing.try_exists()? {
        let previous = read_json(&existing)?;
        if previous["offline"] != true || !offline || target(&previous, &current)? != current {
            return Err(HostError::message("请先重启思考引擎，恢复上次未完成的设置"));
        }
        record["base"] = previous["base"].clone();
    }
    if offline && &current != base {
        return Err(conflict());
    }
    // A full projection is only held in the private manager directory, never in logs or backups.
    write_json(&existing, &record)
}
pub fn recover_stopped(paths: &AppPaths) -> Result<()> {
    if !pending(paths)? {
        return Ok(());
    }
    let current = disk(paths)?;
    let merged = target(&read_json(&file(paths))?, &current)?;
    if merged != current {
        write_json(&config(paths), &merged)?;
    }
    Ok(())
}
pub fn finish(paths: &AppPaths, live: &Value) -> Result<()> {
    if !pending(paths)? {
        return Ok(());
    }
    let record = read_json(&file(paths))?;
    let current = disk(paths)?;
    if target(&record, &current)? != current || &target(&record, live)? != live {
        return Err(HostError::message("配置尚未完全生效，请重启思考引擎后重试"));
    }
    std::fs::remove_file(file(paths))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_stages_merge_unrelated_edits_and_reject_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(root.path().into());
        paths.initialize().unwrap();
        let base = json!({"provider_sources":[],"provider":[],"platform":[],"wake_prefix":["a"],"custom":1});
        let next = json!({"provider_sources":[{"id":"s"}],"provider":[{"id":"m"}],"platform":[{"id":"p"}],"wake_prefix":["b"],"custom":1});
        for stage in 0..=4 {
            write_json(&config(&paths), &base).unwrap();
            begin(&paths, &base, &next, false).unwrap();
            let mut current = base.clone();
            for key in ["provider_sources", "provider", "platform", "wake_prefix"]
                .into_iter()
                .take(stage)
            {
                current[key] = next[key].clone();
            }
            current["custom"] = json!(2);
            write_json(&config(&paths), &current).unwrap();
            recover_stopped(&paths).unwrap();
            recover_stopped(&paths).unwrap();
            let mut expected = next.clone();
            expected["custom"] = json!(2);
            assert_eq!(disk(&paths).unwrap(), expected);
            assert!(finish(&paths, &base).is_err());
            assert!(pending(&paths).unwrap());
            finish(&paths, &expected).unwrap();
        }
        begin(&paths, &base, &next, false).unwrap();
        let mut other = base;
        other["wake_prefix"] = json!(["c"]);
        write_json(&config(&paths), &other).unwrap();
        assert!(recover_stopped(&paths).is_err());
        assert_eq!(disk(&paths).unwrap(), other);
    }
}
