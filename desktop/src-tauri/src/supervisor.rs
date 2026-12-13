//! Serialized lifecycle and bounded automatic process/channel recovery.
use crate::engines::astrbot::{AstrBotEngine, AstrBotStatus};
use crate::engines::snowluma::{SnowLumaEngine, SnowLumaStatus};
use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::AppPaths;
use crate::process_win::{ProcessManager, ProcessMetrics};
use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;
use whaletalk_core::policy::{
    HealthState, MaintenanceState, OneBotState, ProcessState, QqState, RestartDecision,
    RestartPolicy, ServiceId, ServiceStatus,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSnapshot {
    pub astrbot: AstrBotStatus,
    pub snowluma: SnowLumaStatus,
    pub services: Vec<ServiceStatus>,
    pub metrics: ProcessMetrics,
}

#[derive(Clone)]
pub struct Supervisor {
    paths: AppPaths,
    processes: ProcessManager,
    events: EventBus,
    astrbot: AstrBotEngine,
    snowluma: SnowLumaEngine,
    monitor: Arc<Mutex<Option<JoinHandle<()>>>>,
    lifecycle: Arc<Mutex<()>>,
    desired: Arc<AtomicU8>,
}

impl Supervisor {
    pub fn with_events(paths: AppPaths, events: EventBus) -> Result<Self> {
        let processes = ProcessManager::new(paths.clone(), events.clone());
        let astrbot = AstrBotEngine::new(paths.clone(), processes.clone(), events.clone());
        let snowluma = SnowLumaEngine::new(paths.clone(), processes.clone(), events.clone())?;
        Ok(Self {
            paths,
            processes,
            events,
            astrbot,
            snowluma,
            monitor: Arc::new(Mutex::new(None)),
            lifecycle: Arc::new(Mutex::new(())),
            desired: Arc::new(AtomicU8::new(0)),
        })
    }

    pub async fn config_guard(&self) -> OwnedMutexGuard<()> {
        self.lifecycle.clone().lock_owned().await
    }

    pub async fn stopped_guard(&self) -> Result<OwnedMutexGuard<()>> {
        let guard = self.config_guard().await;
        if self.desired.load(Ordering::SeqCst) != 0 {
            return Err(HostError::NotReady(
                "请先停止全部服务，再操作备份或本机凭据".into(),
            ));
        }
        for service in [ServiceId::AstrBot, ServiceId::SnowLuma, ServiceId::Qq] {
            if self.processes.is_running(service).await {
                return Err(HostError::NotReady(
                    "请先停止全部服务，再操作备份或本机凭据".into(),
                ));
            }
        }
        Ok(guard)
    }

    pub fn astrbot(&self) -> AstrBotEngine {
        self.astrbot.clone()
    }
    pub fn snowluma(&self) -> SnowLumaEngine {
        self.snowluma.clone()
    }

    async fn prepare_inner(&self, qq: bool) -> Result<()> {
        let paths = self.paths.clone();
        let engine = !self.processes.is_running(ServiceId::AstrBot).await;
        tokio::task::spawn_blocking(move || paths.prepare_selected(engine, qq)).await??;
        if engine {
            crate::config_journal::backup_upgrade(&self.paths)?;
            crate::config_journal::recover_stopped(&self.paths)?;
            self.astrbot.prepare().await?;
        }
        if qq {
            self.snowluma.prepare().await?;
        }
        Ok(())
    }

    fn qq_configured(&self) -> Result<bool> {
        let doc = crate::config_journal::disk(&self.paths)?;
        let owner = doc["admins_id"][0].as_str().unwrap_or_default();
        Ok((5..=20).contains(&owner.len())
            && !owner.starts_with('0')
            && owner.bytes().all(|b| b.is_ascii_digit())
            && whaletalk_core::config_sync::extract_onebot_bridge(&doc)?.is_some_and(|b| b.enabled))
    }

    pub async fn prepare(&self) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        if self.desired.load(Ordering::SeqCst) == 0 {
            self.prepare_inner(false).await?;
        }
        self.snapshot().await
    }

    pub async fn start_all(&self) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        if !self.processes.is_running(ServiceId::AstrBot).await {
            self.prepare_inner(false).await?;
            self.astrbot.start().await?;
        }
        self.astrbot.wait_ready().await?;
        self.desired.fetch_or(1, Ordering::SeqCst);
        self.ensure_monitor().await;
        if self.qq_configured()? {
            // Never tear down a ready local chat engine after an optional component fails.
            if !self.processes.is_running(ServiceId::SnowLuma).await {
                self.prepare_inner(true).await?;
                self.snowluma.start().await?;
            }
            self.desired.fetch_or(2, Ordering::SeqCst);
            self.snowluma.launch_qq().await?;
            self.desired.fetch_or(4, Ordering::SeqCst);
        }
        let snapshot = self.snapshot().await?;
        self.events.runtime_state(&snapshot);
        Ok(snapshot)
    }

    pub async fn stop_all(&self) -> Result<()> {
        self.desired.store(0, Ordering::SeqCst);
        if let Some(handle) = self.monitor.lock().await.take() {
            handle.abort();
            let _ = handle.await;
        }
        let _guard = self.lifecycle.lock().await;
        self.desired.store(0, Ordering::SeqCst);
        self.processes.stop_all().await?;
        self.astrbot.clear_observation().await;
        self.events.runtime_state(self.snapshot().await?);
        Ok(())
    }

    pub async fn restart(&self, service: ServiceId) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        self.restart_inner(service).await?;
        self.desired.fetch_or(bit(service), Ordering::SeqCst);
        self.ensure_monitor().await;
        self.snapshot().await
    }

    async fn restart_inner(&self, service: ServiceId) -> Result<()> {
        if service != ServiceId::AstrBot && !self.qq_configured()? {
            return Err(HostError::message(
                "请先在云端模型中绑定主人 QQ 并启用消息通道",
            ));
        }
        match service {
            ServiceId::AstrBot => {
                self.astrbot.stop().await?;
                self.prepare_inner(false).await?;
                self.astrbot.start().await?;
                self.astrbot.wait_ready().await?;
            }
            ServiceId::SnowLuma => {
                if !self.snowluma.status().await?.prepared {
                    self.prepare_inner(true).await?;
                }
                self.snowluma.restart().await?;
            }
            ServiceId::Qq => {
                self.processes.stop(ServiceId::Qq).await?;
                self.snowluma.launch_qq().await?;
            }
        }
        Ok(())
    }

    pub async fn service_status(&self, service: ServiceId) -> Result<serde_json::Value> {
        match service {
            ServiceId::AstrBot => Ok(serde_json::to_value(self.astrbot.status().await?)?),
            ServiceId::SnowLuma => Ok(serde_json::to_value(self.snowluma.status().await?)?),
            ServiceId::Qq => {
                Ok(serde_json::json!({"running":self.processes.is_running(service).await}))
            }
        }
    }

    pub async fn snapshot(&self) -> Result<RuntimeSnapshot> {
        let astrbot = self.astrbot.status().await?;
        let snowluma = self.snowluma.status().await?;
        let desired = self.desired.load(Ordering::SeqCst);
        let channel = if astrbot.ready && snowluma.running {
            self.channel(&astrbot, &snowluma).unwrap_or_default()
        } else {
            OneBotState::Unknown
        };
        let mut services = vec![
            service_status(
                ServiceId::AstrBot,
                desired & 1 != 0,
                astrbot.running,
                astrbot.ready,
                QqState::Unknown,
            ),
            service_status(
                ServiceId::SnowLuma,
                desired & 2 != 0,
                snowluma.running,
                snowluma.qq == QqState::Online,
                snowluma.qq,
            ),
            service_status(
                ServiceId::Qq,
                desired & 4 != 0,
                self.processes.is_running(ServiceId::Qq).await,
                snowluma.qq == QqState::Online,
                snowluma.qq,
            ),
        ];
        services[1].one_bot = channel;
        Ok(RuntimeSnapshot {
            astrbot,
            snowluma,
            services,
            metrics: self.processes.metrics().await,
        })
    }

    fn channel(&self, astrbot: &AstrBotStatus, snow: &SnowLumaStatus) -> Result<OneBotState> {
        let Some(observation) = &astrbot.observation else {
            return Ok(OneBotState::Unknown);
        };
        let payload = crate::paths::read_bounded(
            &self.paths.manager().join("onebot-observation.json"),
            65536,
        )?;
        let snapshot: serde_json::Value = serde_json::from_slice(&payload)?;
        let doc = crate::config_journal::disk(&self.paths)?;
        Ok(channel_state(
            &snapshot,
            &doc,
            &observation.nonce,
            snow.account.as_deref(),
            epoch_ms(),
        ))
    }

    async fn ensure_monitor(&self) {
        let mut guard = self.monitor.lock().await;
        if guard.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        let this = self.clone();
        *guard = Some(tokio::spawn(async move {
            let mut policies: [RestartPolicy; 3] =
                std::array::from_fn(|_| RestartPolicy::default());
            let mut due = [None; 3];
            let mut stable = [0u32; 3];
            let mut channel_failures = 0u32;
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(5));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            while this.desired.load(Ordering::SeqCst) != 0 {
                timer.tick().await;
                let Ok(snapshot) = this.snapshot().await else {
                    continue;
                };
                this.events.runtime_state(&snapshot);
                let channel = snapshot.services[1].one_bot;
                let online = snapshot.snowluma.qq == QqState::Online;
                let waiting = matches!(
                    snapshot.snowluma.qq,
                    QqState::LoggedOut | QqState::VerificationRequired
                );
                channel_failures =
                    if online && snapshot.astrbot.ready && channel == OneBotState::Disconnected {
                        channel_failures.saturating_add(1)
                    } else {
                        0
                    };
                let needs_repair = [
                    !snapshot.astrbot.running,
                    !snapshot.snowluma.running || channel_failures >= 6,
                    snapshot.snowluma.running
                        && !waiting
                        && snapshot.services[2].process == ProcessState::Stopped,
                ];
                let healthy = [
                    snapshot.astrbot.ready,
                    online && channel == OneBotState::Connected,
                    online && snapshot.services[2].process == ProcessState::Running,
                ];
                for (index, service) in [ServiceId::AstrBot, ServiceId::SnowLuma, ServiceId::Qq]
                    .into_iter()
                    .enumerate()
                {
                    let now = epoch_ms();
                    stable[index] = if healthy[index] {
                        stable[index].saturating_add(1)
                    } else {
                        0
                    };
                    if stable[index] >= 6 {
                        policies[index].reset();
                    }
                    if !needs_repair[index]
                        || this.desired.load(Ordering::SeqCst) & bit(service) == 0
                    {
                        due[index] = None;
                        continue;
                    }
                    if due[index].is_none() {
                        if policies[index].attempt_count() >= 3 {
                            continue;
                        }
                        if let RestartDecision::Retry { delay_millis } =
                            policies[index].on_unexpected_exit(now, true, MaintenanceState::Idle)
                        {
                            due[index] = Some(now + delay_millis);
                        }
                    }
                    if due[index].is_some_and(|at| now >= at) {
                        due[index] = None;
                        let _guard = this.lifecycle.lock().await;
                        if this.desired.load(Ordering::SeqCst) & bit(service) == 0 {
                            continue;
                        }
                        let outcome = this.restart_inner(service).await;
                        this.events.emit("runtime:recovery",serde_json::json!({"service":crate::process_win::service_key(service),"success":outcome.is_ok(),"attempt":policies[index].attempt_count()}));
                        if index == 1 {
                            channel_failures = 0;
                        }
                    }
                }
            }
        }));
    }

    pub async fn health_once(&self) -> Result<RuntimeSnapshot> {
        self.snapshot().await
    }
}

fn bit(id: ServiceId) -> u8 {
    match id {
        ServiceId::AstrBot => 1,
        ServiceId::SnowLuma => 2,
        ServiceId::Qq => 4,
    }
}

fn channel_state(
    snapshot: &serde_json::Value,
    doc: &serde_json::Value,
    nonce: &str,
    account: Option<&str>,
    now: u64,
) -> OneBotState {
    let Some(account) = account.filter(|v| !v.is_empty()) else {
        return OneBotState::Unknown;
    };
    if snapshot["schema"] != 1
        || snapshot["nonce"] != nonce
        || !snapshot["updatedMs"]
            .as_u64()
            .is_some_and(|t| t <= now && now - t <= 12000)
    {
        return OneBotState::Unknown;
    }
    let Some(config) = doc["platform"].as_array().and_then(|list| {
        list.iter().find(|p| {
            p["type"] == "aiocqhttp"
                && p["enable"] == true
                && matches!(p["id"].as_str(), Some("qq" | "napcat"))
        })
    }) else {
        return OneBotState::Unconfigured;
    };
    let hash =
        |value: &str| whaletalk_core::files::sha256_bytes(format!("{nonce}:{value}").as_bytes());
    let fingerprint = hash(&format!(
        "{}\0{}\0{}\0{}",
        config["id"].as_str().unwrap_or_default(),
        config["ws_reverse_host"].as_str().unwrap_or_default(),
        config["ws_reverse_port"].as_u64().unwrap_or(6199),
        config["ws_reverse_token"].as_str().unwrap_or_default()
    ));
    let Some(entry) = snapshot["adapters"].as_array().and_then(|items| {
        items
            .iter()
            .find(|item| item["supported"] == true && item["fingerprint"] == fingerprint)
    }) else {
        return OneBotState::Unknown;
    };
    let Some(accounts) = entry["universal"].as_array() else {
        return OneBotState::Unknown;
    };
    let identity = hash(account);
    if accounts.iter().any(|v| v == &identity) {
        OneBotState::Connected
    } else if accounts.is_empty() && entry["partial"] == false {
        OneBotState::Disconnected
    } else {
        OneBotState::Unknown
    }
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn service_status(
    id: ServiceId,
    desired: bool,
    running: bool,
    ready: bool,
    qq: QqState,
) -> ServiceStatus {
    let mut status = ServiceStatus::new(id);
    status.desired_running = desired;
    status.process = if running {
        ProcessState::Running
    } else {
        ProcessState::Stopped
    };
    status.health = if ready {
        HealthState::Available
    } else if running {
        HealthState::Waiting
    } else {
        HealthState::Unknown
    };
    status.qq = qq;
    status.checked_at_millis = Some(epoch_ms());
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_needs_current_launch_account_and_fresh_adapter() {
        use serde_json::json;
        let doc = json!({"platform":[{"id":"qq","enable":true,"type":"aiocqhttp","ws_reverse_host":"127.0.0.1","ws_reverse_port":6199}]});
        let hash = |v: &str| whaletalk_core::files::sha256_bytes(format!("launch:{v}").as_bytes());
        let snapshot = json!({"schema":1,"nonce":"launch","updatedMs":100,"adapters":[{"supported":true,"partial":false,
           "fingerprint":hash("qq\u{0}127.0.0.1\u{0}6199\u{0}"),"universal":[hash("12345")]}]});
        let state = |nonce, account, now| channel_state(&snapshot, &doc, nonce, Some(account), now);
        assert_eq!(state("launch", "12345", 101), OneBotState::Connected);
        for result in [
            state("other", "12345", 101),
            state("launch", "12346", 101),
            state("launch", "12345", 12101),
        ] {
            assert_eq!(result, OneBotState::Unknown);
        }
    }
    #[tokio::test]
    async fn shared_supervisor_reports_stopped_services_and_stops_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(dir.path().into());
        paths.initialize().unwrap();
        let supervisor = Supervisor::with_events(paths, EventBus::default()).unwrap();
        let snapshot = supervisor.clone().snapshot().await.unwrap();
        assert_eq!(snapshot.services.len(), 3);
        assert!(snapshot
            .services
            .iter()
            .all(|s| !s.desired_running && s.process == ProcessState::Stopped));
        supervisor.stop_all().await.unwrap();
    }

    #[tokio::test]
    async fn stopped_guard_blocks_pending_recovery_and_holds_lifecycle_lock() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let supervisor = Supervisor::with_events(paths, EventBus::default()).unwrap();
        supervisor.desired.store(1, Ordering::SeqCst);
        assert!(supervisor.stopped_guard().await.is_err());
        supervisor.desired.store(0, Ordering::SeqCst);
        let guard = supervisor.stopped_guard().await.unwrap();
        assert!(supervisor.lifecycle.try_lock().is_err());
        drop(guard);
        assert!(supervisor.lifecycle.try_lock().is_ok());
    }
}
