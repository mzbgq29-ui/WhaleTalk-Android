package io.astrbot.android.core

import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.IOException
import java.util.concurrent.TimeUnit

/** Serializes lifecycle commands; exit observers carry a generation to reject stale events. */
class ProcessSupervisor(
    private val id: ServiceId,
    private val scope: CoroutineScope,
    private val launcher: suspend () -> Process,
    private val onLog: (String) -> Unit,
    private val monotonicMillis: () -> Long = { System.nanoTime() / 1_000_000 },
    private val restartPolicy: RestartPolicy = RestartPolicy(),
    private val autoRestart: () -> Boolean = { true },
    private val expectedRestart: (Int) -> Boolean = { false },
    initialHistory: ServiceHistory = ServiceHistory(),
    private val wallClockMillis: () -> Long = System::currentTimeMillis,
    private val terminalFailure: (Int) -> String? = { null },
) {
    private sealed interface Event {
        data class Start(val reply: CompletableDeferred<Unit>, val manual: Boolean = true) : Event
        data class Stop(val reply: CompletableDeferred<Unit>) : Event
        data class Exited(val generation: Long, val exitCode: Int) : Event
        data class Retry(val generation: Long, val upstreamRequested: Boolean) : Event
        data class Observe(val generation: Long, val health: HealthState, val qq: QqState, val oneBot: OneBotState,
                           val timestamp: Long, val reply: CompletableDeferred<Boolean>) : Event
        data class Maintenance(val state: MaintenanceState, val reply: CompletableDeferred<Unit>) : Event
    }

    private val events = Channel<Event>(Channel.UNLIMITED)
    private val history = ServiceHistoryTracker(initialHistory)
    private val mutableState = MutableStateFlow(ServiceStatus(id, history = initialHistory))
    val state: StateFlow<ServiceStatus> = mutableState.asStateFlow()
    private var process: Process? = null
    private var generation = 0L
    private var maintenance = MaintenanceState.IDLE
    private var outputReader: Job? = null
    private val actor = scope.launch {
        for (event in events) {
            when (event) {
                is Event.Start -> runCatching { if (!event.reply.isCancelled) startInternal(event.manual, event.reply) }
                    .onSuccess { event.reply.complete(Unit) }.onFailure { event.reply.completeExceptionally(it) }
                is Event.Stop -> runCatching { stopInternal() }
                    .onSuccess { event.reply.complete(Unit) }.onFailure { event.reply.completeExceptionally(it) }
                is Event.Exited -> onExited(event)
                is Event.Retry -> if (event.generation == generation && mutableState.value.desiredRunning && maintenance == MaintenanceState.IDLE) {
                    if (event.upstreamRequested || autoRestart()) {
                        runCatching { startInternal(false) }.onFailure { onExited(Event.Exited(generation, -1)) }
                    } else {
                        mutableState.value = mutableState.value.copy(retryPending = false)
                        log("${id.label} 已关闭自动重连，取消待执行的重启")
                    }
                }
                is Event.Maintenance -> { maintenance = event.state; event.reply.complete(Unit) }
                is Event.Observe -> {
                    val accepted = event.generation == generation && mutableState.value.process == ProcessState.RUNNING
                    if (accepted) {
                        history.observe(event.health, event.qq, event.oneBot, event.timestamp)
                        mutableState.value = mutableState.value.copy(health = event.health, qq = event.qq,
                            oneBot = event.oneBot, checkedAtMillis = event.timestamp, history = history.history)
                    }
                    event.reply.complete(accepted)
                }
            }
        }
    }

    suspend fun start() {
        val reply = CompletableDeferred<Unit>()
        try { events.send(Event.Start(reply)); reply.await() }
        catch (cancelled: CancellationException) { reply.cancel(cancelled); throw cancelled }
    }
    suspend fun stop() { val reply = CompletableDeferred<Unit>(); events.send(Event.Stop(reply)); reply.await() }
    suspend fun setMaintenance(value: MaintenanceState) {
        val reply = CompletableDeferred<Unit>(); events.send(Event.Maintenance(value, reply)); reply.await()
    }
    suspend fun observe(expectedGeneration: Long, health: HealthState, qq: QqState = QqState.UNKNOWN, oneBot: OneBotState = OneBotState.UNKNOWN, timestamp: Long): Boolean {
        val reply = CompletableDeferred<Boolean>()
        events.send(Event.Observe(expectedGeneration, health, qq, oneBot, timestamp, reply))
        return reply.await()
    }
    suspend fun close() { stop(); events.close(); actor.join() }

    private suspend fun startInternal(manual: Boolean, reply: CompletableDeferred<Unit>? = null) {
        check(maintenance == MaintenanceState.IDLE) { "维护操作进行中" }
        if (process?.isAlive == true) return
        if (manual) restartPolicy.reset()
        generation++
        val currentGeneration = generation
        history.newProcess()
        mutableState.value = ServiceStatus(id, desiredRunning = true, process = ProcessState.STARTING,
            health = HealthState.WAITING, processGeneration = currentGeneration, history = history.history)
        val acquired = java.util.concurrent.atomic.AtomicReference<Process?>()
        val started = try { coroutineScope {
            val pending = async(Dispatchers.IO) { launcher().also { acquired.set(it) } }
            val cancellation = reply?.invokeOnCompletion { if (reply.isCancelled) pending.cancel() }
            try { pending.await().also { if (reply?.isCancelled == true) throw CancellationException("启动已取消") } }
            finally { cancellation?.dispose() }
        } }
        catch (failure: Exception) {
            acquired.getAndSet(null)?.let { orphan ->
                withContext(NonCancellable + Dispatchers.IO) {
                    orphan.destroy()
                    if (!orphan.waitFor(6, TimeUnit.SECONDS)) orphan.destroyForcibly()
                }
            }
            if (failure is CancellationException) {
                history.stopped()
                mutableState.value = ServiceStatus(id, history = history.history)
                throw failure
            }
            history.processFailed(failure.message ?: "启动失败", wallClockMillis())
            mutableState.value = mutableState.value.copy(process = ProcessState.CRASHED,
                detail = SecretRedactor.redact(failure.message ?: "启动失败"), history = history.history)
            throw failure
        }
        process = started
        mutableState.value = mutableState.value.copy(process = ProcessState.RUNNING)
        log("${id.label} 已启动")
        outputReader = scope.launch(Dispatchers.IO) {
            try {
                started.inputStream.bufferedReader().useLines { lines ->
                    lines.forEach { log(SecretRedactor.redact(it)) }
                }
            } catch (_: IOException) { /* A controlled stop can close the pipe. */ }
        }
        scope.launch(Dispatchers.IO) {
            val exitCode = started.waitFor()
            events.trySend(Event.Exited(currentGeneration, exitCode))
        }
    }

    private suspend fun stopInternal() {
        generation++ // Invalidates pending exits and retry timers before signaling the process.
        mutableState.value = mutableState.value.copy(desiredRunning = false, process = ProcessState.STOPPING)
        val stopping = process
        if (stopping != null) withContext(Dispatchers.IO) {
            stopping.destroy()
            if (!stopping.waitFor(15, TimeUnit.SECONDS)) {
                stopping.destroyForcibly()
                check(stopping.waitFor(5, TimeUnit.SECONDS)) { "服务进程未能退出" }
            }
        }
        withTimeoutOrNull(3000) { outputReader?.join() }
        outputReader?.cancel()
        outputReader = null
        process = null
        history.stopped()
        mutableState.value = ServiceStatus(id, history = history.history)
        log("${id.label} 已停止")
    }

    private fun log(message: String) {
        try {
            onLog(message)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            // Keep draining output and supervising the process when the log cannot be written.
        }
    }

    private suspend fun onExited(event: Event.Exited) {
        if (event.generation != generation || !mutableState.value.desiredRunning) return
        process = null
        val upstreamRequested = maintenance == MaintenanceState.IDLE &&
            runCatching { expectedRestart(event.exitCode) }.getOrDefault(false)
        val blocked = terminalFailure(event.exitCode)
        val retry = blocked == null && (upstreamRequested || autoRestart())
        val decision = if (retry) restartPolicy.onUnexpectedExit(monotonicMillis(), true, maintenance)
            else RestartDecision.Suppressed
        if (!upstreamRequested) {
            history.processFailed(blocked ?: "进程意外退出，代码 ${event.exitCode}", wallClockMillis())
            mutableState.value = mutableState.value.copy(process = ProcessState.CRASHED,
                health = HealthState.UNKNOWN, qq = QqState.UNKNOWN, oneBot = OneBotState.UNKNOWN,
                checkedAtMillis = null, retryPending = decision is RestartDecision.Retry, detail = blocked ?: "进程退出，代码 ${event.exitCode}", history = history.history)
        }
        if (blocked != null) {
            log("${id.label} $blocked")
            return
        }
        if (!retry) {
            log("${id.label} 已关闭自动重连，保持停止")
            return
        }
        when (decision) {
            RestartDecision.Suppressed -> Unit
            RestartDecision.Exhausted -> {
                mutableState.value = mutableState.value.copy(process = ProcessState.CRASHED,
                    health = HealthState.UNKNOWN, qq = QqState.UNKNOWN, oneBot = OneBotState.UNKNOWN,
                    checkedAtMillis = null, detail = "连续异常，已暂停自动重启")
                log("${id.label} 连续异常，暂停自动重启")
            }
            is RestartDecision.Retry -> {
                val wait = if (upstreamRequested && restartPolicy.attemptCount == 1) 500L else decision.delayMillis
                if (upstreamRequested) {
                    mutableState.value = mutableState.value.copy(process = ProcessState.STARTING, health = HealthState.WAITING,
                        qq = QqState.UNKNOWN, oneBot = OneBotState.UNKNOWN, checkedAtMillis = null, detail = "上游请求重启，正在恢复服务")
                }
                val reason = if (upstreamRequested) "上游请求重启" else "意外退出"
                log("${id.label} $reason，$wait 毫秒后尝试恢复")
                scope.launch { delay(wait); events.trySend(Event.Retry(event.generation, upstreamRequested)) }
            }
        }
    }
}
