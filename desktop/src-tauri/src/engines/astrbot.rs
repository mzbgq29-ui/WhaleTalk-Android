//! AstrBot 4.29.3 engine preparation and lifecycle.
//!
//! The engine never trusts a directory merely because it exists: the generated
//! runtime manifest and the startup observation nonce are checked before a
//! process is considered ready.

use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::AppPaths;
use crate::process_win::{LaunchSpec, ProcessManager};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;
use whaletalk_core::config_sync::{preview_onebot_sync, ConfigSyncPlan};
use whaletalk_core::files::atomic_write;

const VERSION: &str = "4.29.3";
const STARTUP_FILE: &str = "astrbot-startup.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AstrBotObservation {
    pub schema: u32,
    pub nonce: String,
    pub migration: String,
    pub version: String,
    pub log_policy: String,
    pub restart_policy: String,
    pub runtime_patches: BTreeMap<String, String>,
    pub launch_id: String,
}

impl AstrBotObservation {
    pub fn ready_for(&self, nonce: &str) -> bool {
        self.schema == 1
            && self.nonce == nonce
            && self.version == VERSION
            && self.migration == "passed"
            && self.log_policy != "unsupported"
            && self.restart_policy == "managed"
            && !self.runtime_patches.is_empty()
            && self
                .runtime_patches
                .values()
                .all(|v| v != "unsupported" && v != "pending")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AstrBotStatus {
    pub version: String,
    pub prepared: bool,
    pub running: bool,
    pub ready: bool,
    pub observation: Option<AstrBotObservation>,
    pub config_path: String,
}

impl AstrBotStatus {
    pub fn default_version() -> &'static str {
        VERSION
    }
}

#[derive(Clone)]
pub struct AstrBotEngine {
    paths: AppPaths,
    processes: ProcessManager,
    events: EventBus,
    nonce: Arc<tokio::sync::Mutex<Option<String>>>,
}

impl AstrBotEngine {
    pub fn new(paths: AppPaths, processes: ProcessManager, events: EventBus) -> Self {
        Self {
            paths,
            processes,
            events,
            nonce: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.paths
            .persistent("astrbot")
            .join("data/cmd_config.json")
    }

    pub fn validate(&self) -> Result<()> {
        let python = self.paths.runtime("python")?.join("python.exe");
        let astrbot = self.paths.runtime("astrbot")?;
        let main = astrbot.join("main.py");
        let bootstrap = astrbot.join("runtime_bootstrap.py");
        if !python.is_file() || !main.is_file() || !bootstrap.is_file() {
            return Err(HostError::message(
                "AstrBot 运行层缺少 Python、main.py 或 bootstrap",
            ));
        }
        let manifest = self.runtime_manifest()?;
        if manifest.get("runtimeReady").and_then(Value::as_bool) != Some(true) {
            return Err(HostError::message(
                "Windows 运行层尚未完成校验，不能启动 AstrBot",
            ));
        }
        let version = manifest
            .get("astrbotVersion")
            .and_then(Value::as_str)
            .unwrap_or(VERSION);
        if version != VERSION {
            return Err(HostError::message(
                "AstrBot 版本与 WhaleTalk 4.29.3 锁定版本不一致",
            ));
        }
        for relative in [
            "shared/bundled-plugins.zip",
            "shared/workbench/main.py",
            "manager/launch_astrbot_win.py",
        ] {
            if !self.paths.resources.join(relative).is_file() {
                return Err(HostError::message(format!(
                    "运行层共享资源缺失：{relative}"
                )));
            }
        }
        Ok(())
    }

    pub fn runtime_manifest(&self) -> Result<Value> {
        let path = self.paths.resources.join("manifest.json");
        let bytes = fs::read(path)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn prepare(&self) -> Result<AstrBotStatus> {
        self.paths.initialize()?;
        self.validate()?;
        let config = self.config_path();
        if !config.exists() {
            atomic_write(&config, br#"{"platform":[{"id":"qq","type":"aiocqhttp","enable":true,"host":"127.0.0.1","ws_reverse_port":6199}],"dashboard":{"host":"127.0.0.1","port":6185}}"#)?;
        }
        let status = self.status().await?;
        self.events.emit("runtime:astrbot", &status);
        Ok(status)
    }

    pub async fn start(&self) -> Result<AstrBotStatus> {
        self.validate()?;
        if self
            .processes
            .is_running(whaletalk_core::policy::ServiceId::AstrBot)
            .await
        {
            return self.status().await;
        }
        let nonce = Uuid::new_v4().to_string();
        let _ = fs::remove_file(self.paths.manager().join(STARTUP_FILE));
        let bridge = self.paths.resources.join("manager/launch_astrbot_win.py");
        let python = self.paths.runtime("python")?.join("python.exe");
        let cwd = self.paths.runtime("astrbot")?;
        let mut env = BTreeMap::new();
        env.insert("WHALETALK_ASTRBOT_DIR".into(), cwd.display().to_string());
        env.insert(
            "WHALETALK_MANAGER_DIR".into(),
            self.paths.manager().display().to_string(),
        );
        env.insert(
            "WHALETALK_PATCHES_DIR".into(),
            self.paths
                .resources
                .join("manager/patches")
                .display()
                .to_string(),
        );
        env.insert("ASTRBOT_MANAGER_OBSERVATION_NONCE".into(), nonce.clone());
        env.insert(
            "ASTRBOT_ROOT".into(),
            self.paths.persistent("astrbot").display().to_string(),
        );
        env.insert("PYTHONUNBUFFERED".into(), "1".into());
        env.insert("ASTRBOT_MANAGER_OWNED_SERVICE".into(), "1".into());
        let spec = LaunchSpec {
            program: python,
            args: vec![bridge.display().to_string()],
            cwd,
            env,
            visible: false,
        };
        self.processes
            .spawn(whaletalk_core::policy::ServiceId::AstrBot, spec)
            .await?;
        *self.nonce.lock().await = Some(nonce);
        let status = self.status().await?;
        self.events.emit("runtime:astrbot", &status);
        Ok(status)
    }

    pub async fn stop(&self) -> Result<()> {
        self.processes
            .stop(whaletalk_core::policy::ServiceId::AstrBot)
            .await?;
        *self.nonce.lock().await = None;
        self.events
            .emit("runtime:astrbot", json!({"running": false}));
        Ok(())
    }

    pub async fn restart(&self) -> Result<AstrBotStatus> {
        self.stop().await?;
        self.start().await
    }

    pub async fn status(&self) -> Result<AstrBotStatus> {
        let running = self
            .processes
            .is_running(whaletalk_core::policy::ServiceId::AstrBot)
            .await;
        let observation = self.read_observation()?;
        let nonce = self.nonce.lock().await;
        let ready = running
            && nonce
                .as_ref()
                .zip(observation.as_ref())
                .is_some_and(|(n, o)| o.ready_for(n));
        let prepared = self.validate().is_ok();
        Ok(AstrBotStatus {
            version: VERSION.into(),
            prepared,
            running,
            ready,
            observation,
            config_path: self.config_path().display().to_string(),
        })
    }

    pub async fn clear_observation(&self) {
        *self.nonce.lock().await = None;
    }

    pub async fn wait_ready(&self) -> Result<()> {
        tokio::time::timeout(std::time::Duration::from_secs(90), async {
            loop {
                let status = self.status().await?;
                if status.ready {
                    return Ok(());
                }
                if !status.running {
                    return Err(HostError::NotReady(
                        "AstrBot exited before readiness".into(),
                    ));
                }
                if status
                    .observation
                    .as_ref()
                    .is_some_and(|o| o.migration == "failed")
                {
                    return Err(HostError::NotReady("AstrBot migration failed".into()));
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        })
        .await
        .map_err(|_| HostError::Timeout("AstrBot startup observation".into()))?
    }

    pub fn read_observation(&self) -> Result<Option<AstrBotObservation>> {
        let path = self.paths.manager().join(STARTUP_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let value: AstrBotObservation = serde_json::from_slice(&fs::read(path)?)?;
        Ok(Some(value))
    }

    pub fn config_preview(&self, config: &Value, snowluma_dir: &Path) -> Result<ConfigSyncPlan> {
        Ok(preview_onebot_sync(config, snowluma_dir, true)?)
    }

    pub fn apply_config(&self, config: &Value) -> Result<()> {
        atomic_write(
            &self.config_path(),
            serde_json::to_string_pretty(config)?.as_bytes(),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observation_requires_exact_nonce_and_successful_migration() {
        let observation = AstrBotObservation {
            schema: 1,
            nonce: "n".into(),
            migration: "passed".into(),
            version: VERSION.into(),
            log_policy: "bounded".into(),
            restart_policy: "managed".into(),
            runtime_patches: BTreeMap::from([("patch".into(), "installed".into())]),
            launch_id: "l".into(),
        };
        assert!(observation.ready_for("n"));
        assert!(!observation.ready_for("other"));
    }
}
