// SPDX-License-Identifier: MIT
package io.astrbot.android.core

import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** A single shared wait. A new observation wakes the caller without a polling delay. */
object StartupReadiness {
    suspend fun await(
        states: List<StateFlow<ServiceStatus>>,
        validate: (ServiceStatus) -> Boolean,
        onWaiting: (List<ServiceId>) -> Unit,
    ) {
        if (states.isEmpty()) return
        val changes = combine(states) { values -> values.toList() }
        while (true) {
            val current = states.map { it.value }
            val pending = current.filter { status ->
                !validate(status) || status.process != ProcessState.RUNNING || status.health != HealthState.AVAILABLE
            }
            if (pending.isEmpty()) return
            onWaiting(pending.map { it.id })
            // The timer only refreshes elapsed time and non-flow state such as a migration record.
            withTimeoutOrNull(1_000L) { changes.first { it != current } }
        }
    }
}
