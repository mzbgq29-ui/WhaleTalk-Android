package io.astrbot.android.runtime

import io.astrbot.android.core.MaintenanceState
import io.astrbot.android.core.OneBotState
import io.astrbot.android.core.ProcessState
import io.astrbot.android.core.QqState
import io.astrbot.android.core.ServiceId
import io.astrbot.android.core.ServiceStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class AutoReconnectCoordinatorTest {
    @Before fun clearStatus() { AutoReconnectStore.state.value = AutoReconnectStatus() }

    @Test fun channelFaultStopsAfterThreeActionsDespiteOnlineSamplesAndNewAstrBotGeneration() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        repeat(100) {
            advanceTimeBy(5_000); runCurrent()
            fixture.sample()
        }
        assertEquals(3, fixture.softActions)
        assertEquals(0, fixture.fullRestarts)
        assertEquals(listOf(CHANNEL), fixture.giveUps)
        assertTrue(AutoReconnectStore.state.value.exhausted)
        fixture.automaticProcessRestart(ServiceId.ASTRBOT)
        repeat(100) { fixture.sample(); advanceTimeBy(60_000); runCurrent() }
        assertEquals(3, fixture.softActions)
        assertEquals(listOf(CHANNEL), fixture.giveUps)
        fixture.coordinator.cancel()
    }

    @Test fun qqFaultStopsAfterThreeRestartsAcrossAutomaticProcessGenerations() = runTest {
        val fixture = Fixture(this)
        fixture.triggerOffline()
        repeat(120) {
            advanceTimeBy(5_000); runCurrent()
            fixture.sample()
        }
        assertEquals(3, fixture.fullRestarts)
        assertEquals(4L, fixture.snow.value.processGeneration)
        assertEquals(listOf(QQ), fixture.giveUps)
        fixture.automaticProcessRestart(ServiceId.SNOWLUMA)
        repeat(100) { fixture.sample(); advanceTimeBy(60_000); runCurrent() }
        assertEquals(3, fixture.fullRestarts)
        assertEquals(listOf(QQ), fixture.giveUps)
        assertTrue(AutoReconnectStore.state.value.exhausted)
        fixture.coordinator.cancel()
    }

    @Test fun onlyConfirmedChannelRecoveryRearmsItsBudget() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)
        fixture.sample(qq = QqState.ONLINE)
        fixture.sample(qq = QqState.UNKNOWN)
        fixture.sample(qq = QqState.ONLINE)
        repeat(3) { fixture.sample() }
        advanceTimeBy(60_000); runCurrent()
        assertEquals(3, fixture.softActions)
        fixture.sample(oneBot = OneBotState.CONNECTED)
        fixture.triggerChannel()
        advanceTimeBy(15_000); runCurrent()
        assertEquals(4, fixture.softActions)
        assertFalse(AutoReconnectStore.state.value.exhausted)
        fixture.coordinator.cancel()
    }

    @Test fun onlyConfirmedQqOnlineRearmsCompleteRestartBudget() = runTest {
        val fixture = Fixture(this)
        fixture.triggerOffline()
        advanceTimeBy(400_000); runCurrent()
        assertEquals(3, fixture.fullRestarts)
        fixture.sample(qq = QqState.UNKNOWN, oneBot = OneBotState.CONNECTED)
        fixture.triggerOffline()
        advanceTimeBy(120_000); runCurrent()
        assertEquals(3, fixture.fullRestarts)
        fixture.sample(qq = QqState.ONLINE, oneBot = OneBotState.UNKNOWN)
        fixture.triggerOffline()
        advanceTimeBy(15_000); runCurrent()
        assertEquals(4, fixture.fullRestarts)
        fixture.coordinator.cancel()
    }

    @Test fun explicitManualRetryRearmsAnExhaustedBudget() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)
        fixture.coordinator.cancel()
        fixture.coordinator.cancel()
        fixture.triggerChannel()
        advanceTimeBy(15_000); runCurrent()
        assertEquals(4, fixture.softActions)
        assertFalse(AutoReconnectStore.state.value.exhausted)
        fixture.coordinator.cancel()
    }

    @Test fun exhaustedQqBudgetCannotBeBypassedThroughChannelRecovery() = runTest {
        val fixture = Fixture(this)
        fixture.triggerOffline()
        advanceTimeBy(400_000); runCurrent()
        assertEquals(3, fixture.fullRestarts)
        // UNKNOWN preserves the QQ fault. CONNECTED only rearms the channel budget.
        fixture.sample(qq = QqState.UNKNOWN, oneBot = OneBotState.CONNECTED)
        fixture.triggerChannel(qq = QqState.UNKNOWN)
        runCurrent()
        fixture.sample(qq = QqState.OFFLINE)
        advanceTimeBy(15_000); runCurrent()
        assertEquals(3, fixture.fullRestarts)
        assertEquals(0, fixture.softActions)
        assertEquals(listOf(QQ), fixture.giveUps)
        assertEquals(AutoReconnectStatus(layer = QQ, attempt = 3, exhausted = true), AutoReconnectStore.state.value)
        fixture.coordinator.cancel()
    }

    @Test fun channelAndOfflineRecoveryShareTheSameCompleteRestartAllowance() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        runCurrent()
        fixture.sample(qq = QqState.OFFLINE)
        advanceTimeBy(15_000); runCurrent()
        assertEquals(1, fixture.fullRestarts)
        // Leaving the channel unconfigured ends its job but does not confirm that QQ recovered.
        fixture.sample(oneBot = OneBotState.UNCONFIGURED)
        runCurrent()
        fixture.triggerOffline()
        advanceTimeBy(400_000); runCurrent()
        assertEquals(3, fixture.fullRestarts)
        assertEquals(0, fixture.softActions)
        assertEquals(listOf(QQ), fixture.giveUps)
        fixture.coordinator.cancel()
    }

    @Test fun channelFullRestartGuardRejectsQqThatBecameOnlineAfterAdmission() = runTest {
        assertQqChangeBlocksRestart(channel = true, next = QqState.ONLINE)
    }

    @Test fun channelFullRestartGuardRejectsUnknownQqAfterAdmission() = runTest {
        assertQqChangeBlocksRestart(channel = true, next = QqState.UNKNOWN)
    }

    @Test fun offlineFullRestartGuardRejectsQqThatBecameOnlineAfterAdmission() = runTest {
        assertQqChangeBlocksRestart(channel = false, next = QqState.ONLINE)
    }

    @Test fun offlineFullRestartGuardRejectsUnknownQqAfterAdmission() = runTest {
        assertQqChangeBlocksRestart(channel = false, next = QqState.UNKNOWN)
    }

    @Test fun fullRestartGuardAlsoRejectsLoginAndVerificationGates() = runTest {
        for (channel in listOf(false, true)) for (next in listOf(QqState.LOGGED_OUT, QqState.VERIFICATION_REQUIRED)) {
            assertQqChangeBlocksRestart(channel, next)
        }
    }

    private suspend fun TestScope.assertQqChangeBlocksRestart(channel: Boolean, next: QqState) {
        val fixture = Fixture(this)
        val admitted = CompletableDeferred<Unit>()
        val stopBarrier = CompletableDeferred<Unit>()
        var safetyGuard: (() -> Boolean)? = null
        fixture.beforeFullRestart = { guard ->
            // First call models admission under the command mutex. The command then owns busy.
            assertTrue(guard())
            fixture.busy = true
            assertTrue(guard())
            safetyGuard = guard
            admitted.complete(Unit)
            stopBarrier.await()
        }
        if (channel) {
            fixture.triggerChannel()
            runCurrent()
            fixture.sample(qq = QqState.OFFLINE)
        } else fixture.triggerOffline()
        advanceTimeBy(15_000); runCurrent()
        assertTrue(admitted.isCompleted)
        // The fresh health value precedes onObservation, so epoch resets cannot mask a missing QQ check.
        fixture.snow.value = fixture.snow.value.copy(qq = next)
        assertFalse(checkNotNull(safetyGuard).invoke())
        stopBarrier.complete(Unit)
        runCurrent()
        assertEquals(0, fixture.fullRestarts)
        assertEquals(0, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun lateCompletionAfterRecoveryCannotClearANewCyclesPendingStatus() = runTest {
        assertLateCompletionIsIgnored(manualReset = false)
    }

    @Test fun repeatedManualStopAndStartRearmBudgetAndInvalidateOldGuard() = runTest {
        assertLateCompletionIsIgnored(manualReset = true)
    }

    private suspend fun TestScope.assertLateCompletionIsIgnored(manualReset: Boolean) {
        val fixture = Fixture(this)
        val entered = CompletableDeferred<Unit>()
        val finishOldAction = CompletableDeferred<Unit>()
        var oldGuard: (() -> Boolean)? = null
        fixture.beforeBridgeRestart = { guard ->
            oldGuard = guard
            entered.complete(Unit)
            // Model a command awaiting non-cancellable owned-process cleanup.
            withContext(NonCancellable) { finishOldAction.await() }
        }
        fixture.triggerChannel()
        advanceTimeBy(15_000); runCurrent()
        assertTrue(entered.isCompleted)
        assertTrue(checkNotNull(oldGuard).invoke())
        if (manualReset) {
            fixture.coordinator.cancel() // RuntimeService receives Stop.
            fixture.coordinator.cancel() // execute(Stop), then execute(Start), may repeat this safely.
            fixture.coordinator.cancel()
        } else fixture.sample(oneBot = OneBotState.CONNECTED)
        assertFalse(checkNotNull(oldGuard).invoke())
        fixture.beforeBridgeRestart = {}
        fixture.triggerChannel()
        runCurrent()
        val pending = AutoReconnectStatus(layer = CHANNEL, attempt = 1, delayMillis = 15_000)
        assertEquals(pending, AutoReconnectStore.state.value)
        finishOldAction.complete(Unit)
        runCurrent()
        assertEquals(pending, AutoReconnectStore.state.value)
        advanceTimeBy(15_000); runCurrent()
        assertEquals(1, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun busyAdmissionDoesNotSpendRecoveryBudget() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        runCurrent()
        fixture.busy = true
        advanceTimeBy(15_000); runCurrent()
        assertEquals(0, fixture.softActions)
        fixture.busy = false
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)
        assertEquals(listOf(CHANNEL), fixture.giveUps)
        fixture.coordinator.cancel()
    }

    @Test fun abortedQqRecoveryRearmsAfterBusyAdmission() = runTest {
        val fixture = Fixture(this)
        fixture.triggerOffline()
        runCurrent()
        fixture.busy = true
        advanceTimeBy(15_000); runCurrent()
        assertEquals(0, fixture.fullRestarts)
        fixture.busy = false
        fixture.triggerOffline()
        advanceTimeBy(15_000); runCurrent()
        assertEquals(1, fixture.fullRestarts)
        fixture.coordinator.cancel()
    }

    @Test fun onlineUnknownEscalatesToSoftChannelRecoveryWithoutRestartingQq() = runTest {
        val fixture = Fixture(this)
        repeat(6) { fixture.sample(qq = QqState.ONLINE, oneBot = OneBotState.UNKNOWN) }
        runCurrent()
        advanceTimeBy(15_000); runCurrent()
        assertEquals(0, fixture.fullRestarts)
        assertEquals(1, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun onlineUnknownAbortCanTriggerAgainAfterBusyClears() = runTest {
        val fixture = Fixture(this)
        repeat(6) { fixture.sample(qq = QqState.ONLINE, oneBot = OneBotState.UNKNOWN) }
        runCurrent()
        fixture.busy = true
        advanceTimeBy(15_000); runCurrent()
        assertEquals(0, fixture.softActions)
        fixture.busy = false
        fixture.sample(qq = QqState.ONLINE, oneBot = OneBotState.UNKNOWN)
        advanceTimeBy(15_000); runCurrent()
        assertEquals(1, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun exhaustedBudgetRearmsAfterCooldownButOnlyTwice() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)
        fixture.clockMillis = 15 * 60_000L + 1
        fixture.coordinator.onNetworkValidated()
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(6, fixture.softActions)
        fixture.clockMillis = 30 * 60_000L + 2
        fixture.coordinator.onNetworkValidated()
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(9, fixture.softActions)
        fixture.clockMillis = 60 * 60_000L
        fixture.coordinator.onNetworkValidated()
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(9, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun sameNetworkLongCooldownRearmsBudgetAtMostTwice() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)

        fixture.clockMillis = 15 * 60_000L + 1
        fixture.sample(oneBot = OneBotState.DISCONNECTED) // no network transition callback
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(6, fixture.softActions)

        fixture.clockMillis = 30 * 60_000L + 2
        fixture.sample(oneBot = OneBotState.DISCONNECTED)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(9, fixture.softActions)

        fixture.clockMillis = 60 * 60_000L
        fixture.sample(oneBot = OneBotState.DISCONNECTED)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(9, fixture.softActions)
        fixture.coordinator.cancel()
    }

    @Test fun confirmedChannelRecoveryResetsNetworkRearmAllowance() = runTest {
        val fixture = Fixture(this)
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(3, fixture.softActions)

        fixture.clockMillis = 15 * 60_000L
        fixture.sample(oneBot = OneBotState.DISCONNECTED) // same-network long-cooldown rearm
        fixture.sample(oneBot = OneBotState.CONNECTED) // confirmed recovery clears the rearm history

        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(6, fixture.softActions)
        fixture.clockMillis += 120_000L
        fixture.coordinator.onNetworkValidated()
        fixture.triggerChannel()
        advanceTimeBy(300_000); runCurrent()
        assertEquals(9, fixture.softActions)
        fixture.coordinator.cancel()
    }

    private class Fixture(scope: CoroutineScope) {
        val astr = MutableStateFlow(running(ServiceId.ASTRBOT))
        val snow = MutableStateFlow(running(ServiceId.SNOWLUMA).copy(qq = QqState.ONLINE, oneBot = OneBotState.DISCONNECTED))
        var busy = false
        var fullRestarts = 0
        var softActions = 0
        var clockMillis = 0L
        val giveUps = mutableListOf<String>()
        var beforeFullRestart: suspend (() -> Boolean) -> Unit = {}
        var beforeBridgeRestart: suspend (() -> Boolean) -> Unit = {}
        val coordinator = AutoReconnectCoordinator(
            scope = scope, astrBot = astr, snowLuma = snow,
            restart = { guard ->
                beforeFullRestart(guard)
                if (!guard()) null else {
                    fullRestarts++
                    restartProcess(snow)
                    snow.value.processGeneration
                }
            },
            restartBridge = { guard ->
                beforeBridgeRestart(guard)
                if (!guard()) false else { softActions++; true }
            },
            restartAstrBot = { guard ->
                if (!guard()) null else {
                    softActions++
                    restartProcess(astr)
                    astr.value.processGeneration
                }
            },
            desired = { true }, maintenance = { MaintenanceState.IDLE }, busy = { busy }, enabled = { true },
            notifyGiveUp = { giveUps.add(it) },
            clockMillis = { clockMillis },
        )

        private fun restartProcess(state: MutableStateFlow<ServiceStatus>) {
            val previous = state.value
            val starting = previous.copy(process = ProcessState.STARTING, processGeneration = previous.processGeneration + 1)
            state.value = starting
            coordinator.onProcess(previous.id, previous, starting)
            val next = starting.copy(process = ProcessState.RUNNING)
            state.value = next
            coordinator.onProcess(previous.id, starting, next)
            sample()
        }

        fun automaticProcessRestart(id: ServiceId) { restartProcess(if (id == ServiceId.SNOWLUMA) snow else astr) }

        fun sample(qq: QqState = snow.value.qq, oneBot: OneBotState = snow.value.oneBot) {
            snow.value = snow.value.copy(qq = qq, oneBot = oneBot)
            coordinator.onObservation(qq, oneBot, snow.value.processGeneration, astr.value.processGeneration)
        }

        fun triggerChannel(qq: QqState = QqState.ONLINE) { repeat(3) { sample(qq, OneBotState.DISCONNECTED) } }
        fun triggerOffline() { repeat(3) { sample(QqState.OFFLINE, OneBotState.DISCONNECTED) } }
    }

    companion object {
        private const val CHANNEL = "消息通道"
        private const val QQ = "QQ 连接"
        private fun running(id: ServiceId) = ServiceStatus(id, desiredRunning = true, process = ProcessState.RUNNING, processGeneration = 1)
    }
}
