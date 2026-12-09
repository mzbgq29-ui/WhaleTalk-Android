//! AstrBot 4.29.3 ↔ SnowLuma OneBot configuration synchronization.
//! Managed connections are replaced by name, preserving unrelated user connections.

use crate::files::{atomic_write, is_link, open_regular};
use crate::{CoreError, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct OneBotBridge {
    pub platform_id: String,
    pub enabled: bool,
    pub port: u16,
    pub token: String,
}

impl fmt::Debug for OneBotBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OneBotBridge")
            .field("platform_id", &self.platform_id)
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field("token", &"[已隐藏]")
            .finish()
    }
}

pub fn qq_platform_id(document: &Value) -> &str {
    qq_configuration(document)
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("qq")
}

pub fn display_platform_id(id: &str) -> String {
    if id == "napcat" {
        "QQ".into()
    } else if let Some(suffix) = id.strip_prefix("napcat:") {
        format!("QQ:{suffix}")
    } else {
        id.into()
    }
}

fn qq_configuration(document: &Value) -> Option<&Value> {
    document
        .get("platform")?
        .as_array()?
        .iter()
        .find(|platform| {
            platform.get("type").and_then(Value::as_str) == Some("aiocqhttp")
                && matches!(
                    platform.get("id").and_then(Value::as_str),
                    Some("qq" | "napcat")
                )
        })
}

pub fn extract_onebot_bridge(document: &Value) -> Result<Option<OneBotBridge>> {
    let Some(platform) = qq_configuration(document) else {
        return Ok(None);
    };
    let value = platform.get("ws_reverse_port");
    let port = value
        .and_then(Value::as_i64)
        .or_else(|| {
            value
                .and_then(Value::as_str)
                .and_then(|v| v.parse::<i64>().ok())
        })
        .unwrap_or(6199);
    if !(1024..=65535).contains(&port) {
        return Err(CoreError::Invalid(
            "OneBot 反向 WebSocket 端口须在 1024–65535 之间".into(),
        ));
    }
    let enabled = platform
        .get("enable")
        .and_then(Value::as_bool)
        .or_else(|| {
            platform
                .get("enable")
                .and_then(Value::as_str)
                .and_then(|value| {
                    if value.eq_ignore_ascii_case("true") {
                        Some(true)
                    } else if value.eq_ignore_ascii_case("false") {
                        Some(false)
                    } else {
                        None
                    }
                })
        })
        .unwrap_or(true);
    Ok(Some(OneBotBridge {
        platform_id: qq_platform_id(document).into(),
        enabled,
        port: port as u16,
        token: platform
            .get("ws_reverse_token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .into(),
    }))
}

/// Mirror SnowStatusCommand.kt: inherited globals, then own fields, then app switches.
pub fn status_command_configuration(
    previous: Option<&Value>,
    enabled: bool,
    inherited: Option<&Value>,
) -> Value {
    let mut result = inherited
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(previous) = previous.and_then(Value::as_object) {
        result.extend(previous.clone());
    }
    result.insert("enabled".into(), Value::Bool(enabled));
    result.insert("swallow".into(), Value::Bool(true));
    result
        .entry("trigger")
        .or_insert_with(|| Value::String("#sl".into()));
    result.entry("cooldownSeconds").or_insert_with(|| json!(5));
    Value::Object(result)
}

pub fn synchronize_document(
    original: &Value,
    bridge: &OneBotBridge,
    status_enabled: bool,
    inherited_status: Option<&Value>,
) -> Result<Value> {
    let mut document = original
        .as_object()
        .cloned()
        .ok_or_else(|| CoreError::Invalid("OneBot 配置须为 JSON 对象".into()))?;
    let mut networks = document
        .get("networks")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            let mut value = Map::new();
            for key in ["httpServers", "httpClients", "wsServers"] {
                value.insert(key.into(), Value::Array(Vec::new()));
            }
            value
        });
    let mut clients = Vec::new();
    if let Some(existing) = networks.get("wsClients").and_then(Value::as_array) {
        for client in existing {
            let object = client
                .as_object()
                .ok_or_else(|| CoreError::Invalid("wsClients 中的连接须为 JSON 对象".into()))?;
            if !matches!(
                object.get("name").and_then(Value::as_str),
                Some("BigFish-AstrBot" | "WhaleTalk-AstrBot")
            ) {
                clients.push(client.clone());
            }
        }
    }
    clients.push(json!({
        "name": "WhaleTalk-AstrBot", "enabled": bridge.enabled,
        "url": format!("ws://127.0.0.1:{}/ws", bridge.port), "role": "Universal",
        "accessToken": bridge.token, "messageFormat": "array", "reportSelfMessage": false,
        "reconnectIntervalMs": 5000,
    }));
    networks.insert("wsClients".into(), Value::Array(clients));
    document.insert("networks".into(), Value::Object(networks));
    let inherited = if document.get("mode").and_then(Value::as_str) == Some("snapshot") {
        None
    } else {
        inherited_status
    };
    let status =
        status_command_configuration(document.get("statusCommand"), status_enabled, inherited);
    document.insert("statusCommand".into(), status);
    Ok(Value::Object(document))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigChange {
    /// RFC 6901 JSON pointer; the empty path identifies the root document.
    pub path: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileDiff {
    pub name: String,
    pub created: bool,
    pub changes: Vec<ConfigChange>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDiffPreview {
    pub files: Vec<ConfigFileDiff>,
}

impl ConfigDiffPreview {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn between(before: &Value, after: &Value) -> Vec<ConfigChange> {
        let mut changes = Vec::new();
        diff(Some(before), Some(after), "", &mut changes);
        changes
    }
}

fn sensitive_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().replace(['_', '-'], "").as_str(),
        "password"
            | "passwd"
            | "token"
            | "accesstoken"
            | "apikey"
            | "secret"
            | "authorization"
            | "key"
            | "wsreversetoken"
    )
}

fn redact_value(value: &Value, key: &str) -> Value {
    if sensitive_key(key) {
        return Value::String("[已隐藏]".into());
    }
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(name, value)| (name.clone(), redact_value(value, name)))
                .collect(),
        ),
        Value::Array(values) => Value::Array(
            values
                .iter()
                .map(|value| redact_value(value, key))
                .collect(),
        ),
        Value::String(value) => Value::String(crate::redactor::redact(value)),
        other => other.clone(),
    }
}

fn diff(
    before: Option<&Value>,
    after: Option<&Value>,
    path: &str,
    changes: &mut Vec<ConfigChange>,
) {
    if before == after {
        return;
    }
    match (before, after) {
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let part = key.replace('~', "~0").replace('/', "~1");
                diff(a.get(key), b.get(key), &format!("{path}/{part}"), changes);
            }
        }
        _ => {
            let key = path
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .replace("~1", "/")
                .replace("~0", "~");
            changes.push(ConfigChange {
                path: path.into(),
                before: before.map(|v| redact_value(v, &key)),
                after: after.map(|v| redact_value(v, &key)),
            });
        }
    }
}

struct PendingConfig {
    path: PathBuf,
    original_bytes: Option<Vec<u8>>,
    bytes: Vec<u8>,
}

/// A reviewable plan carries redacted public diffs and private credential-bearing writes.
pub struct ConfigSyncPlan {
    pub preview: ConfigDiffPreview,
    pending: Vec<PendingConfig>,
}

impl fmt::Debug for ConfigSyncPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigSyncPlan")
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

impl ConfigSyncPlan {
    /// Revalidate all originals before any write so an edited preview cannot silently
    /// overwrite changes made by the user or another SnowLuma configuration writer.
    pub fn apply(self) -> Result<ConfigDiffPreview> {
        for item in &self.pending {
            check_no_links(&item.path)?;
            let current = read_optional_bytes(&item.path)?;
            if current != item.original_bytes {
                return Err(CoreError::Invalid(
                    "配置在预览后发生变化，请重新预览".into(),
                ));
            }
        }
        for item in &self.pending {
            atomic_write(&item.path, &item.bytes)?;
        }
        Ok(self.preview)
    }
}

fn check_no_links(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if is_link(&metadata) => {
                return Err(CoreError::Invalid(
                    "配置路径不可经过符号链接或重解析点".into(),
                ))
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn read_optional_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match open_regular(path) {
        Ok(file) => {
            if file.metadata()?.len() > MAX_CONFIG_BYTES {
                return Err(CoreError::Invalid("配置文件超过 16 MiB 限制".into()));
            }
            let mut bytes = Vec::new();
            file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_CONFIG_BYTES {
                return Err(CoreError::Invalid("配置文件超过 16 MiB 限制".into()));
            }
            Ok(Some(bytes))
        }
        Err(CoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn preview_onebot_sync(
    cmd_config: &Value,
    config_dir: &Path,
    status_enabled: bool,
) -> Result<ConfigSyncPlan> {
    let bridge = extract_onebot_bridge(cmd_config)?
        .ok_or_else(|| CoreError::Invalid("请先完成机器人设置，创建本机 QQ 消息通道".into()))?;
    check_no_links(config_dir)?;
    let mut names = BTreeSet::from(["onebot.json".to_owned()]);
    static RE: OnceLock<Regex> = OnceLock::new();
    let profile = RE
        .get_or_init(|| Regex::new(r"^onebot_[0-9]{5,20}\.json$").expect("static profile pattern"));
    match fs::read_dir(config_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if let Some(name) = entry
                    .file_name()
                    .to_str()
                    .filter(|name| profile.is_match(name))
                {
                    names.insert(name.to_owned());
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let global_path = config_dir.join("onebot.json");
    check_no_links(&global_path)?;
    let global_bytes = read_optional_bytes(&global_path)?;
    let global = global_bytes
        .as_ref()
        .map(|bytes| serde_json::from_slice::<Value>(bytes))
        .transpose()?;
    let inherited = global.as_ref().and_then(|value| value.get("statusCommand"));
    let mut pending = Vec::new();
    let mut preview = ConfigDiffPreview::default();
    for name in names {
        let path = config_dir.join(&name);
        check_no_links(&path)?;
        let original_bytes = if name == "onebot.json" {
            global_bytes.clone()
        } else {
            read_optional_bytes(&path)?
        };
        let original = original_bytes
            .as_ref()
            .map(|bytes| serde_json::from_slice::<Value>(bytes))
            .transpose()?;
        let before = original.clone().unwrap_or_else(|| json!({}));
        let after = synchronize_document(&before, &bridge, status_enabled, inherited)?;
        if original.is_some() && before == after {
            continue;
        }
        let changes = ConfigDiffPreview::between(&before, &after);
        preview.files.push(ConfigFileDiff {
            name,
            created: original.is_none(),
            changes,
        });
        let mut bytes = serde_json::to_vec_pretty(&after)?;
        bytes.push(b'\n');
        pending.push(PendingConfig {
            path,
            original_bytes,
            bytes,
        });
    }
    Ok(ConfigSyncPlan { preview, pending })
}

pub fn sync_onebot(
    cmd_config: &Path,
    config_dir: &Path,
    status_enabled: bool,
) -> Result<ConfigDiffPreview> {
    check_no_links(cmd_config)?;
    let bytes = read_optional_bytes(cmd_config)?
        .ok_or_else(|| CoreError::Invalid("未找到 AstrBot cmd_config.json".into()))?;
    let document = serde_json::from_slice(&bytes)?;
    preview_onebot_sync(&document, config_dir, status_enabled)?.apply()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> Value {
        json!({"platform":[{"id":"qq","type":"aiocqhttp","enable":true,"ws_reverse_port":6199,"ws_reverse_token":"private-reverse-token"}]})
    }

    fn bridge() -> OneBotBridge {
        extract_onebot_bridge(&bot()).unwrap().unwrap()
    }

    #[test]
    fn selects_qq_or_legacy_platform_without_renaming_history() {
        let value = json!({"platform":[{"id":"other","type":"aiocqhttp"},{"id":"napcat","type":"aiocqhttp"}]});
        let bridge = extract_onebot_bridge(&value).unwrap().unwrap();
        assert_eq!(bridge.platform_id, "napcat");
        assert_eq!(bridge.port, 6199);
        assert!(bridge.enabled);
        assert_eq!(
            display_platform_id("napcat:FriendMessage:100001"),
            "QQ:FriendMessage:100001"
        );
        assert!(extract_onebot_bridge(&json!({})).unwrap().is_none());
    }

    #[test]
    fn validates_bridge_port_and_hides_token_from_debug() {
        for port in [0, 1023, 65536] {
            let mut value = bot();
            value["platform"][0]["ws_reverse_port"] = json!(port);
            assert!(extract_onebot_bridge(&value).is_err());
        }
        let mut value = bot();
        value["platform"][0]["ws_reverse_port"] = json!("6200");
        value["platform"][0]["enable"] = json!(false);
        let bridge = extract_onebot_bridge(&value).unwrap().unwrap();
        assert_eq!(bridge.port, 6200);
        assert!(!bridge.enabled);
        assert!(!format!("{bridge:?}").contains("private-reverse-token"));
    }

    #[test]
    fn preserves_unmanaged_connections_and_replaces_both_managed_names() {
        let original = json!({"custom":42,"networks":{"httpServers":[{"port":1234}],"wsClients":[{"name":"mine","url":"ws://remote"},{"name":"BigFish-AstrBot"},{"name":"WhaleTalk-AstrBot"}]}});
        let result = synchronize_document(&original, &bridge(), true, None).unwrap();
        let clients = result["networks"]["wsClients"].as_array().unwrap();
        assert_eq!(clients.len(), 2);
        assert_eq!(clients[0], original["networks"]["wsClients"][0]);
        assert_eq!(clients[1]["url"], "ws://127.0.0.1:6199/ws");
        assert_eq!(clients[1]["accessToken"], "private-reverse-token");
        assert_eq!(
            result["networks"]["httpServers"],
            original["networks"]["httpServers"]
        );
        assert_eq!(result["custom"], 42);
    }

    #[test]
    fn preserves_custom_status_trigger_and_cooldown_with_app_switches() {
        let previous =
            json!({"enabled":false,"swallow":false,"trigger":"!status","cooldownSeconds":12});
        let result = status_command_configuration(Some(&previous), true, None);
        assert_eq!(result["trigger"], "!status");
        assert_eq!(result["cooldownSeconds"], 12);
        assert_eq!(result["enabled"], true);
        assert_eq!(result["swallow"], true);
        assert_eq!(previous["enabled"], false);
        assert_eq!(
            status_command_configuration(None, false, None),
            json!({"enabled":false,"swallow":true,"trigger":"#sl","cooldownSeconds":5})
        );
    }

    #[test]
    fn account_overlays_inherit_global_status_and_snapshot_does_not() {
        let global = json!({"trigger":"!health","cooldownSeconds":20});
        let own = json!({"statusCommand":{"cooldownSeconds":10}});
        let overlay = synchronize_document(&own, &bridge(), true, Some(&global)).unwrap();
        assert_eq!(overlay["statusCommand"]["trigger"], "!health");
        assert_eq!(overlay["statusCommand"]["cooldownSeconds"], 10);
        let snapshot =
            synchronize_document(&json!({"mode":"snapshot"}), &bridge(), true, Some(&global))
                .unwrap();
        assert_eq!(snapshot["statusCommand"]["trigger"], "#sl");
    }

    #[test]
    fn malformed_document_or_client_fails_without_mutating_input() {
        assert!(synchronize_document(&json!([]), &bridge(), true, None).is_err());
        assert!(synchronize_document(
            &json!({"networks":{"wsClients":[3]}}),
            &bridge(),
            true,
            None
        )
        .is_err());
    }

    #[test]
    fn preview_creates_base_and_updates_only_valid_profiles() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("config");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("onebot_100001.json"), b"{}").unwrap();
        fs::write(dir.join("onebot_bad.json"), b"preserve").unwrap();
        let plan = preview_onebot_sync(&bot(), &dir, true).unwrap();
        assert_eq!(plan.preview.files.len(), 2);
        assert!(!dir.join("onebot.json").exists());
        assert!(!format!("{plan:?}").contains("private-reverse-token"));
        plan.apply().unwrap();
        let base: Value =
            serde_json::from_slice(&fs::read(dir.join("onebot.json")).unwrap()).unwrap();
        assert_eq!(base["statusCommand"]["trigger"], "#sl");
        assert_eq!(fs::read(dir.join("onebot_bad.json")).unwrap(), b"preserve");
        assert!(preview_onebot_sync(&bot(), &dir, true)
            .unwrap()
            .preview
            .is_empty());
    }

    #[test]
    fn preview_rejects_edits_since_review_before_any_write() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("onebot.json");
        fs::write(&base, b"{}").unwrap();
        let plan = preview_onebot_sync(&bot(), temp.path(), true).unwrap();
        fs::write(&base, b"{\"user\":1}").unwrap();
        assert!(plan.apply().is_err());
        assert_eq!(fs::read(&base).unwrap(), b"{\"user\":1}");
    }

    #[test]
    fn recursive_diff_redacts_credentials_and_escapes_pointer_names() {
        let changes = ConfigDiffPreview::between(
            &json!({"a/b":{"~x":0},"ws_reverse_token":"old-secret"}),
            &json!({"a/b":{"~x":1},"ws_reverse_token":"new-secret","nested":{"accessToken":"hidden-value"}}),
        );
        let text = serde_json::to_string(&changes).unwrap();
        for secret in ["old-secret", "new-secret", "hidden-value"] {
            assert!(!text.contains(secret));
        }
        assert!(changes.iter().any(|change| change.path == "/a~1b/~0x"));
        assert!(text.contains("[已隐藏]"));
    }

    #[test]
    fn file_api_reads_cmd_config_and_creates_new_config_directory() {
        let temp = tempfile::tempdir().unwrap();
        let cmd = temp.path().join("cmd_config.json");
        fs::write(&cmd, serde_json::to_vec(&bot()).unwrap()).unwrap();
        let dir = temp.path().join("config");
        assert_eq!(sync_onebot(&cmd, &dir, false).unwrap().files.len(), 1);
        let value: Value =
            serde_json::from_slice(&fs::read(dir.join("onebot.json")).unwrap()).unwrap();
        assert_eq!(value["statusCommand"]["enabled"], false);
    }

    #[test]
    fn fails_on_missing_platform_invalid_json_and_large_config() {
        let temp = tempfile::tempdir().unwrap();
        assert!(preview_onebot_sync(&json!({}), temp.path(), true).is_err());
        fs::write(temp.path().join("onebot.json"), b"not json").unwrap();
        assert!(preview_onebot_sync(&bot(), temp.path(), true).is_err());
        let file = fs::File::create(temp.path().join("onebot.json")).unwrap();
        file.set_len(MAX_CONFIG_BYTES + 1).unwrap();
        assert!(preview_onebot_sync(&bot(), temp.path(), true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_profile_symlink_without_writing_outside_config() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        fs::write(&outside, b"{}").unwrap();
        let dir = temp.path().join("config");
        fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("onebot_100001.json")).unwrap();
        assert!(preview_onebot_sync(&bot(), &dir, true).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"{}");
    }
}
