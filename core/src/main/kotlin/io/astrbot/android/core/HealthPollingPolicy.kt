package io.astrbot.android.core

data class HealthPollingInput(
    val process: ProcessState,
    val health: HealthState,
    val generation: Long,
    val visible: Boolean,
    val maintenance: MaintenanceState,
    val degraded: Boolean = false,
)

/** Deadlines follow the last completed probe, so unrelated state emissions cannot postpone it. */
object HealthPollingPolicy {
    fun delayMillis(input: HealthPollingInput, lastGeneration: Long?, completedAtMillis: Long?, nowMillis: Long,
                    waitingSinceMillis: Long? = null): Long? {
        if (input.process != ProcessState.RUNNING) return null
        if (completedAtMillis == null || lastGeneration != input.generation) return 0
        val stable = input.health in setOf(HealthState.AVAILABLE, HealthState.DISABLED)
        val interval = when {
            // Fast local checks only during startup. Back off on slow devices and stuck launches.
            input.health == HealthState.WAITING -> when ((nowMillis - (waitingSinceMillis ?: nowMillis)).coerceAtLeast(0)) {
                in 0L until 30_000L -> 250L
                in 30_000L until 90_000L -> 500L
                else -> 1_000L
            }
            input.visible || input.maintenance != MaintenanceState.IDLE || !stable -> 5_000L
            input.degraded -> 10_000L
            else -> 30_000L
        }
        return (interval - (nowMillis - completedAtMillis).coerceAtLeast(0)).coerceAtLeast(0)
    }
}
