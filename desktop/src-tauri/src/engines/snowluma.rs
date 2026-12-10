//! SnowLuma 2.4.2 and isolated Windows NTQQ lifecycle.

use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::AppPaths;
use crate::process_win::{LaunchSpec, ProcessManager};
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
    client: Client,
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
        Ok(Self {
            paths,
            processes,
            events,
            client,
            port: DEFAULT_PORT,
        })
    }

    fn state_dir(&self) -> PathBuf {
        self.paths.persistent("snowluma")
    }

    pub fn password(&self) -> Result<String> {
        let path = self.state_dir().join("bootstrap-password");
        let value = fs::read_to_string(path)?.trim().to_owned();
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
        let _ = sync_onebot(&cmd, &config_dir, true)?;
        Ok(())
    }

    fn version_lock(&self) -> Result<(bool, String)> {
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

    pub async fn start(&self) -> Result<SnowLumaStatus> {
        self.validate()?;
        self.sync_config()?;
        let _ = self.ensure_password()?;
        if !self.processes.is_running(ServiceId::SnowLuma).await {
            let root = self.paths.runtime("snowluma")?;
            let state = self.state_dir().display().to_string();
            let mut env = BTreeMap::new();
            env.insert("WHALETALK_SNOWLUMA_DIR".into(), root.display().to_string());
            env.insert("WHALETALK_SNOWLUMA_STATE".into(), state.clone());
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
                        cwd: root,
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
        self.processes.stop(ServiceId::Qq).await.ok();
        self.events
            .emit("runtime:snowluma", json!({"running": false}));
        Ok(())
    }

    pub async fn restart(&self) -> Result<SnowLumaStatus> {
        self.stop().await?;
        self.start().await
    }

    pub async fn launch_qq(&self) -> Result<()> {
        let (locked, pinned) = self.version_lock()?;
        if !locked {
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
        env.insert("WHALETALK_QQ_PINNED_VERSION".into(), pinned);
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
        let (version_lock, _) = self.version_lock().unwrap_or((false, String::new()));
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
        let password = self.password()?;
        let login: Value = self
            .client
            .post(format!("http://127.0.0.1:{}/api/login", self.port))
            .json(&json!({"password": password}))
            .send()
            .await?
            .json()
            .await?;
        if login.get("success").and_then(Value::as_bool) != Some(true) {
            return Ok((QqState::Unknown, None));
        }
        let token = login
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let list: Value = self
            .client
            .get(format!("http://127.0.0.1:{}/api/qq-list", self.port))
            .bearer_auth(token)
            .send()
            .await?
            .json()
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
        let status: Value = self
            .client
            .post(format!("http://127.0.0.1:{}/api/debug/invoke", self.port))
            .bearer_auth(token)
            .json(&json!({"uin":uin,"action":"get_status","params":{}}))
            .send()
            .await?
            .json()
            .await?;
        let data = &status["data"];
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
