// SPDX-License-Identifier: MIT
package io.astrbot.android.core

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Test

class StartupReadinessTest {
    private val starting = HealthPollingInput(ProcessState.RUNNING, HealthState.WAITING, 3, false, MaintenanceState.IDLE)

    @Test fun earlyChecksBackOffAndStableBackgroundChecksRemainInfrequent() {
        fun interval(at: Long, input: HealthPollingInput = starting) =
            HealthPollingPolicy.delayMillis(input, 3, at, at, 0L)
        assertEquals(250L, interval(0))
        assertEquals(500L, interval(30_000))
        assertEquals(1_000L, interval(90_000))
        val ready = starting.copy(health = HealthState.AVAILABLE)
        assertEquals(30_000L, interval(300_000, ready))
        assertEquals(5_000L, interval(300_000, ready.copy(visible = true)))
        assertEquals(10_000L, interval(300_000, ready.copy(degraded = true)))
        assertEquals(0L, HealthPollingPolicy.delayMillis(starting, 2, 0, 100, 0))
        assertEquals(50L, HealthPollingPolicy.delayMillis(starting, 3, 0, 200, 0))
        assertNull(interval(0, starting.copy(process = ProcessState.STOPPED)))
    }

    @Test fun independentServicesFinishInEitherOrderAndRecheckingDoesNotPass() = runBlocking<Unit> {
        for (first in ServiceId.entries) {
            val second = ServiceId.entries.single { it != first }
            val states = ServiceId.entries.associateWith {
                MutableStateFlow(ServiceStatus(it, true, ProcessState.RUNNING, HealthState.WAITING))
            }
            val waits = mutableListOf<List<ServiceId>>()
            withTimeout(2_000) {
                StartupReadiness.await(states.values.toList(), { it.desiredRunning }) { pending ->
                    waits += pending
                    val flow = states.getValue(if (waits.size == 1) first else second)
                    flow.value = flow.value.copy(health = if (waits.size == 2) HealthState.RECHECKING else HealthState.AVAILABLE)
                }
            }
            assertEquals(listOf(ServiceId.entries.toList(), listOf(second), listOf(second)), waits)
        }
    }

    @Test fun readinessAlsoRequiresSuccessfulMigration() = runBlocking<Unit> {
        val state = MutableStateFlow(ServiceStatus(ServiceId.ASTRBOT, true, ProcessState.RUNNING, HealthState.AVAILABLE))
        var checked = false
        StartupReadiness.await(listOf(state), { checked }) {
            checked = true
            state.value = state.value.copy(checkedAtMillis = 10L)
        }
        assertTrue(checked)
    }
}
