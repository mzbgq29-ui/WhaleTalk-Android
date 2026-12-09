//! Platform independent counterparts of Android core policies and v1.9.7 recovery guards.

use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServiceId {
    #[serde(rename = "ASTRBOT")]
    AstrBot,
    #[serde(rename = "SNOWLUMA", alias = "NAPCAT")]
    SnowLuma,
    /// Windows has an independently managed native QQ process.
    Qq,
}

impl ServiceId {
    pub fn label(self) -> &'static str {
        match self {
            Self::AstrBot => "AstrBot",
            Self::SnowLuma => "SnowLuma",
            Self::Qq => "QQ",
        }
    }

    /// Android's persisted service defaults; the Windows SnowLuma WebUI is 5099.
    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::AstrBot => Some(6185),
            Self::SnowLuma => Some(6099),
            Self::Qq => None,
        }
    }

    /// Native Windows SnowLuma ships its WebUI on 5099; preserve 6099 only
    /// when interpreting an Android service-default contract.
    pub fn windows_default_port(self) -> Option<u16> {
        match self {
            Self::AstrBot => Some(6185),
            Self::SnowLuma => Some(5099),
            Self::Qq => None,
        }
    }

    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "ASTRBOT" => Some(Self::AstrBot),
            "SNOWLUMA" | "NAPCAT" => Some(Self::SnowLuma),
            "QQ" => Some(Self::Qq),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProcessState {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HealthState {
    #[default]
    Unknown,
    Waiting,
    Available,
    Rechecking,
    Unresponsive,
    Disabled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QqState {
    #[default]
    Unknown,
    LoggedOut,
    Online,
    Offline,
    VerificationRequired,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OneBotState {
    #[default]
    Unknown,
    Unconfigured,
    Connecting,
    Connected,
    Disconnected,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MaintenanceState {
    #[default]
    Idle,
    Installing,
    BackingUp,
    Updating,
    Restoring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServiceSummary {
    Starting,
    Stopping,
    Crashed,
    Stopped,
    WebUiDisabled,
    Rechecking,
    Unresponsive,
    Waiting,
    Available,
    QqLogin,
    QqVerify,
    QqOffline,
    QqUnknown,
    OneBotConfig,
    Connected,
    OneBotOffline,
    OneBotConnecting,
    OneBotUnknown,
}

impl ServiceSummary {
    pub fn text(self) -> &'static str {
        match self {
            Self::Starting => "启动中",
            Self::Stopping => "停止中",
            Self::Crashed => "异常退出",
            Self::Stopped => "已停止",
            Self::WebUiDisabled => "运行中，WebUI 已关闭",
            Self::Rechecking => "后台复查中",
            Self::Unresponsive => "后台无响应",
            Self::Waiting => "等待后台就绪",
            Self::Available => "后台可访问",
            Self::QqLogin => "QQ 需要登录",
            Self::QqVerify => "QQ 需要验证",
            Self::QqOffline => "QQ 已离线",
            Self::QqUnknown => "QQ 状态待确认",
            Self::OneBotConfig => "等待配置 OneBot",
            Self::Connected => "QQ 在线，OneBot 已连接",
            Self::OneBotOffline => "OneBot 已断开",
            Self::OneBotConnecting => "OneBot 连接中",
            Self::OneBotUnknown => "OneBot 状态待确认",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceEvent {
    pub at_millis: u64,
    pub summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHistory {
    pub last_anomaly: Option<ServiceEvent>,
    pub last_recovery: Option<ServiceEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    pub id: ServiceId,
    pub desired_running: bool,
    pub process: ProcessState,
    pub health: HealthState,
    pub qq: QqState,
    pub one_bot: OneBotState,
    pub checked_at_millis: Option<u64>,
    pub detail: String,
    pub process_generation: u64,
    pub history: ServiceHistory,
}

/// Source-compatible naming for callers that treat a status as the service state.
pub type ServiceState = ServiceStatus;

impl ServiceStatus {
    pub fn new(id: ServiceId) -> Self {
        Self {
            id,
            desired_running: false,
            process: ProcessState::Stopped,
            health: HealthState::Unknown,
            qq: QqState::Unknown,
            one_bot: OneBotState::Unknown,
            checked_at_millis: None,
            detail: String::new(),
            process_generation: 0,
            history: ServiceHistory::default(),
        }
    }

    pub fn ready(&self) -> bool {
        self.process == ProcessState::Running
            && matches!(
                self.health,
                HealthState::Available | HealthState::Rechecking | HealthState::Disabled
            )
    }

    pub fn displayed_process(&self) -> ProcessState {
        if self.process == ProcessState::Running
            && matches!(self.health, HealthState::Unknown | HealthState::Waiting)
        {
            ProcessState::Starting
        } else {
            self.process
        }
    }

    pub fn can_open_web_ui(&self) -> bool {
        self.process == ProcessState::Running
            && matches!(
                self.health,
                HealthState::Available | HealthState::Rechecking
            )
    }

    pub fn summary_kind(&self) -> ServiceSummary {
        match self.process {
            ProcessState::Starting => return ServiceSummary::Starting,
            ProcessState::Stopping => return ServiceSummary::Stopping,
            ProcessState::Crashed => return ServiceSummary::Crashed,
            ProcessState::Stopped => return ServiceSummary::Stopped,
            ProcessState::Running => {}
        }
        match self.health {
            HealthState::Disabled => return ServiceSummary::WebUiDisabled,
            HealthState::Rechecking => return ServiceSummary::Rechecking,
            HealthState::Unresponsive => return ServiceSummary::Unresponsive,
            HealthState::Available => {}
            _ => return ServiceSummary::Waiting,
        }
        if self.id == ServiceId::AstrBot {
            return ServiceSummary::Available;
        }
        match self.qq {
            QqState::LoggedOut => return ServiceSummary::QqLogin,
            QqState::VerificationRequired => return ServiceSummary::QqVerify,
            QqState::Offline => return ServiceSummary::QqOffline,
            QqState::Unknown => return ServiceSummary::QqUnknown,
            QqState::Online => {}
        }
        match self.one_bot {
            OneBotState::Unconfigured => ServiceSummary::OneBotConfig,
            OneBotState::Connected => ServiceSummary::Connected,
            OneBotState::Disconnected => ServiceSummary::OneBotOffline,
            OneBotState::Connecting => ServiceSummary::OneBotConnecting,
            OneBotState::Unknown => ServiceSummary::OneBotUnknown,
        }
    }

    pub fn summary(&self) -> &'static str {
        self.summary_kind().text()
    }

    /// Persisted observations are historical evidence, never a fresh health probe.
    pub fn awaiting_reconciliation(&self) -> Self {
        Self {
            health: HealthState::Unknown,
            qq: QqState::Unknown,
            one_bot: OneBotState::Unknown,
            checked_at_millis: None,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartDecision {
    Suppressed,
    Exhausted,
    Retry { delay_millis: u64 },
}

#[derive(Debug, Clone)]
pub struct RestartPolicy {
    delays_millis: Vec<u64>,
    window_millis: u64,
    attempts: VecDeque<u64>,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            delays_millis: vec![5_000, 15_000, 60_000],
            window_millis: 15 * 60_000,
            attempts: VecDeque::new(),
        }
    }
}

impl RestartPolicy {
    pub fn new(delays_millis: Vec<u64>, window_millis: u64) -> Result<Self> {
        if delays_millis.is_empty()
            || delays_millis.len() > 30
            || delays_millis.contains(&0)
            || window_millis == 0
        {
            return Err(CoreError::Invalid("重启退避序列或窗口无效".into()));
        }
        Ok(Self {
            delays_millis,
            window_millis,
            attempts: VecDeque::new(),
        })
    }

    pub fn attempt_count(&self) -> usize {
        self.attempts.len()
    }

    pub fn on_unexpected_exit(
        &mut self,
        now_millis: u64,
        desired_running: bool,
        maintenance: MaintenanceState,
    ) -> RestartDecision {
        if !desired_running || maintenance != MaintenanceState::Idle {
            return RestartDecision::Suppressed;
        }
        while self
            .attempts
            .front()
            .is_some_and(|at| now_millis.saturating_sub(*at) >= self.window_millis)
        {
            self.attempts.pop_front();
        }
        let Some(&delay_millis) = self.delays_millis.get(self.attempts.len()) else {
            return RestartDecision::Exhausted;
        };
        self.attempts.push_back(now_millis);
        RestartDecision::Retry { delay_millis }
    }

    pub fn reset(&mut self) {
        self.attempts.clear();
    }
}

/// Business recovery budgets survive automatic process restarts. Only observed recovery,
/// an explicit user action, or the two bounded cooldown rearms release them.
#[derive(Debug, Clone, Default)]
pub struct RecoveryBudget {
    attempts: usize,
    exhausted_at: Option<u64>,
    rearms: u8,
}

impl RecoveryBudget {
    pub const CHANNEL_DELAYS: [u64; 3] = [15_000, 30_000, 60_000];

    pub fn next_attempt(&mut self, now_millis: u64) -> RestartDecision {
        if self.exhausted_at.is_some() {
            return RestartDecision::Exhausted;
        }
        let Some(&delay_millis) = Self::CHANNEL_DELAYS.get(self.attempts) else {
            self.exhausted_at = Some(now_millis);
            return RestartDecision::Exhausted;
        };
        self.attempts += 1;
        RestartDecision::Retry { delay_millis }
    }

    pub fn rollback_aborted_attempt(&mut self) {
        if self.exhausted_at.is_none() {
            self.attempts = self.attempts.saturating_sub(1);
        }
    }

    pub fn exhausted(&self) -> bool {
        self.exhausted_at.is_some()
    }

    pub fn attempt_count(&self) -> usize {
        self.attempts
    }

    pub fn rearm_after_cooldown(&mut self, now_millis: u64, network_validated: bool) -> bool {
        let Some(at) = self.exhausted_at else {
            return false;
        };
        if self.rearms >= 2 {
            return false;
        }
        let cooldown = if network_validated && self.rearms == 0 {
            120_000
        } else {
            900_000
        };
        if now_millis.saturating_sub(at) < cooldown {
            return false;
        }
        self.attempts = 0;
        self.exhausted_at = None;
        self.rearms += 1;
        true
    }

    pub fn reset_after_recovery_or_user_action(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HealthPollingInput {
    pub process: ProcessState,
    pub health: HealthState,
    pub generation: u64,
    pub visible: bool,
    pub maintenance: MaintenanceState,
    pub degraded: bool,
}

pub struct HealthPollingPolicy;

impl HealthPollingPolicy {
    pub fn delay_millis(
        input: HealthPollingInput,
        last_generation: Option<u64>,
        completed_at_millis: Option<u64>,
        now_millis: u64,
    ) -> Option<u64> {
        if input.process != ProcessState::Running {
            return None;
        }
        let Some(completed) =
            completed_at_millis.filter(|_| last_generation == Some(input.generation))
        else {
            return Some(0);
        };
        let stable = matches!(input.health, HealthState::Available | HealthState::Disabled);
        let interval: u64 =
            if input.visible || input.maintenance != MaintenanceState::Idle || !stable {
                5_000
            } else if input.degraded {
                10_000
            } else {
                30_000
            };
        Some(interval.saturating_sub(now_millis.saturating_sub(completed)))
    }
}

#[derive(Debug, Clone)]
pub struct OneBotDropTracker {
    required: u32,
    generation: Option<(u64, u64)>,
    armed: bool,
    drops: u32,
}

impl Default for OneBotDropTracker {
    fn default() -> Self {
        Self {
            required: 1,
            generation: None,
            armed: false,
            drops: 0,
        }
    }
}

impl OneBotDropTracker {
    pub fn new(required: u32) -> Result<Self> {
        if required == 0 {
            return Err(CoreError::Invalid("掉线观测阈值必须大于零".into()));
        }
        Ok(Self {
            required,
            ..Self::default()
        })
    }

    pub fn observe(
        &mut self,
        state: OneBotState,
        snow_generation: u64,
        astr_generation: u64,
        can_recover: bool,
        qq_online: bool,
    ) -> bool {
        if self.generation != Some((snow_generation, astr_generation)) {
            self.generation = Some((snow_generation, astr_generation));
            self.armed = false;
            self.drops = 0;
        }
        match state {
            OneBotState::Connected => {
                self.armed = true;
                self.drops = 0;
            }
            OneBotState::Unconfigured => {
                self.armed = false;
                self.drops = 0;
            }
            OneBotState::Unknown | OneBotState::Connecting => self.drops = 0,
            OneBotState::Disconnected if self.armed || qq_online => {
                self.drops = self.drops.saturating_add(1).min(self.required);
                if self.drops >= self.required && can_recover {
                    self.armed = false;
                    self.drops = 0;
                    return true;
                }
            }
            OneBotState::Disconnected => {}
        }
        false
    }
}

#[derive(Debug, Clone)]
pub struct QqOfflineTracker {
    required: u32,
    generation: Option<u64>,
    triggered: bool,
    offline: u32,
}

impl Default for QqOfflineTracker {
    fn default() -> Self {
        Self {
            required: 3,
            generation: None,
            triggered: false,
            offline: 0,
        }
    }
}

impl QqOfflineTracker {
    pub fn new(required: u32) -> Result<Self> {
        if required == 0 {
            return Err(CoreError::Invalid("QQ 离线观测阈值必须大于零".into()));
        }
        Ok(Self {
            required,
            ..Self::default()
        })
    }

    pub fn observe(&mut self, state: QqState, snow_generation: u64, can_recover: bool) -> bool {
        if self.generation != Some(snow_generation) {
            self.generation = Some(snow_generation);
            self.triggered = false;
            self.offline = 0;
        }
        match state {
            QqState::Online => {
                self.triggered = false;
                self.offline = 0;
            }
            QqState::Offline if !self.triggered => {
                self.offline = self.offline.saturating_add(1).min(self.required);
                if self.offline >= self.required && can_recover {
                    self.triggered = true;
                    self.offline = 0;
                    return true;
                }
            }
            QqState::Offline => {}
            _ => self.offline = 0,
        }
        false
    }

    pub fn rearm_after_aborted_recovery(&mut self, snow_generation: u64) {
        if self.generation == Some(snow_generation) {
            self.triggered = false;
            self.offline = 0;
        }
    }
}

/// Android v1.9.7's ONLINE + UNKNOWN soft-restart guard. A normal unknown
/// observation never proves QQ offline and must never initiate a hard QQ restart.
#[derive(Debug, Clone, Default)]
pub struct UnknownChannelTracker {
    generation: Option<(u64, u64)>,
    consecutive: u8,
    triggered: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct UnknownChannelObservation {
    pub qq: QqState,
    pub one_bot: OneBotState,
    pub snow_generation: u64,
    pub astr_generation: u64,
    pub eligible: bool,
    pub idle: bool,
    pub bridge_restarting: bool,
    pub budget_exhausted: bool,
}

impl UnknownChannelTracker {
    pub fn observe(&mut self, input: UnknownChannelObservation) -> bool {
        let generation = Some((input.snow_generation, input.astr_generation));
        if self.generation != generation {
            self.generation = generation;
            self.consecutive = 0;
            self.triggered = false;
        }
        if input.qq != QqState::Online
            || input.one_bot != OneBotState::Unknown
            || !input.eligible
            || input.bridge_restarting
        {
            self.consecutive = 0;
            if input.one_bot != OneBotState::Unknown
                || input.qq != QqState::Online
                || !input.eligible
            {
                self.triggered = false;
            }
            return false;
        }
        if self.triggered {
            return false;
        }
        self.consecutive = self.consecutive.saturating_add(1).min(6);
        if self.consecutive < 6 || !input.idle || input.budget_exhausted {
            return false;
        }
        self.triggered = true;
        true
    }

    /// Retry only the soft action when it was never accepted by the runtime.
    pub fn rearm_after_aborted_recovery(&mut self, snow_generation: u64, astr_generation: u64) {
        if self.generation == Some((snow_generation, astr_generation)) {
            self.triggered = false;
            self.consecutive = 5;
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_service_alias_and_qq_extension() {
        assert_eq!(ServiceId::from_stored("NAPCAT"), Some(ServiceId::SnowLuma));
        assert_eq!(ServiceId::Qq.default_port(), None);
        assert_eq!(ServiceId::AstrBot.default_port(), Some(6185));
        assert_eq!(ServiceId::SnowLuma.default_port(), Some(6099));
        assert_eq!(ServiceId::SnowLuma.windows_default_port(), Some(5099));
        assert_eq!(ServiceId::AstrBot.windows_default_port(), Some(6185));
        assert_eq!(ServiceId::Qq.windows_default_port(), None);
        assert_eq!(ServiceId::from_stored("nope"), None);
    }

    #[test]
    fn readiness_and_display_require_fresh_probes() {
        let mut state = ServiceStatus::new(ServiceId::AstrBot);
        state.process = ProcessState::Running;
        assert_eq!(state.displayed_process(), ProcessState::Starting);
        assert!(!state.ready());
        state.health = HealthState::Rechecking;
        assert!(state.ready() && state.can_open_web_ui());
        state.health = HealthState::Disabled;
        assert!(state.ready());
        assert!(!state.can_open_web_ui());
    }

    #[test]
    fn summary_prioritizes_process_health_qq_and_channel() {
        let mut state = ServiceStatus::new(ServiceId::SnowLuma);
        assert_eq!(state.summary_kind(), ServiceSummary::Stopped);
        state.process = ProcessState::Running;
        state.health = HealthState::Available;
        assert_eq!(state.summary_kind(), ServiceSummary::QqUnknown);
        state.qq = QqState::Online;
        state.one_bot = OneBotState::Connected;
        assert_eq!(state.summary(), "QQ 在线，OneBot 已连接");
        state.qq = QqState::VerificationRequired;
        assert_eq!(state.summary_kind(), ServiceSummary::QqVerify);
        state.health = HealthState::Unresponsive;
        assert_eq!(state.summary_kind(), ServiceSummary::Unresponsive);
    }

    #[test]
    fn reopening_invalidates_current_observations_only() {
        let mut state = ServiceStatus::new(ServiceId::SnowLuma);
        state.process = ProcessState::Running;
        state.qq = QqState::Online;
        state.checked_at_millis = Some(123);
        state.history.last_recovery = Some(ServiceEvent {
            at_millis: 100,
            summary: "恢复".into(),
        });
        let next = state.awaiting_reconciliation();
        assert_eq!(next.qq, QqState::Unknown);
        assert_eq!(next.checked_at_millis, None);
        assert_eq!(next.history, state.history);
        assert_eq!(next.process, ProcessState::Running);
    }

    #[test]
    fn restart_backoff_exhausts_and_cools_by_window() {
        let mut policy = RestartPolicy::default();
        for delay in [5_000, 15_000, 60_000] {
            assert_eq!(
                policy.on_unexpected_exit(1_000, true, MaintenanceState::Idle),
                RestartDecision::Retry {
                    delay_millis: delay
                }
            );
        }
        assert_eq!(
            policy.on_unexpected_exit(1_001, true, MaintenanceState::Idle),
            RestartDecision::Exhausted
        );
        assert_eq!(
            policy.on_unexpected_exit(901_000, true, MaintenanceState::Idle),
            RestartDecision::Retry {
                delay_millis: 5_000
            }
        );
    }

    #[test]
    fn restart_suppression_does_not_consume_budget() {
        let mut policy = RestartPolicy::default();
        assert_eq!(
            policy.on_unexpected_exit(1, false, MaintenanceState::Idle),
            RestartDecision::Suppressed
        );
        assert_eq!(
            policy.on_unexpected_exit(1, true, MaintenanceState::Restoring),
            RestartDecision::Suppressed
        );
        assert_eq!(policy.attempt_count(), 0);
        policy.on_unexpected_exit(1, true, MaintenanceState::Idle);
        policy.reset();
        assert_eq!(policy.attempt_count(), 0);
    }

    #[test]
    fn restart_configuration_and_backward_clock_are_bounded() {
        assert!(RestartPolicy::new(vec![], 1).is_err());
        assert!(RestartPolicy::new(vec![0], 1).is_err());
        assert!(RestartPolicy::new(vec![1; 31], 1).is_err());
        assert!(RestartPolicy::new(vec![1], 0).is_err());
        let mut policy = RestartPolicy::new(vec![1], 10).unwrap();
        policy.on_unexpected_exit(100, true, MaintenanceState::Idle);
        assert_eq!(
            policy.on_unexpected_exit(50, true, MaintenanceState::Idle),
            RestartDecision::Exhausted
        );
    }

    fn exhaust(budget: &mut RecoveryBudget, now: u64) {
        for _ in 0..3 {
            assert!(matches!(
                budget.next_attempt(now),
                RestartDecision::Retry { .. }
            ));
        }
        assert_eq!(budget.next_attempt(now), RestartDecision::Exhausted);
    }

    #[test]
    fn business_budget_has_only_two_cooldown_rearms() {
        let mut budget = RecoveryBudget::default();
        exhaust(&mut budget, 1);
        assert!(!budget.rearm_after_cooldown(120_000, true));
        assert!(budget.rearm_after_cooldown(120_001, true));
        exhaust(&mut budget, 120_001);
        assert!(!budget.rearm_after_cooldown(240_001, true));
        assert!(budget.rearm_after_cooldown(1_020_001, true));
        exhaust(&mut budget, 1_020_001);
        assert!(!budget.rearm_after_cooldown(u64::MAX, true));
    }

    #[test]
    fn business_budget_observation_rearm_is_slow_and_abort_is_refunded() {
        let mut budget = RecoveryBudget::default();
        budget.next_attempt(0);
        budget.rollback_aborted_attempt();
        assert_eq!(budget.attempt_count(), 0);
        exhaust(&mut budget, 0);
        budget.rollback_aborted_attempt();
        assert!(budget.exhausted());
        assert!(!budget.rearm_after_cooldown(120_000, false));
        assert!(budget.rearm_after_cooldown(900_000, false));
        budget.reset_after_recovery_or_user_action();
        assert_eq!(budget.attempt_count(), 0);
    }

    fn polling() -> HealthPollingInput {
        HealthPollingInput {
            process: ProcessState::Running,
            health: HealthState::Available,
            generation: 1,
            visible: false,
            maintenance: MaintenanceState::Idle,
            degraded: false,
        }
    }

    #[test]
    fn polling_uses_completed_deadlines_and_all_intervals() {
        let mut input = polling();
        assert_eq!(
            HealthPollingPolicy::delay_millis(input, None, None, 10),
            Some(0)
        );
        assert_eq!(
            HealthPollingPolicy::delay_millis(input, Some(1), Some(1_000), 2_000),
            Some(29_000)
        );
        input.degraded = true;
        assert_eq!(
            HealthPollingPolicy::delay_millis(input, Some(1), Some(1_000), 2_000),
            Some(9_000)
        );
        input.visible = true;
        assert_eq!(
            HealthPollingPolicy::delay_millis(input, Some(1), Some(1_000), 2_000),
            Some(4_000)
        );
        input.process = ProcessState::Stopped;
        assert_eq!(
            HealthPollingPolicy::delay_millis(input, None, None, 10),
            None
        );
    }

    #[test]
    fn polling_new_generations_and_backward_time() {
        assert_eq!(
            HealthPollingPolicy::delay_millis(polling(), Some(2), Some(100), 150),
            Some(0)
        );
        assert_eq!(
            HealthPollingPolicy::delay_millis(polling(), Some(1), Some(100), 50),
            Some(30_000)
        );
        assert_eq!(
            HealthPollingPolicy::delay_millis(polling(), Some(1), Some(100), 40_000),
            Some(0)
        );
    }

    #[test]
    fn channel_drop_keeps_armed_through_unknown_and_busy_observations() {
        let mut tracker = OneBotDropTracker::default();
        assert!(!tracker.observe(OneBotState::Connected, 1, 2, false, false));
        assert!(!tracker.observe(OneBotState::Unknown, 1, 2, false, false));
        assert!(!tracker.observe(OneBotState::Disconnected, 1, 2, false, false));
        assert!(tracker.observe(OneBotState::Disconnected, 1, 2, true, false));
        assert!(!tracker.observe(OneBotState::Disconnected, 1, 2, true, false));
    }

    #[test]
    fn channel_generation_change_and_unconfigured_disarm() {
        let mut tracker = OneBotDropTracker::default();
        tracker.observe(OneBotState::Connected, 1, 2, false, false);
        assert!(!tracker.observe(OneBotState::Disconnected, 1, 3, true, false));
        tracker.observe(OneBotState::Connected, 1, 3, false, false);
        tracker.observe(OneBotState::Unconfigured, 1, 3, false, false);
        assert!(!tracker.observe(OneBotState::Disconnected, 1, 3, true, false));
    }

    #[test]
    fn channel_streak_resets_but_confirmed_online_arms_fresh_process() {
        let mut tracker = OneBotDropTracker::new(3).unwrap();
        for _ in 0..2 {
            assert!(!tracker.observe(OneBotState::Disconnected, 1, 5, true, true));
        }
        tracker.observe(OneBotState::Unknown, 1, 5, true, true);
        for _ in 0..2 {
            assert!(!tracker.observe(OneBotState::Disconnected, 1, 5, true, true));
        }
        assert!(tracker.observe(OneBotState::Disconnected, 1, 5, true, true));
        assert!(OneBotDropTracker::new(0).is_err());
    }

    #[test]
    fn offline_streak_is_one_shot_until_online_or_new_generation() {
        let mut tracker = QqOfflineTracker::default();
        for _ in 0..2 {
            assert!(!tracker.observe(QqState::Offline, 1, true));
        }
        assert!(tracker.observe(QqState::Offline, 1, true));
        assert!(!tracker.observe(QqState::Offline, 1, true));
        tracker.observe(QqState::Online, 1, true);
        for _ in 0..2 {
            assert!(!tracker.observe(QqState::Offline, 1, true));
        }
        assert!(tracker.observe(QqState::Offline, 1, true));
        assert!(!tracker.observe(QqState::Offline, 2, true));
    }

    #[test]
    fn offline_unknown_logout_verify_and_busy_do_not_trigger() {
        let mut tracker = QqOfflineTracker::new(1).unwrap();
        for state in [
            QqState::Unknown,
            QqState::LoggedOut,
            QqState::VerificationRequired,
        ] {
            assert!(!tracker.observe(state, 1, true));
        }
        assert!(!tracker.observe(QqState::Offline, 1, false));
        assert!(tracker.observe(QqState::Offline, 1, true));
        assert!(QqOfflineTracker::new(0).is_err());
    }

    #[test]
    fn aborted_offline_recovery_only_rearms_its_generation() {
        let mut tracker = QqOfflineTracker::new(1).unwrap();
        assert!(tracker.observe(QqState::Offline, 7, true));
        tracker.rearm_after_aborted_recovery(8);
        assert!(!tracker.observe(QqState::Offline, 7, true));
        tracker.rearm_after_aborted_recovery(7);
        assert!(tracker.observe(QqState::Offline, 7, true));
    }

    fn unknown_input() -> UnknownChannelObservation {
        UnknownChannelObservation {
            qq: QqState::Online,
            one_bot: OneBotState::Unknown,
            snow_generation: 1,
            astr_generation: 2,
            eligible: true,
            idle: true,
            bridge_restarting: false,
            budget_exhausted: false,
        }
    }

    #[test]
    fn online_unknown_needs_six_samples_and_is_one_shot() {
        let mut tracker = UnknownChannelTracker::default();
        for _ in 0..5 {
            assert!(!tracker.observe(unknown_input()));
        }
        assert!(tracker.observe(unknown_input()));
        assert!(!tracker.observe(unknown_input()));
        tracker.rearm_after_aborted_recovery(1, 2);
        assert!(tracker.observe(unknown_input()));
    }

    #[test]
    fn unknown_soft_recovery_respects_busy_budget_and_restart_grace() {
        let mut tracker = UnknownChannelTracker::default();
        let mut input = unknown_input();
        input.idle = false;
        for _ in 0..6 {
            assert!(!tracker.observe(input));
        }
        input.idle = true;
        input.budget_exhausted = true;
        assert!(!tracker.observe(input));
        input.budget_exhausted = false;
        input.bridge_restarting = true;
        assert!(!tracker.observe(input));
        input.bridge_restarting = false;
        for _ in 0..5 {
            assert!(!tracker.observe(input));
        }
        assert!(tracker.observe(input));
    }

    #[test]
    fn unknown_does_not_trigger_for_offline_or_new_generation() {
        let mut tracker = UnknownChannelTracker::default();
        for _ in 0..5 {
            tracker.observe(unknown_input());
        }
        let mut input = unknown_input();
        input.qq = QqState::Offline;
        assert!(!tracker.observe(input));
        input.qq = QqState::Online;
        input.astr_generation = 3;
        assert!(!tracker.observe(input));
        tracker.reset();
        assert!(!tracker.observe(unknown_input()));
    }
}
