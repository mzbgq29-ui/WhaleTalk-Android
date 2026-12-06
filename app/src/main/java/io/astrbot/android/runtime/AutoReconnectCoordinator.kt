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

/**
 * Schedules bounded recovery after confirmed OneBot drops or persistent QQ OFFLINE states.
 * When QQ is ONLINE (or UNKNOWN during bridge transition), never terminates the QQ process:
 * recovers OneBot by soft-restarting only the SnowLuma Node bridge or AstrBot.
 * Full SnowLuma/QQ restart is restricted to explicitly confirmed QQ OFFLINE states.
 */
internal class AutoReconnectCoordinator(
    private val context: Context,
    private val scope: CoroutineScope,
    private val astrBot: StateFlow<ServiceStatus>,
    private val snowLuma: StateFlow<ServiceStatus>,
    private val restart: suspend (() -> Boolean) -> Long?,
    private val restartBridge: suspend (() -> Boolean) -> Boolean,
    private val restartAstrBot: suspend (() -> Boolean) -> Long?,
    private val desired: () -> Boolean,
    private val maintenance: () -> MaintenanceState,
    private val busy: () -> Boolean,
) {
    private enum class RecoveryReason { ONEBOT_DROP, QQ_OFFLINE }

    private var job: Job? = null
    private val observations = combine(snowLuma, astrBot, ::Pair)
    // Require 3 consecutive confirmed drops/offline samples before acting.
    private val channelDrop = OneBotDropTracker(requiredConsecutiveDrops = 3)
    private val qqOffline = QqOfflineTracker(requiredConsecutiveOffline = 3)

    @Synchronized fun cancel() {
        job?.cancel()
        AutoReconnectStore.state.value = AutoReconnectStatus()
    }

    @Synchronized fun onObservation(nextQq: QqState, nextOneBot: OneBotState, snowGeneration: Long, astrGeneration: Long) {
        val snow = snowLuma.value
        val bot = astrBot.value
        val idle = job?.isActive != true && !busy() && maintenance() == MaintenanceState.IDLE
        val canRecoverChannel = idle && nextOneBot == OneBotState.DISCONNECTED &&
            eligibleForChannel(snow, bot, snowGeneration, astrGeneration)
        val canRecoverOffline = idle && nextQq == QqState.OFFLINE &&
            eligibleForQqOffline(snow, snowGeneration)

        val offlineTriggered = qqOffline.observe(nextQq, snowGeneration, canRecoverOffline)
        val channelTriggered = channelDrop.observe(
            nextOneBot,
            snowGeneration,
            astrGeneration,
            canRecoverChannel && !offlineTriggered,
            qqOnline = nextQq == QqState.ONLINE,
        )
        when {
            offlineTriggered -> job = scope.launch { recoverQqOffline(snowGeneration) }
            channelTriggered -> job = scope.launch { recoverChannel(snowGeneration, astrGeneration) }
        }
        if (nextOneBot == OneBotState.CONNECTED) {
            val status = AutoReconnectStore.state.value
            if (status.layer == CHANNEL) AutoReconnectStore.state.compareAndSet(status, AutoReconnectStatus())
        }
        if (nextQq == QqState.ONLINE) {
            val status = AutoReconnectStore.state.value
            if (status.layer == QQ_LINK) AutoReconnectStore.state.compareAndSet(status, AutoReconnectStatus())
        }
    }

    private fun eligibleForQqOffline(snow: ServiceStatus, snowGeneration: Long): Boolean =
        snow.process == ProcessState.RUNNING && snow.processGeneration == snowGeneration &&
            snow.qq !in setOf(QqState.LOGGED_OUT, QqState.VERIFICATION_REQUIRED) &&
            AutoReconnectSettings(context).enabled() && desired()

    private fun eligibleForChannel(snow: ServiceStatus, bot: ServiceStatus, snowGeneration: Long, astrGeneration: Long): Boolean =
        eligibleForQqOffline(snow, snowGeneration) &&
            bot.process == ProcessState.RUNNING && bot.processGeneration == astrGeneration

    private suspend fun recoverChannel(initialGeneration: Long, initialAstrGeneration: Long) {
        val coroutine = currentCoroutineContext()
        var snowGen = initialGeneration
        var astrGen = initialAstrGeneration
        var observationTimedOut = false
        for ((index, wait) in CHANNEL_RECOVERY_DELAYS.withIndex()) {
            val pending = AutoReconnectStatus(layer = CHANNEL, attempt = index + 1, delayMillis = wait)
            synchronized(this) {
                coroutine.ensureActive()
                AutoReconnectStore.state.value = pending
            }
            var usedSoftAction = false
            try {
                val interrupted = withTimeoutOrNull(wait) {
                    observations.first { (snow, bot) ->
                        !eligibleForChannel(snow, bot, snowGen, astrGen) || snow.oneBot == OneBotState.CONNECTED
                    }
                }
                if (interrupted != null) return
                val canRetry: () -> Boolean = {
                    val snow = snowLuma.value
                    val canRetryChannel = snow.oneBot == OneBotState.DISCONNECTED ||
                        (observationTimedOut && snow.oneBot == OneBotState.UNKNOWN)
                    eligibleForChannel(snow, astrBot.value, snowGen, astrGen) &&
                        canRetryChannel && !busy() && maintenance() == MaintenanceState.IDLE
                }
                val currentQq = snowLuma.value.qq
                if (currentQq == QqState.OFFLINE) {
                    // Only perform a full SnowLuma/QQ restart when QQ is explicitly confirmed OFFLINE.
                    log("OneBot 持续断开且 QQ 已确认离线，尝试重启 QQ 服务恢复")
                    snowGen = restart(canRetry) ?: return
                } else {
                    // QQ is ONLINE or UNKNOWN (e.g. bridge transitioning): NEVER kill the QQ process.
                    usedSoftAction = true
                    if (index == 1) {
                        log("OneBot 持续断开且 QQ 未离线（${currentQq.name}），仅重启 AstrBot 恢复消息通道（保持 QQ 在线）")
                        val nextAstrGen = restartAstrBot(canRetry) ?: return
                        astrGen = nextAstrGen
                    } else {
                        log("OneBot 持续断开且 QQ 未离线（${currentQq.name}），仅重启 SnowLuma 桥接进程（保持 QQ 在线）")
                        if (!restartBridge(canRetry)) return
                        waitForBridgeTransition(snowGen, astrGen)
                    }
                }
            } finally {
                AutoReconnectStore.state.compareAndSet(pending, AutoReconnectStatus())
            }
            val observeWindow = if (usedSoftAction) 45_000L else 75_000L
            val result = withTimeoutOrNull(observeWindow) {
                observations.first { (snow, bot) ->
                    !eligibleForChannel(snow, bot, snowGen, astrGen) ||
                        snow.oneBot == OneBotState.CONNECTED ||
                        snow.oneBot == OneBotState.UNCONFIGURED
                }
            }
            observationTimedOut = result == null
            val (snow, bot) = result ?: (snowLuma.value to astrBot.value)
            if (!eligibleForChannel(snow, bot, snowGen, astrGen)) return
            if (snow.oneBot == OneBotState.CONNECTED || snow.oneBot == OneBotState.UNCONFIGURED) return
            if (observationTimedOut && snow.oneBot == OneBotState.UNKNOWN) continue
            if (snow.oneBot != OneBotState.DISCONNECTED) return
        }
        synchronized(this) {
            coroutine.ensureActive()
            AutoReconnectStore.state.value = AutoReconnectStatus(layer = CHANNEL, attempt = CHANNEL_RECOVERY_DELAYS.size, exhausted = true)
        }
        ConnectionAlerts(context).notifyGiveUp(CHANNEL)
    }

    private suspend fun recoverQqOffline(initialGeneration: Long) {
        val coroutine = currentCoroutineContext()
        var snowGen = initialGeneration
        for ((index, wait) in CHANNEL_RECOVERY_DELAYS.withIndex()) {
            val pending = AutoReconnectStatus(layer = QQ_LINK, attempt = index + 1, delayMillis = wait)
            synchronized(this) {
                coroutine.ensureActive()
                AutoReconnectStore.state.value = pending
            }
            try {
                val interrupted = withTimeoutOrNull(wait) {
                    snowLuma.first { snow ->
                        !eligibleForQqOffline(snow, snowGen) || snow.qq == QqState.ONLINE
                    }
                }
                if (interrupted != null) return
                val canRetry: () -> Boolean = {
                    val snow = snowLuma.value
                    eligibleForQqOffline(snow, snowGen) && snow.qq == QqState.OFFLINE &&
                        !busy() && maintenance() == MaintenanceState.IDLE
                }
                log("QQ 持续离线（第 ${index + 1} 次），尝试重启 QQ 服务恢复")
                snowGen = restart(canRetry) ?: return
            } finally {
                AutoReconnectStore.state.compareAndSet(pending, AutoReconnectStatus())
            }
            val result = withTimeoutOrNull(75_000L) {
                snowLuma.first { snow ->
                    !eligibleForQqOffline(snow, snowGen) || snow.qq == QqState.ONLINE
                }
            }
            val snow = result ?: snowLuma.value
            if (!eligibleForQqOffline(snow, snowGen) || snow.qq == QqState.ONLINE) return
            if (snow.qq != QqState.OFFLINE) return
        }
        synchronized(this) {
            coroutine.ensureActive()
            AutoReconnectStore.state.value = AutoReconnectStatus(layer = QQ_LINK, attempt = CHANNEL_RECOVERY_DELAYS.size, exhausted = true)
        }
        ConnectionAlerts(context).notifyGiveUp(QQ_LINK)
    }

    private suspend fun waitForBridgeTransition(snowGen: Long, astrGen: Long) {
        val helper = BigFishSnowLuma(context)
        val deadline = System.currentTimeMillis() + 15_000L
        while (System.currentTimeMillis() < deadline) {
            if (!eligibleForChannel(snowLuma.value, astrBot.value, snowGen, astrGen)) return
            if (!helper.isBridgeRestarting()) return
            delay(500)
        }
    }

    fun onProcess(id: ServiceId, previous: ServiceStatus, next: ServiceStatus) {
        // Manual restarts transition the supervisors directly and may never call cancel().
        if (next.process == ProcessState.STOPPED || next.process == ProcessState.STARTING) {
            val status = AutoReconnectStore.state.value
            if (status.layer == CHANNEL || status.layer == QQ_LINK || status.layer == id.label) {
                AutoReconnectStore.state.compareAndSet(status, AutoReconnectStatus())
            }
        }
        if (previous.process in setOf(ProcessState.RUNNING, ProcessState.STARTING) && next.process == ProcessState.CRASHED) {
            log("${id.label} 进程异常退出：${next.detail}")
            ConnectionAlerts(context).notifyProcessDropout(id.label)
            if (next.detail.contains("已暂停自动重启")) {
                AutoReconnectStore.state.value = AutoReconnectStatus(layer = id.label, exhausted = true)
                ConnectionAlerts(context).notifyGiveUp(id.label)
            }
        }
        if (previous.process == ProcessState.CRASHED && next.process == ProcessState.RUNNING) {
            log("${id.label} 进程已自动恢复")
            ConnectionAlerts(context).notifyProcessRecovered(id.label)
            if (AutoReconnectStore.state.value.layer == id.label) AutoReconnectStore.state.value = AutoReconnectStatus()
        }
    }

    private fun log(message: String) {
        runCatching {
            RuntimeStore.log(context, LogCategory.MANAGER).append("${java.time.Instant.now()} auto-reconnect $message")
        }
    }

    private companion object {
        const val CHANNEL = "消息通道"
        const val QQ_LINK = "QQ 连接"
        // Give SnowLuma's built-in 5s WS reconnect and QQ's own network reconnect time to self-heal first.
        val CHANNEL_RECOVERY_DELAYS = listOf(15_000L, 30_000L, 60_000L)
    }
}
