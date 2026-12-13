//! AstrBot 4.29.3 engine preparation and lifecycle.
//!
//! The engine never trusts a directory merely because it exists: the generated
//! runtime manifest and the startup observation nonce are checked before a
//! process is considered ready.

use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::{validate_absolute, AppPaths};
use crate::prefs::{read_json, write_json, DesktopPrefs};
use crate::process_win::{LaunchSpec, ProcessManager};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;
use whaletalk_core::config_sync::{preview_onebot_sync, ConfigSyncPlan};
use whaletalk_core::files::{atomic_write, ensure_real_directory, StagingDirectory};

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
            "manager/patches/whaletalk_chat.py",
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
            write_json(
                &config,
                &json!({
                    "platform": [], "admins_id": [],
                    "dashboard": {"host": "127.0.0.1", "port": 6185}
                }),
            )?;
        }
        self.seed_plugins()?;
        crate::credentials::manage(&self.paths, "initialize").await?;
        DesktopPrefs::load(&self.paths)?.sync_files(&self.paths)?;
        self.sync_workbench_owner()?;
        let status = self.status().await?;
        self.events.emit("runtime:astrbot", &status);
        Ok(status)
    }

    pub(crate) fn sync_workbench_owner(&self) -> Result<()> {
        let config = read_json(&self.config_path())?;
        let owner = config["admins_id"]
            .as_array()
            .and_then(|values| values.first());
        if let Some(owner) = owner {
            let path = self.paths.persistent("manager").join("bigfish-setup.json");
            let mut setup = if path.try_exists()? {
                read_json(&path)?
            } else {
                json!({})
            };
            if !setup.is_object() {
                return Err(HostError::message("workbench 主人设置格式无效"));
            }
            let owner = owner
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| owner.to_string());
            setup["owner"] = json!(owner);
            write_json(&path, &setup)?;
        }
        Ok(())
    }

    fn seed_plugins(&self) -> Result<()> {
        let source = self
            .paths
            .resources
            .join("runtime/astrbot-data-seed/plugins");
        if !source.is_dir() {
            return Ok(());
        }
        let target = self.paths.persistent("astrbot").join("data/plugins");
        ensure_real_directory(&target)?;
        for plugin in [
            "astrbot_plugin_android_observer",
            "astrbot_plugin_memory_companion",
            "astrbot_plugin_group_chat_plus",
            "astrbot_plugin_whaletalk_workbench",
        ] {
            let destination = target.join(plugin);
            validate_absolute(&destination)?;
            if destination.try_exists()? {
                if plugin == "astrbot_plugin_android_observer"
                    && !upgrade_observer(&self.paths, &source.join(plugin), &destination)?
                {
                    self.events.emit(
                        "runtime:log",
                        json!({"service":"ASTRBOT", "stream":"stderr",
                        "text":"连接观察插件已经修改，保留现有文件。消息通道状态可能未知。"}),
                    );
                }
                continue;
            }
            if !source.join(plugin).is_dir() {
                continue;
            }
            let stage = StagingDirectory::new_for(&destination)?;
            copy_plugin(&source.join(plugin), stage.path())?;
            if plugin == "astrbot_plugin_whaletalk_workbench" {
                adapt_workbench(stage.path(), &self.paths)?;
            }
            if destination.try_exists()? {
                return Err(HostError::message("插件目录在安装期间发生变化"));
            }
            stage.commit(&destination)?;
        }
        Ok(())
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
        let prefs = DesktopPrefs::load(&self.paths)?;
        Ok(preview_onebot_sync(
            config,
            snowluma_dir,
            prefs.status_command_enabled,
        )?)
    }

    pub fn apply_config(&self, config: &Value) -> Result<()> {
        atomic_write(
            &self.config_path(),
            serde_json::to_string_pretty(config)?.as_bytes(),
        )?;
        Ok(())
    }
}

// Only main.py changed between the 1.9.10 and 2.0 bundled observer. Keep all other files in place.
fn upgrade_observer(paths: &AppPaths, source: &Path, destination: &Path) -> Result<bool> {
    const PREVIOUS: &str = "40fff4a2a537ef799c68217f8d6955426ea9c8282e76987cfae47ca5cc3f23c4";
    const META: &str = "f8717b23433eeab3d5119543ba21fc94334172ae10f7b3bf43c5f027c2a6a30d";
    use whaletalk_core::files::{sha256_bytes, sha256_file};
    let entry = destination.join("main.py");
    let meta = destination.join("metadata.yaml");
    validate_absolute(&entry)?;
    validate_absolute(&meta)?;
    if !entry.is_file() || !meta.is_file() || sha256_file(&meta)? != META {
        return Ok(false);
    }
    let actual = sha256_file(&entry)?;
    let next = crate::paths::read_bounded(&source.join("main.py"), 256 * 1024)?;
    let wanted = sha256_bytes(&next);
    if actual == wanted {
        return Ok(true);
    }
    if actual != PREVIOUS {
        return Ok(false);
    }
    paths.require_space(next.len() as u64 + fs::metadata(&entry)?.len())?;
    let backup = paths.manager().join("upgrade-2.0-observer.py.bak");
    validate_absolute(&backup)?;
    if !backup.try_exists()? {
        atomic_write(&backup, &crate::paths::read_bounded(&entry, 256 * 1024)?)?;
    }
    if sha256_file(&backup)? != PREVIOUS || sha256_file(&entry)? != PREVIOUS {
        return Ok(false);
    }
    atomic_write(&entry, &next)?;
    if sha256_file(&entry)? != wanted {
        atomic_write(&entry, &crate::paths::read_bounded(&backup, 256 * 1024)?)?;
        return Err(HostError::message("连接观察插件更新校验失败，已恢复旧版"));
    }
    Ok(true)
}

fn copy_plugin(source: &Path, target: &Path) -> Result<()> {
    validate_absolute(source)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source = entry.path();
        validate_absolute(&source)?;
        let target = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            ensure_real_directory(&target)?;
            copy_plugin(&source, &target)?;
        } else {
            atomic_write(
                &target,
                &crate::paths::read_bounded(&source, 16 * 1024 * 1024)?,
            )?;
        }
    }
    Ok(())
}

fn adapt_workbench(directory: &Path, paths: &AppPaths) -> Result<()> {
    let path = directory.join("main.py");
    let source = String::from_utf8(crate::paths::read_bounded(&path, 1024 * 1024)?)
        .map_err(|_| HostError::message("workbench 源码编码无效"))?;
    let manager = paths.persistent("manager");
    let data = paths
        .persistent("astrbot")
        .join("data/plugin_data/astrbot_plugin_whaletalk_workbench");
    ensure_real_directory(&manager)?;
    ensure_real_directory(&data)?;
    let config_path = paths.persistent("astrbot").join("data/cmd_config.json");
    let source = source
        .replace(
            "MANAGER = Path(\"/persistent/manager\")",
            &format!("MANAGER = Path({})", json!(manager.display().to_string())),
        )
        .replace(
            "CONFIG = Path(\"/persistent/astrbot/data/cmd_config.json\")",
            &format!(
                "CONFIG = Path({})",
                json!(config_path.display().to_string())
            ),
        )
        .replace(
            "Tasks(MANAGER / \"workbench\")",
            &format!("Tasks(Path({}))", json!(data.display().to_string())),
        );
    atomic_write(&path, source.as_bytes())?;
    // Windows does not support opening directories for POSIX fsync. File fsync and
    // atomic replacement are retained in the deployed copy of the shared plugin.
    for name in ["letters.py", "tasks.py"] {
        let path = directory.join(name);
        let source = String::from_utf8(crate::paths::read_bounded(&path, 1024 * 1024)?)
            .map_err(|_| HostError::message("workbench 源码编码无效"))?;
        let source = source
            .replace(
                "os.open(path, os.O_RDONLY | os.O_DIRECTORY)",
                "None if os.name == \"nt\" else os.open(path, os.O_RDONLY | os.O_DIRECTORY)",
            )
            .replace(
                "os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)",
                "None if os.name == \"nt\" else os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)",
            )
            .replace("os.fsync(fd)", "if fd is not None: os.fsync(fd)")
            .replace("os.close(fd)", "if fd is not None: os.close(fd)");
        atomic_write(&path, source.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_modified_observer_in_both_windows_layouts() {
        for portable in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path();
            if portable {
                fs::write(dir.join("portable.flag"), []).unwrap();
            }
            let paths = AppPaths::resolve(
                &dir.join("WhaleTalk.exe"),
                dir.to_owned(),
                Some(dir.join("local")),
            )
            .unwrap();
            paths.initialize().unwrap();
            let target = paths
                .persistent("astrbot")
                .join("data/plugins/astrbot_plugin_android_observer");
            ensure_real_directory(&target).unwrap();
            fs::write(target.join("main.py"), b"user changes").unwrap();
            fs::write(
                target.join("metadata.yaml"),
                include_bytes!("../../../../app/src/main/assets/observer/metadata.yaml"),
            )
            .unwrap();
            fs::write(dir.join("main.py"), b"bundled").unwrap();
            assert!(!upgrade_observer(&paths, dir, &target).unwrap());
            assert_eq!(fs::read(target.join("main.py")).unwrap(), b"user changes");
            // The cloud checkout supplies the fixture directly from the 1.9.10 commit.
            if let Some(previous) = std::env::var_os("WHALETALK_OBSERVER_1910") {
                fs::copy(previous, target.join("main.py")).unwrap();
                for _ in 0..2 {
                    assert!(upgrade_observer(&paths, dir, &target).unwrap());
                }
                assert_eq!(fs::read(target.join("main.py")).unwrap(), b"bundled");
                assert!(paths
                    .manager()
                    .join("upgrade-2.0-observer.py.bak")
                    .is_file());
            }
        }
    }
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
