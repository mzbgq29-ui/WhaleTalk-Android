package io.astrbot.android.runtime

import android.content.Context

import io.astrbot.android.core.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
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
 * Schedules bounded recovery after a confirmed OneBot drop.
 * When QQ is still ONLINE, prefers restarting only the SnowLuma bridge or AstrBot
 * so an active QQ login session is never terminated unnecessarily.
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
    private var job: Job? = null
    private val observations = combine(snowLuma, astrBot, ::Pair)
    // Require 3 consecutive DISCONNECTED observations so Doze wakeups or 5s WS self-reconnects never trigger restarts.
    private val channelDrop = OneBotDropTracker(requiredConsecutiveDrops = 3)

    @Synchronized fun cancel() {
        job?.cancel()
        AutoReconnectStore.state.value = AutoReconnectStatus()
    }

    @Synchronized fun onChannel(next: OneBotState, snowGeneration: Long, astrGeneration: Long) {
        val canRecover = next == OneBotState.DISCONNECTED && job?.isActive != true &&
            !busy() && maintenance() == MaintenanceState.IDLE &&
            eligible(snowLuma.value, astrBot.value, snowGeneration, astrGeneration)
        if (channelDrop.observe(next, snowGeneration, astrGeneration, canRecover)) {
            job = scope.launch { recover(snowGeneration, astrGeneration) }
        }
        if (next == OneBotState.CONNECTED) {
            val status = AutoReconnectStore.state.value
            if (status.layer == CHANNEL) AutoReconnectStore.state.compareAndSet(status, AutoReconnectStatus())
        }
    }

    private fun eligible(snow: ServiceStatus, bot: ServiceStatus, snowGeneration: Long, astrGeneration: Long): Boolean =
        snow.process == ProcessState.RUNNING && snow.processGeneration == snowGeneration &&
            bot.process == ProcessState.RUNNING && bot.processGeneration == astrGeneration &&
            snow.qq !in setOf(QqState.LOGGED_OUT, QqState.VERIFICATION_REQUIRED) &&
            AutoReconnectSettings(context).enabled() && desired()

    private suspend fun recover(initialGeneration: Long, initialAstrGeneration: Long) {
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
            var qqOnlineBeforeAction = false
            try {
                val interrupted = withTimeoutOrNull(wait) {
                    observations.first { (snow, bot) ->
                        !eligible(snow, bot, snowGen, astrGen) || snow.oneBot == OneBotState.CONNECTED
                    }
                }
                if (interrupted != null) return
                val canRetry: () -> Boolean = {
                    val snow = snowLuma.value
                    val canRetryChannel = snow.oneBot == OneBotState.DISCONNECTED ||
                        (observationTimedOut && snow.oneBot == OneBotState.UNKNOWN)
                    eligible(snow, astrBot.value, snowGen, astrGen) &&
                        canRetryChannel && !busy() && maintenance() == MaintenanceState.IDLE
                }
                qqOnlineBeforeAction = snowLuma.value.qq == QqState.ONLINE
                if (qqOnlineBeforeAction) {
                    // QQ itself is healthy and online: never kill the QQ process.
                    // Alternate soft SnowLuma bridge restart and AstrBot restart to heal the local WS link.
                    if (index == 1) {
                        log("OneBot 持续断开但 QQ 仍在线，优先重启 AstrBot 恢复消息通道（保持 QQ 在线）")
                        val nextAstrGen = restartAstrBot(canRetry) ?: return
                        astrGen = nextAstrGen
                    } else {
                        log("OneBot 持续断开但 QQ 仍在线，仅重启 SnowLuma 桥接进程（保持 QQ 在线）")
                        if (!restartBridge(canRetry)) return
                    }
                } else {
                    log("OneBot 持续断开且 QQ 非在线状态（${snowLuma.value.qq.name}），尝试重启 QQ 服务恢复")
                    snowGen = restart(canRetry) ?: return
                }
            } finally {
                AutoReconnectStore.state.compareAndSet(pending, AutoReconnectStatus())
            }
            // Wait for fresh evidence after recovery before escalating to the next attempt.
            val observeWindow = if (qqOnlineBeforeAction) 45_000L else 75_000L
            val result = withTimeoutOrNull(observeWindow) {
                observations.first { (snow, bot) ->
                    !eligible(snow, bot, snowGen, astrGen) ||
                        snow.oneBot == OneBotState.CONNECTED ||
                        snow.oneBot == OneBotState.UNCONFIGURED
                }
            }
            observationTimedOut = result == null
            val (snow, bot) = result ?: (snowLuma.value to astrBot.value)
            if (!eligible(snow, bot, snowGen, astrGen)) return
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

    fun onProcess(id: ServiceId, previous: ServiceStatus, next: ServiceStatus) {
        // Manual restarts transition the supervisors directly and may never call cancel().
        if (next.process == ProcessState.STOPPED || next.process == ProcessState.STARTING) {
            val status = AutoReconnectStore.state.value
            if (status.layer == CHANNEL || status.layer == id.label) {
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
        // Give SnowLuma's built-in 5s WS reconnect and QQ's own network reconnect time to self-heal first.
        val CHANNEL_RECOVERY_DELAYS = listOf(15_000L, 30_000L, 60_000L)
    }
}
