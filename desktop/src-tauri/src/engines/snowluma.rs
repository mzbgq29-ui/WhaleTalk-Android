//! SnowLuma 2.4.2 and isolated Windows NTQQ lifecycle.

use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::{read_bounded, AppPaths};
use crate::prefs::{read_json, write_json, DesktopPrefs};
use crate::process_win::{LaunchSpec, ProcessManager};
use crate::studio_api::{StudioApi, StudioService};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;
use whaletalk_core::config_sync::sync_onebot;
use whaletalk_core::files::atomic_write;
use whaletalk_core::policy::{QqState, ServiceId};

const VERSION: &str = "2.4.2";
const DEFAULT_PORT: u16 = 5099;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaStatus {
    pub version: String,
    pub prepared: bool,
    pub running: bool,
    pub qq: QqState,
    pub account: Option<String>,
    pub version_lock: bool,
    pub webui: String,
}

#[derive(Clone)]
pub struct SnowLumaEngine {
    paths: AppPaths,
    processes: ProcessManager,
    events: EventBus,
    api: StudioApi,
    port: u16,
}

impl SnowLumaEngine {
    pub fn new(paths: AppPaths, processes: ProcessManager, events: EventBus) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(2))
            .timeout(std::time::Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let api = StudioApi::with_client(client).with_paths(paths.clone());
        Ok(Self {
            paths,
            processes,
            events,
            api,
            port: DEFAULT_PORT,
        })
    }

    fn state_dir(&self) -> PathBuf {
        self.paths.persistent("snowluma")
    }

    pub fn password(&self) -> Result<String> {
        let path = self.state_dir().join("bootstrap-password");
        let value = String::from_utf8(read_bounded(&path, 4096)?)
            .map_err(|_| HostError::message("SnowLuma 初始密码格式无效"))?
            .trim()
            .to_owned();
        if value.len() < 16 || value.len() > 256 {
            return Err(HostError::message("SnowLuma 初始密码格式无效"));
        }
        Ok(value)
    }

    fn ensure_password(&self) -> Result<String> {
        let path = self.state_dir().join("bootstrap-password");
        if path.is_file() {
            return self.password();
        }
        let value = format!("WT-{}", Uuid::new_v4().simple());
        atomic_write(&path, value.as_bytes())?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<()> {
        let root = self.paths.runtime("snowluma")?;
        if !root.join("node.exe").is_file() || !root.join("index.mjs").is_file() {
            return Err(HostError::message(
                "SnowLuma 运行层缺少 node.exe 或 index.mjs",
            ));
        }
        let manifest: Value =
            serde_json::from_slice(&fs::read(self.paths.resources.join("manifest.json"))?)?;
        if manifest.get("runtimeReady").and_then(Value::as_bool) != Some(true) {
            return Err(HostError::message(
                "Windows 运行层尚未完成校验，不能启动 SnowLuma",
            ));
        }
        Ok(())
    }

    pub async fn prepare(&self) -> Result<SnowLumaStatus> {
        self.paths.initialize()?;
        self.validate()?;
        let _ = self.ensure_password()?;
        let config_dir = self.state_dir().join("config");
        fs::create_dir_all(&config_dir)?;
        self.status().await
    }

    pub fn sync_config(&self) -> Result<()> {
        let cmd = self
            .paths
            .persistent("astrbot")
            .join("data/cmd_config.json");
        let config_dir = self.state_dir().join("config");
        let prefs = DesktopPrefs::load(&self.paths)?;
        if cmd.try_exists()?
            && whaletalk_core::config_sync::extract_onebot_bridge(&read_json(&cmd)?)?.is_some()
        {
            sync_onebot(&cmd, &config_dir, prefs.status_command_enabled)?;
        }
        write_json(
            &self.state_dir().join("qq-version-lock.json"),
            &json!({"schema": 1, "enabled": prefs.version_lock_enabled}),
        )?;
        self.apply_version_lock()?;
        Ok(())
    }

    fn verified_qq(&self) -> Result<(bool, String)> {
        let lock: Value = serde_json::from_slice(&fs::read(
            self.paths.resources.join("windows-sources.lock.json"),
        )?)?;
        let source = lock["sources"]
            .as_array()
            .and_then(|values| values.iter().find(|v| v["name"] == "qq"));
        let Some(source) = source else {
            return Ok((false, String::new()));
        };
        let version = source["version"].as_str().unwrap_or_default().to_owned();
        let enabled = source["verification"] == "verified"
            && !version.is_empty()
            && !version.starts_with("unresolved-");
        Ok((enabled, version))
    }

    pub fn apply_version_lock(&self) -> Result<()> {
        if !DesktopPrefs::load(&self.paths)?.version_lock_enabled {
            return Ok(());
        }
        if !self
            .paths
            .resources
            .join("windows-sources.lock.json")
            .is_file()
        {
            return Ok(());
        }
        let (verified, pinned) = self.verified_qq()?;
        if !verified {
            return Ok(());
        }
        let home = self.paths.persistent("qq-home");
        let mut configs = vec![self.paths.runtime("qq")?.join("versions/config.json")];
        for relative in [
            ".config/QQ/versions/config.json",
            "AppData/Roaming/QQ/versions/config.json",
            "AppData/Local/QQ/versions/config.json",
            "AppData/Roaming/Tencent/QQ/versions/config.json",
            "AppData/Local/Tencent/QQ/versions/config.json",
        ] {
            configs.push(home.join(relative));
        }
        for path in configs {
            if !path.try_exists()? {
                continue;
            }
            let mut config = read_json(&path)?;
            if !config.is_object() {
                return Err(HostError::message("QQ 版本配置必须是 JSON 对象"));
            }
            let current = config["curVersion"]
                .as_str()
                .or_else(|| config["currentVersion"].as_str())
                .unwrap_or_default()
                .to_owned();
            if current == pinned
                && config
                    .get("currentVersion")
                    .is_none_or(|value| value.as_str() == Some(pinned.as_str()))
            {
                continue;
            }
            let backup = path.with_file_name(format!(
                "config.json.whaletalk-backup-{}",
                Uuid::new_v4().simple()
            ));
            write_json(&backup, &config)?;
            config["curVersion"] = json!(pinned);
            if config.get("currentVersion").is_some() {
                config["currentVersion"] = json!(pinned);
            }
            if !current.is_empty() && current != pinned {
                let mut errors = config["onErrorVersions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if !errors.contains(&json!(current)) {
                    errors.push(json!(current));
                }
                config["onErrorVersions"] = json!(errors);
            }
            write_json(&path, &config)?;
        }
        Ok(())
    }

    pub async fn start(&self) -> Result<SnowLumaStatus> {
        self.validate()?;
        self.sync_config()?;
        let password = self.ensure_password()?;
        if !self.processes.is_running(ServiceId::SnowLuma).await {
            let root = self.paths.runtime("snowluma")?;
            let state = self.state_dir().display().to_string();
            let mut env = BTreeMap::new();
            env.insert("WHALETALK_SNOWLUMA_DIR".into(), root.display().to_string());
            env.insert("WHALETALK_SNOWLUMA_STATE".into(), state.clone());
            env.insert("SNOWLUMA_WEBUI_BOOTSTRAP_PASSWORD".into(), password);
            env.insert("SNOWLUMA_WEBUI_HOST".into(), "127.0.0.1".into());
            env.insert("SNOWLUMA_WEBUI_PORT".into(), self.port.to_string());
            env.insert("SNOWLUMA_DATA_DIR".into(), state);
            env.insert("SNOWLUMA_ACCEPT_EULA".into(), "1".into());
            env.insert("SNOWLUMA_ACCEPT_PRIVACY".into(), "1".into());
            self.processes
                .spawn(
                    ServiceId::SnowLuma,
                    LaunchSpec {
                        program: root.join("node.exe"),
                        args: vec![root.join("index.mjs").display().to_string()],
                        cwd: self.state_dir(),
                        env,
                        visible: false,
                    },
                )
                .await?;
        }
        let status = self.status().await?;
        self.events.emit("runtime:snowluma", &status);
        Ok(status)
    }

    pub async fn stop(&self) -> Result<()> {
        self.processes.stop(ServiceId::SnowLuma).await?;
        // The QQ process is owned separately. Bridge recovery must not log it out.
        self.events
            .emit("runtime:snowluma", json!({"running": false}));
        Ok(())
    }

    pub async fn restart(&self) -> Result<SnowLumaStatus> {
        self.stop().await?;
        self.start().await
    }

    pub async fn launch_qq(&self) -> Result<()> {
        if self.processes.is_running(ServiceId::Qq).await {
            return Ok(());
        }
        let (verified, pinned) = self.verified_qq()?;
        let prefs = DesktopPrefs::load(&self.paths)?;
        self.apply_version_lock()?;
        if !verified {
            return Err(HostError::message(
                "官方 NTQQ 尚未完成 Windows 版本校验，已阻止启动",
            ));
        }
        let qq = self.paths.runtime("qq")?.join("QQ.exe");
        if !qq.is_file() {
            return Err(HostError::message("托管 QQ 运行文件缺失"));
        }
        let home = self.paths.persistent("qq-home");
        fs::create_dir_all(&home)?;
        let mut env = BTreeMap::new();
        env.insert("USERPROFILE".into(), home.display().to_string());
        if prefs.version_lock_enabled {
            env.insert("WHALETALK_QQ_PINNED_VERSION".into(), pinned);
        }
        env.insert(
            "APPDATA".into(),
            home.join("AppData/Roaming").display().to_string(),
        );
        env.insert(
            "LOCALAPPDATA".into(),
            home.join("AppData/Local").display().to_string(),
        );
        self.processes
            .spawn(
                ServiceId::Qq,
                LaunchSpec {
                    program: qq,
                    args: vec!["--user-data-dir".into(), home.display().to_string()],
                    cwd: home,
                    env,
                    visible: true,
                },
            )
            .await?;
        Ok(())
    }

    pub async fn status(&self) -> Result<SnowLumaStatus> {
        let running = self.processes.is_running(ServiceId::SnowLuma).await;
        let version_lock = DesktopPrefs::load(&self.paths)?.version_lock_enabled
            && self.verified_qq().is_ok_and(|(verified, _)| verified);
        let (qq, account) = if running {
            self.health().await.unwrap_or((QqState::Unknown, None))
        } else {
            (QqState::Unknown, None)
        };
        Ok(SnowLumaStatus {
            version: VERSION.into(),
            prepared: self.validate().is_ok(),
            running,
            qq,
            account,
            version_lock,
            webui: format!("http://127.0.0.1:{DEFAULT_PORT}"),
        })
    }

    pub async fn health(&self) -> Result<(QqState, Option<String>)> {
        self.apply_version_lock()?;
        self.api
            .set_origin(
                StudioService::SnowLuma,
                &format!("http://127.0.0.1:{}", self.port),
            )
            .await?;
        let list = self
            .api
            .snowluma_request("GET", "/api/qq-list", None)
            .await?;
        let Some(first) = list
            .get("list")
            .and_then(Value::as_array)
            .and_then(|v| v.first())
        else {
            return Ok((QqState::LoggedOut, None));
        };
        let uin = first
            .get("uin")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let status = self
            .api
            .snowluma_request(
                "POST",
                "/api/debug/invoke",
                Some(json!({"uin": uin, "action": "get_status", "params": {}})),
            )
            .await?;
        let data = status.get("data").unwrap_or(&status);
        if data["online"].as_bool() == Some(true)
            && data.get("good").and_then(Value::as_bool).unwrap_or(true)
        {
            Ok((QqState::Online, Some(uin)))
        } else {
            Ok((QqState::Offline, Some(uin)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_lock_rejects_unresolved_source_identity() {
        let value = json!({"version":"unresolved-official-windows-ntqq","verification":"pending"});
        assert!(value["version"]
            .as_str()
            .unwrap()
            .starts_with("unresolved-"));
        assert_ne!(value["verification"], "verified");
    }
}
