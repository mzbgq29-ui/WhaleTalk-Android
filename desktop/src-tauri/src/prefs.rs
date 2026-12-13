//! Durable desktop preferences and the actual AstrBot companion configuration.
use crate::error::{HostError, Result};
use crate::paths::{read_bounded, validate_absolute, AppPaths};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use whaletalk_core::files::atomic_write;

pub const MEMORY_PLUGIN: &str = "astrbot_plugin_memory_companion";
pub const GROUP_PLUGIN: &str = "astrbot_plugin_group_chat_plus";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopPrefs {
    pub theme: String,
    pub glass: bool,
    pub minimize_to_tray: bool,
    pub status_command_enabled: bool,
    pub version_lock_enabled: bool,
    pub companion_memory_enabled: bool,
    pub companion_group_chat_enabled: bool,
    pub segmented_reply_enabled: bool,
    pub group_speaker_identity_enabled: bool,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            glass: true,
            minimize_to_tray: true,
            status_command_enabled: true,
            version_lock_enabled: true,
            companion_memory_enabled: true,
            companion_group_chat_enabled: false,
            segmented_reply_enabled: true,
            group_speaker_identity_enabled: true,
        }
    }
}

impl DesktopPrefs {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            return Err(HostError::message("主题必须为 system、light 或 dark"));
        }
        Ok(())
    }

    pub fn load(paths: &AppPaths) -> Result<Self> {
        let path = paths.manager().join("desktop-prefs.json");
        validate_absolute(&path)?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let prefs: Self = serde_json::from_slice(&read_bounded(&path, 65536)?)?;
        prefs.validate()?;
        Ok(prefs)
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        self.validate()?;
        write_json(&paths.manager().join("desktop-prefs.json"), &json!(self))
    }

    pub fn bot_config(&self, mut config: Value) -> Result<Value> {
        object(&mut config)?;
        config["platform_settings"] = object_value(&config["platform_settings"]);
        config["platform_settings"]["segmented_reply"] = json!({
            "enable": self.segmented_reply_enabled,
            "only_llm_result": true,
            "interval_method": "random",
            "interval": "0.4,1.2",
            "words_count_threshold": 180
        });
        config["provider_settings"] = object_value(&config["provider_settings"]);
        config["provider_settings"]["identifier"] = json!(self.group_speaker_identity_enabled);
        let identity = json!(self.group_speaker_identity_enabled);
        config["provider_settings"]["group_name_display"] = identity;
        if self.companion_group_chat_enabled {
            if allowed_groups(&config).is_empty() || !has_wake_word(&config) {
                return Err(HostError::message(
                    "启用群聊增强前，请设置允许的群号并关闭群聊仅 @ 回应",
                ));
            }
            config["platform_settings"]["empty_mention_waiting"] = json!(false);
            config["provider_ltm_settings"] = object_value(&config["provider_ltm_settings"]);
            config["provider_ltm_settings"]["group_icl_enable"] = json!(true);
            config["provider_ltm_settings"]["active_reply"] = json!({"enable": false});
        }
        Ok(config)
    }

    pub fn plugin_config(&self, plugin: &str, mut config: Value, bot: &Value) -> Result<Value> {
        object(&mut config)?;
        match plugin {
            MEMORY_PLUGIN => {
                let enabled = json!(self.companion_memory_enabled);
                for section in ["memory_capture", "memory_injection", "memory_humanization"] {
                    config[section] = object_value(&config[section]);
                    config[section]["enabled"] = enabled.clone();
                }
                config["scope_control"] = object_value(&config["scope_control"]);
                for key in [
                    "private_capture_enabled",
                    "group_capture_enabled",
                    "private_recall_enabled",
                    "group_recall_enabled",
                ] {
                    config["scope_control"][key] = enabled.clone();
                }
                config["memory_tools"] = object_value(&config["memory_tools"]);
                for key in [
                    "enable_recall_tool",
                    "enable_remember_tool",
                    "enable_person_weight_tool",
                    "enable_note_tools",
                    "enable_reconstruction_tool",
                ] {
                    config["memory_tools"][key] = enabled.clone();
                }
                config["memory_summary"] = object_value(&config["memory_summary"]);
                let summary = &mut config["memory_summary"];
                if !self.companion_memory_enabled || !summary["enabled"].is_boolean() {
                    summary["enabled"] = json!(false);
                }
                let limit = summary["max_calls_per_session_hour"].as_u64().unwrap_or(4);
                summary["max_calls_per_session_hour"] = json!(limit.clamp(1, 4));
                for (section, option) in [
                    ("identity", "merge_platform_accounts"),
                    (
                        "private_companion_bridge",
                        "cross_window_emotional_continuity_enabled",
                    ),
                    ("retrieval", "embedding_enabled"),
                    ("source_semantic", "enabled"),
                ] {
                    config[section] = object_value(&config[section]);
                    if config[section][option].is_null() {
                        config[section][option] = json!(false);
                    }
                }
                // Fill missing local defaults without clearing an explicit user selection on upgrade.
                for (section, key, default) in [
                    ("retrieval", "embedding_provider_id", ""),
                    ("retrieval", "mode", "basic"),
                    ("retrieval", "rerank_provider_id", ""),
                    ("source_semantic", "provider_id", ""),
                ] {
                    if config[section][key].is_null() {
                        config[section][key] = json!(default);
                    }
                }
                if !self.companion_memory_enabled {
                    config["retrieval"]["embedding_enabled"] = json!(false);
                    config["source_semantic"]["enabled"] = json!(false);
                }
            }
            GROUP_PLUGIN => {
                config["enable_group_chat"] = json!(self.companion_group_chat_enabled);
                config["enabled_groups"] = json!(allowed_groups(bot));
                config["enable_private_chat"] = json!(false);
                let provider = bot["provider_settings"]["default_provider_id"]
                    .as_str()
                    .unwrap_or("bigfish-chat");
                config["decision_ai_provider_id"] = json!(provider);
                config["decision_ai_include_persona"] = json!(true);
                for key in [
                    "enable_web_panel",
                    "enable_image_processing",
                    "enable_proactive_chat",
                    "enable_proactive_ai_judge",
                    "enable_frequency_adjuster",
                    "enable_memory_injection",
                ] {
                    config[key] = json!(false);
                }
                config["enable_humanize_mode"] = json!(true);
                config["enable_typing_simulator"] = json!(true);
            }
            _ => return Err(HostError::message("未知陪伴插件")),
        }
        Ok(config)
    }

    pub fn sync_files(&self, paths: &AppPaths) -> Result<()> {
        let data = paths.persistent("astrbot").join("data");
        let path = data.join("cmd_config.json");
        if !path.try_exists()? {
            return Ok(());
        }
        let bot = self.bot_config(read_json(&path)?)?;
        let mut plugins = Vec::new();
        for plugin in [MEMORY_PLUGIN, GROUP_PLUGIN] {
            let path = data.join(format!("config/{plugin}_config.json"));
            let previous = if path.try_exists()? {
                read_json(&path)?
            } else {
                json!({})
            };
            plugins.push((path, self.plugin_config(plugin, previous, &bot)?));
        }
        write_json(&path, &bot)?;
        for (path, config) in plugins {
            write_json(&path, &config)?;
        }
        Ok(())
    }
}

pub fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read_bounded(
        path,
        16 * 1024 * 1024,
    )?)?)
}

pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    validate_absolute(path)?;
    let bytes = serde_json::to_vec_pretty(value)?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(HostError::message("JSON 文件超过 16 MiB 限制"));
    }
    atomic_write(path, &bytes)?;
    Ok(())
}

fn object(value: &mut Value) -> Result<()> {
    if !value.is_object() {
        return Err(HostError::message("配置必须是 JSON 对象"));
    }
    Ok(())
}

fn object_value(value: &Value) -> Value {
    if value.is_object() {
        value.clone()
    } else {
        json!({})
    }
}

fn allowed_groups(bot: &Value) -> Vec<String> {
    let mut groups: Vec<_> = bot["platform_settings"]["id_whitelist"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|value| {
            (5..=20).contains(&value.len())
                && !value.starts_with('0')
                && value.bytes().all(|byte| byte.is_ascii_digit())
        })
        .map(str::to_owned)
        .collect();
    groups.sort();
    groups.dedup();
    groups
}

fn has_wake_word(bot: &Value) -> bool {
    bot["wake_prefix"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|value| !value.trim().is_empty() && value != "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_control_real_config_fields() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let prefs = DesktopPrefs {
            theme: "dark".into(),
            minimize_to_tray: false,
            status_command_enabled: false,
            companion_memory_enabled: false,
            segmented_reply_enabled: false,
            group_speaker_identity_enabled: false,
            ..DesktopPrefs::default()
        };
        prefs.save(&paths).unwrap();
        assert_eq!(DesktopPrefs::load(&paths).unwrap(), prefs);
        let bot = prefs.bot_config(json!({"unrelated": 7})).unwrap();
        assert_eq!(bot["unrelated"], 7);
        assert_eq!(bot["platform_settings"]["segmented_reply"]["enable"], false);
        assert_eq!(bot["provider_settings"]["identifier"], false);
        let memory = prefs.plugin_config(MEMORY_PLUGIN, json!({}), &bot).unwrap();
        assert_eq!(memory["memory_capture"]["enabled"], false);
        assert_eq!(memory["memory_tools"]["enable_remember_tool"], false);
        assert_eq!(memory["memory_summary"]["enabled"], false);
    }

    #[test]
    fn upgrades_keep_explicit_memory_preferences_and_bound_automatic_summaries() {
        let old = json!({"retrieval":{"embedding_provider_id":"chosen","embedding_enabled":true,"mode":"custom"},
            "memory_summary":{"enabled":true,"max_calls_per_session_hour":24}});
        let cfg = DesktopPrefs::default()
            .plugin_config(MEMORY_PLUGIN, old.clone(), &json!({}))
            .unwrap();
        assert_eq!(cfg["retrieval"]["mode"], "custom");
        assert_eq!(cfg["retrieval"]["embedding_provider_id"], "chosen");
        assert_eq!(cfg["memory_summary"]["enabled"], true);
        assert_eq!(cfg["memory_summary"]["max_calls_per_session_hour"], 4);
        let off = DesktopPrefs {
            companion_memory_enabled: false,
            ..Default::default()
        }
        .plugin_config(MEMORY_PLUGIN, old, &json!({}))
        .unwrap();
        assert_eq!(off["retrieval"]["embedding_enabled"], false);
        assert_eq!(off["memory_summary"]["enabled"], false);
    }
    #[test]
    fn group_chat_never_treats_empty_allowlist_as_all_groups() {
        let prefs = DesktopPrefs {
            companion_group_chat_enabled: true,
            ..DesktopPrefs::default()
        };
        assert!(prefs.bot_config(json!({"wake_prefix": ["鲸鱼"]})).is_err());
        let mut bot = json!({"platform_settings": {"id_whitelist": ["12345"]}});
        assert!(prefs.bot_config(bot.clone()).is_err());
        bot["wake_prefix"] = json!(["鲸鱼"]);
        let bot = prefs.bot_config(bot).unwrap();
        let group = prefs.plugin_config(GROUP_PLUGIN, json!({}), &bot).unwrap();
        assert_eq!(group["enable_group_chat"], true);
        assert_eq!(group["enabled_groups"], json!(["12345"]));
        assert_eq!(group["enable_web_panel"], false);
    }
}
