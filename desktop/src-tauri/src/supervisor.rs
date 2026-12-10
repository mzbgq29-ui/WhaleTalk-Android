//! Serialized lifecycle and bounded automatic process/channel recovery.
use crate::engines::astrbot::{AstrBotEngine, AstrBotStatus};
use crate::engines::snowluma::{SnowLumaEngine, SnowLumaStatus};
use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::AppPaths;
use crate::process_win::{ProcessManager, ProcessMetrics};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;
use whaletalk_core::policy::{
    HealthState, MaintenanceState, ProcessState, QqState, RestartDecision, RestartPolicy,
    ServiceId, ServiceStatus,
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
    desired: Arc<AtomicBool>,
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
            desired: Arc::new(AtomicBool::new(false)),
        })
    }

    pub async fn config_guard(&self) -> OwnedMutexGuard<()> {
        self.lifecycle.clone().lock_owned().await
    }

    pub async fn stopped_guard(&self) -> Result<OwnedMutexGuard<()>> {
        let guard = self.config_guard().await;
        if self.desired.load(Ordering::SeqCst) {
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

    async fn prepare_inner(&self) -> Result<()> {
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || paths.prepare_runtime()).await??;
        self.astrbot.prepare().await?;
        self.snowluma.prepare().await?;
        Ok(())
    }

    pub async fn prepare(&self) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        if !self.desired.load(Ordering::SeqCst) {
            self.prepare_inner().await?;
        }
        self.snapshot().await
    }

    pub async fn start_all(&self) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        if self.desired.load(Ordering::SeqCst) {
            return self.snapshot().await;
        }
        self.prepare_inner().await?;
        let start = async {
            self.astrbot.start().await?;
            self.astrbot.wait_ready().await?;
            self.snowluma.start().await?;
            self.snowluma.launch_qq().await?;
            Ok::<(), crate::error::HostError>(())
        }
        .await;
        if let Err(error) = start {
            self.processes.stop_all().await?;
            return Err(error);
        }
        self.desired.store(true, Ordering::SeqCst);
        self.ensure_monitor().await;
        let snapshot = self.snapshot().await?;
        self.events.runtime_state(&snapshot);
        Ok(snapshot)
    }

    pub async fn stop_all(&self) -> Result<()> {
        self.desired.store(false, Ordering::SeqCst);
        if let Some(handle) = self.monitor.lock().await.take() {
            handle.abort();
            let _ = handle.await;
        }
        let _guard = self.lifecycle.lock().await;
        self.processes.stop_all().await?;
        self.astrbot.clear_observation().await;
        self.events.runtime_state(self.snapshot().await?);
        Ok(())
    }

    pub async fn restart(&self, service: ServiceId) -> Result<RuntimeSnapshot> {
        let _guard = self.lifecycle.lock().await;
        match service {
            ServiceId::AstrBot => {
                self.astrbot.restart().await?;
                self.astrbot.wait_ready().await?;
            }
            ServiceId::SnowLuma => {
                self.snowluma.restart().await?;
                self.snowluma.launch_qq().await?;
            }
            ServiceId::Qq => {
                self.processes.stop(ServiceId::Qq).await?;
                self.snowluma.launch_qq().await?;
            }
        }
        self.snapshot().await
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
        let services = vec![
            service_status(
                ServiceId::AstrBot,
                desired,
                astrbot.running,
                astrbot.ready,
                QqState::Unknown,
            ),
            service_status(
                ServiceId::SnowLuma,
                desired,
                snowluma.running,
                snowluma.qq == QqState::Online,
                snowluma.qq,
            ),
            service_status(
                ServiceId::Qq,
                desired,
                self.processes.is_running(ServiceId::Qq).await,
                snowluma.qq == QqState::Online,
                snowluma.qq,
            ),
        ];
        Ok(RuntimeSnapshot {
            astrbot,
            snowluma,
            services,
            metrics: self.processes.metrics().await,
        })
    }

    async fn ensure_monitor(&self) {
        let mut guard = self.monitor.lock().await;
        if guard.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        let this = self.clone();
        *guard = Some(tokio::spawn(async move {
            let mut policies = [RestartPolicy::default(), RestartPolicy::default()];
            let mut due = [None, None];
            let mut channel_failures = 0_u32;
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(5));
            while this.desired.load(Ordering::SeqCst) {
                timer.tick().await;
                let Ok(snapshot) = this.snapshot().await else {
                    continue;
                };
                this.events.runtime_state(&snapshot);
                channel_failures = if snapshot.snowluma.running
                    && matches!(snapshot.snowluma.qq, QqState::Offline | QqState::Unknown)
                {
                    channel_failures.saturating_add(1)
                } else {
                    0
                };
                let healthy = [
                    snapshot.astrbot.running,
                    snapshot.snowluma.running && channel_failures < 6,
                ];
                for (index, service) in [ServiceId::AstrBot, ServiceId::SnowLuma]
                    .into_iter()
                    .enumerate()
                {
                    let now = epoch_ms();
                    if healthy[index] {
                        due[index] = None;
                        continue;
                    }
                    if due[index].is_none() {
                        match policies[index].on_unexpected_exit(now, true, MaintenanceState::Idle)
                        {
                            RestartDecision::Retry { delay_millis } => {
                                due[index] = Some(now + delay_millis);
                            }
                            RestartDecision::Exhausted | RestartDecision::Suppressed => continue,
                        }
                    }
                    if due[index].is_some_and(|at| now >= at) {
                        due[index] = None;
                        let outcome = this.restart(service).await;
                        this.events.emit(
                            "runtime:recovery",
                            serde_json::json!({
                                "service": crate::process_win::service_key(service),
                                "success": outcome.is_ok(),
                                "attempt": policies[index].attempt_count()
                            }),
                        );
                        if outcome.is_ok() && index == 1 {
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
        supervisor.desired.store(true, Ordering::SeqCst);
        assert!(supervisor.stopped_guard().await.is_err());
        supervisor.desired.store(false, Ordering::SeqCst);
        let guard = supervisor.stopped_guard().await.unwrap();
        assert!(supervisor.lifecycle.try_lock().is_err());
        drop(guard);
        assert!(supervisor.lifecycle.try_lock().is_ok());
    }
}
