// SPDX-License-Identifier: MIT
package io.astrbot.android.core

/**
 * Tracks persistent QQ OFFLINE observations for a SnowLuma process generation,
 * independent of whether OneBot previously reached CONNECTED.
 * Never triggers on LOGGED_OUT, VERIFICATION_REQUIRED, or UNKNOWN.
 */
class QqOfflineTracker(private val requiredConsecutiveOffline: Int = 3) {
    init {
        require(requiredConsecutiveOffline >= 1) { "requiredConsecutiveOffline must be >= 1" }
    }

    private var generation: Long? = null
    private var triggeredForGeneration = false
    private var consecutiveOffline = 0

    fun observe(state: QqState, snowGeneration: Long, canRecover: Boolean): Boolean {
        if (generation != snowGeneration) {
            generation = snowGeneration
            triggeredForGeneration = false
            consecutiveOffline = 0
        }
        when (state) {
            QqState.ONLINE -> {
                triggeredForGeneration = false
                consecutiveOffline = 0
            }
            QqState.OFFLINE -> if (!triggeredForGeneration) {
                consecutiveOffline = (consecutiveOffline + 1).coerceAtMost(requiredConsecutiveOffline)
                if (consecutiveOffline >= requiredConsecutiveOffline && canRecover) {
                    triggeredForGeneration = true
                    consecutiveOffline = 0
                    return true
                }
            }
            QqState.LOGGED_OUT, QqState.VERIFICATION_REQUIRED, QqState.UNKNOWN -> {
                consecutiveOffline = 0
            }
        }
        return false
    }

    /** Release a reservation when the recovery job ended without recovering this generation. */
    fun rearmAfterAbortedRecovery(snowGeneration: Long) {
        if (generation != snowGeneration) return
        triggeredForGeneration = false
        consecutiveOffline = 0
    }
}
