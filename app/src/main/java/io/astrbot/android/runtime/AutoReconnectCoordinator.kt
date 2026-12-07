package io.astrbot.android.runtime

import android.content.Context

import io.astrbot.android.core.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

data class AutoReconnectStatus(
    val layer: String? = null,
    val attempt: Int = 0,
    val delayMillis: Long? = null,
    val exhausted: Boolean = false,
)

object AutoReconnectStore {
    val state = MutableStateFlow(AutoReconnectStatus())
}

/** Recovery budgets belong to a continuous fault, not to the processes restarted to repair it. */
internal class AutoReconnectCoordinator(
    private val scope: CoroutineScope,
    private val astrBot: StateFlow<ServiceStatus>,
    private val snowLuma: StateFlow<ServiceStatus>,
    private val restart: suspend (() -> Boolean) -> Long?,
    private val restartBridge: suspend (() -> Boolean) -> Boolean,
    private val restartAstrBot: suspend (() -> Boolean) -> Long?,
    private val desired: () -> Boolean,
    private val maintenance: () -> MaintenanceState,
    private val busy: () -> Boolean,
    private val enabled: () -> Boolean,
    private val bridgeRestarting: () -> Boolean = { false },
    private val notifyGiveUp: (String) -> Unit = {},
    private val notifyProcessDropout: (String) -> Unit = {},
    private val notifyProcessRecovered: (String) -> Unit = {},
    private val writeLog: (String) -> Unit = {},
) {
    constructor(
        context: Context,
        scope: CoroutineScope,
        astrBot: StateFlow<ServiceStatus>,
        snowLuma: StateFlow<ServiceStatus>,
        restart: suspend (() -> Boolean) -> Long?,
        restartBridge: suspend (() -> Boolean) -> Boolean,
        restartAstrBot: suspend (() -> Boolean) -> Long?,
        desired: () -> Boolean,
        maintenance: () -> MaintenanceState,
        busy: () -> Boolean,
    ) : this(scope, astrBot, snowLuma, restart, restartBridge, restartAstrBot, desired, maintenance, busy,
        enabled = { AutoReconnectSettings(context).enabled() },
        bridgeRestarting = { BigFishSnowLuma(context).isBridgeRestarting() },
        notifyGiveUp = { ConnectionAlerts(context).notifyGiveUp(it) },
        notifyProcessDropout = { ConnectionAlerts(context).notifyProcessDropout(it) },
        notifyProcessRecovered = { ConnectionAlerts(context).notifyProcessRecovered(it) },
        writeLog = { RuntimeStore.log(context, LogCategory.MANAGER).append("${java.time.Instant.now()} auto-reconnect $it") },
    )

    private enum class RecoveryReason(val layer: String) { CHANNEL("消息通道"), QQ("QQ 连接") }
    private class Budget {
        var epoch = 0L
        var attempts = 0
        var exhausted = false
    }

    private val budgets = RecoveryReason.entries.associateWith { Budget() }
    private var job: Job? = null
    private var activeReason: RecoveryReason? = null
    private val observations = combine(snowLuma, astrBot, ::Pair)
    private var channelDrop = OneBotDropTracker(requiredConsecutiveDrops = 3)
    private var qqOffline = QqOfflineTracker(requiredConsecutiveOffline = 3)

    /** Only an explicit user action rearms both layers without evidence of recovery. */
    @Synchronized fun cancel() {
        job?.cancel()
        activeReason = null
        budgets.values.forEach { it.epoch++; it.attempts = 0; it.exhausted = false }
        channelDrop = OneBotDropTracker(requiredConsecutiveDrops = 3)
        qqOffline = QqOfflineTracker(requiredConsecutiveOffline = 3)
        AutoReconnectStore.state.value = AutoReconnectStatus()
    }

    @Synchronized fun onObservation(nextQq: QqState, nextOneBot: OneBotState, snowGeneration: Long, astrGeneration: Long) {
        val snow = snowLuma.value
        val bot = astrBot.value
        if (snow.process != ProcessState.RUNNING || snow.processGeneration != snowGeneration) return
        if (nextQq == QqState.ONLINE) recovered(RecoveryReason.QQ)
        if (nextOneBot == OneBotState.CONNECTED && bot.process == ProcessState.RUNNING && bot.processGeneration == astrGeneration) {
            recovered(RecoveryReason.CHANNEL)
        }
        val idle = job?.isActive != true && !busy() && maintenance() == MaintenanceState.IDLE
        val canRecoverChannel = idle && !budgets.getValue(RecoveryReason.CHANNEL).exhausted &&
            // Confirmed QQ OFFLINE belongs to the QQ budget, even if OneBot was previously connected.
            nextQq != QqState.OFFLINE && nextOneBot == OneBotState.DISCONNECTED &&
            eligibleForChannel(snow, bot, snowGeneration, astrGeneration)
        val canRecoverOffline = idle && !budgets.getValue(RecoveryReason.QQ).exhausted && nextQq == QqState.OFFLINE &&
            eligibleForQqOffline(snow, snowGeneration)
        val offlineTriggered = qqOffline.observe(nextQq, snowGeneration, canRecoverOffline)
        val channelTriggered = channelDrop.observe(nextOneBot, snowGeneration, astrGeneration,
            canRecoverChannel && !offlineTriggered, qqOnline = nextQq == QqState.ONLINE)
        val reason = when {
            offlineTriggered -> RecoveryReason.QQ
            channelTriggered -> RecoveryReason.CHANNEL
            else -> return
        }
        val epoch = budgets.getValue(reason).epoch
        activeReason = reason
        job = scope.launch {
            try {
                if (reason == RecoveryReason.QQ) recoverQqOffline(snowGeneration, epoch)
                else recoverChannel(snowGeneration, astrGeneration, epoch)
            } finally {
                synchronized(this@AutoReconnectCoordinator) {
                    if (budgets.getValue(reason).epoch == epoch && activeReason == reason) activeReason = null
                }
            }
        }
    }

    /** Must be called under this coordinator's monitor. Automatic STARTING never calls this. */
    private fun recovered(reason: RecoveryReason) {
        val budget = budgets.getValue(reason)
        if (budget.attempts == 0 && !budget.exhausted && activeReason != reason) return
        budget.epoch++
        budget.attempts = 0
        budget.exhausted = false
        if (activeReason == reason) { job?.cancel(); activeReason = null }
        val status = AutoReconnectStore.state.value
        if (status.layer == reason.layer) AutoReconnectStore.state.compareAndSet(status, inactiveStatus())
    }

    @Synchronized private fun current(reason: RecoveryReason, epoch: Long): Boolean =
        budgets.getValue(reason).let { it.epoch == epoch && !it.exhausted }

    @Synchronized private fun nextAttempt(reason: RecoveryReason, epoch: Long): Int? {
        if (!current(reason, epoch)) return null
        val budget = budgets.getValue(reason)
        if (budget.attempts < CHANNEL_RECOVERY_DELAYS.size) return budget.attempts
        budget.exhausted = true
        AutoReconnectStore.state.value = AutoReconnectStatus(layer = reason.layer, attempt = budget.attempts, exhausted = true)
        notifyGiveUp(reason.layer)
        return null
    }

    @Synchronized private fun consumeAttempt(reason: RecoveryReason, epoch: Long): Boolean {
        if (nextAttempt(reason, epoch) == null) return false
        budgets.getValue(reason).attempts++
        return true
    }

    @Synchronized private fun publish(reason: RecoveryReason, epoch: Long, pending: AutoReconnectStatus) {
        if (current(reason, epoch)) AutoReconnectStore.state.value = pending
    }

    @Synchronized private fun clearPending(reason: RecoveryReason, epoch: Long, pending: AutoReconnectStatus) {
        // An old cancelled job may finish after a new user-started recovery has published equal data.
        if (current(reason, epoch)) AutoReconnectStore.state.compareAndSet(pending, inactiveStatus())
    }

    @Synchronized private fun inactiveStatus(): AutoReconnectStatus = budgets.entries.firstOrNull { it.value.exhausted }
        ?.let { (reason, budget) -> AutoReconnectStatus(layer = reason.layer, attempt = budget.attempts, exhausted = true) }
        ?: AutoReconnectStatus()

    private fun eligibleForQqOffline(snow: ServiceStatus, snowGeneration: Long): Boolean =
        snow.process == ProcessState.RUNNING && snow.processGeneration == snowGeneration &&
            snow.qq !in setOf(QqState.LOGGED_OUT, QqState.VERIFICATION_REQUIRED) && enabled() && desired()

    private fun eligibleForChannel(snow: ServiceStatus, bot: ServiceStatus, snowGeneration: Long, astrGeneration: Long): Boolean =
        eligibleForQqOffline(snow, snowGeneration) && bot.process == ProcessState.RUNNING && bot.processGeneration == astrGeneration

    private suspend fun recoverChannel(initialGeneration: Long, initialAstrGeneration: Long, epoch: Long) {
        val reason = RecoveryReason.CHANNEL
        var snowGen = initialGeneration
        var astrGen = initialAstrGeneration
        var observationTimedOut = false
        while (true) {
            currentCoroutineContext().ensureActive()
            val index = nextAttempt(reason, epoch) ?: return
            val wait = CHANNEL_RECOVERY_DELAYS[index]
            val pending = AutoReconnectStatus(layer = reason.layer, attempt = index + 1, delayMillis = wait)
            publish(reason, epoch, pending)
            var usedSoftAction = false
            try {
                val interrupted = withTimeoutOrNull(wait) {
                    observations.first { (snow, bot) ->
                        !eligibleForChannel(snow, bot, snowGen, astrGen) || snow.oneBot == OneBotState.CONNECTED
                    }
                }
                if (interrupted != null || busy()) return
                // Admission checks busy before calling out. Safety guards remain valid while the
                // controller owns its command mutex and reports itself as executing.
                val canRetry: () -> Boolean = {
                    val snow = snowLuma.value
                    val disconnected = snow.oneBot == OneBotState.DISCONNECTED ||
                        (observationTimedOut && snow.oneBot == OneBotState.UNKNOWN)
                    current(reason, epoch) && eligibleForChannel(snow, astrBot.value, snowGen, astrGen) &&
                        disconnected && maintenance() == MaintenanceState.IDLE
                }
                if (!canRetry()) return
                if (snowLuma.value.qq == QqState.OFFLINE) {
                    val qqEpoch = synchronized(this) { budgets.getValue(RecoveryReason.QQ).epoch }
                    // Both entry points share the same complete-QQ-restart budget.
                    if (!consumeAttempt(RecoveryReason.QQ, qqEpoch) || !consumeAttempt(reason, epoch)) return
                    val stillOffline = { canRetry() && current(RecoveryReason.QQ, qqEpoch) && snowLuma.value.qq == QqState.OFFLINE }
                    log("OneBot 持续断开且 QQ 已确认离线，尝试重启 QQ 服务恢复")
                    snowGen = restart(stillOffline) ?: return
                } else {
                    if (!consumeAttempt(reason, epoch)) return
                    usedSoftAction = true
                    if (index == 1) {
                        log("OneBot 持续断开，仅重启 AstrBot 恢复消息通道（保持 QQ 在线）")
                        astrGen = restartAstrBot(canRetry) ?: return
                    } else {
                        log("OneBot 持续断开，仅重启 SnowLuma 桥接进程（保持 QQ 在线）")
                        if (!restartBridge(canRetry)) return
                        waitForBridgeTransition(snowGen, astrGen)
                    }
                }
            } finally { clearPending(reason, epoch, pending) }
            val result = withTimeoutOrNull(if (usedSoftAction) 45_000L else 75_000L) {
                observations.first { (snow, bot) ->
                    !eligibleForChannel(snow, bot, snowGen, astrGen) ||
                        snow.oneBot == OneBotState.CONNECTED || snow.oneBot == OneBotState.UNCONFIGURED
                }
            }
            observationTimedOut = result == null
            val (snow, bot) = result ?: (snowLuma.value to astrBot.value)
            if (!eligibleForChannel(snow, bot, snowGen, astrGen)) return
            if (snow.oneBot == OneBotState.CONNECTED || snow.oneBot == OneBotState.UNCONFIGURED) return
            if (observationTimedOut && snow.oneBot == OneBotState.UNKNOWN) continue
            if (snow.oneBot != OneBotState.DISCONNECTED) return
        }
    }

    private suspend fun recoverQqOffline(initialGeneration: Long, epoch: Long) {
        val reason = RecoveryReason.QQ
        var snowGen = initialGeneration
        while (true) {
            currentCoroutineContext().ensureActive()
            val index = nextAttempt(reason, epoch) ?: return
            val wait = CHANNEL_RECOVERY_DELAYS[index]
            val pending = AutoReconnectStatus(layer = reason.layer, attempt = index + 1, delayMillis = wait)
            publish(reason, epoch, pending)
            try {
                val interrupted = withTimeoutOrNull(wait) {
                    snowLuma.first { snow -> !eligibleForQqOffline(snow, snowGen) || snow.qq == QqState.ONLINE }
                }
                if (interrupted != null || busy()) return
                val canRetry: () -> Boolean = {
                    val snow = snowLuma.value
                    current(reason, epoch) && eligibleForQqOffline(snow, snowGen) && snow.qq == QqState.OFFLINE &&
                        maintenance() == MaintenanceState.IDLE
                }
                if (!canRetry() || !consumeAttempt(reason, epoch)) return
                log("QQ 持续离线（第 ${index + 1} 次），尝试重启 QQ 服务恢复")
                snowGen = restart(canRetry) ?: return
            } finally { clearPending(reason, epoch, pending) }
            val result = withTimeoutOrNull(75_000L) {
                snowLuma.first { snow -> !eligibleForQqOffline(snow, snowGen) || snow.qq == QqState.ONLINE }
            }
            val snow = result ?: snowLuma.value
            if (!eligibleForQqOffline(snow, snowGen) || snow.qq != QqState.OFFLINE) return
        }
    }

    private suspend fun waitForBridgeTransition(snowGen: Long, astrGen: Long) {
        repeat(30) {
            if (!eligibleForChannel(snowLuma.value, astrBot.value, snowGen, astrGen) || !bridgeRestarting()) return
            delay(500)
        }
    }

    fun onProcess(id: ServiceId, previous: ServiceStatus, next: ServiceStatus) {
        if (next.process == ProcessState.STOPPED || next.process == ProcessState.STARTING) {
            val status = AutoReconnectStore.state.value
            // Process status is presentation only. In particular, automatic retries cannot rearm a budget.
            if (!status.exhausted && (status.layer in RecoveryReason.entries.map { it.layer } || status.layer == id.label)) {
                AutoReconnectStore.state.compareAndSet(status, inactiveStatus())
            }
        }
        if (previous.process in setOf(ProcessState.RUNNING, ProcessState.STARTING) && next.process == ProcessState.CRASHED) {
            log("${id.label} 进程异常退出：${next.detail}")
            notifyProcessDropout(id.label)
            if (next.detail.contains("已暂停自动重启")) {
                AutoReconnectStore.state.value = AutoReconnectStatus(layer = id.label, exhausted = true)
                notifyGiveUp(id.label)
            }
        }
        if (previous.process == ProcessState.CRASHED && next.process == ProcessState.RUNNING) {
            log("${id.label} 进程已自动恢复")
            notifyProcessRecovered(id.label)
            if (AutoReconnectStore.state.value.layer == id.label) AutoReconnectStore.state.value = AutoReconnectStatus()
        }
    }

    private fun log(message: String) { runCatching { writeLog(message) } }

    private companion object {
        val CHANNEL_RECOVERY_DELAYS = listOf(15_000L, 30_000L, 60_000L)
    }
}
