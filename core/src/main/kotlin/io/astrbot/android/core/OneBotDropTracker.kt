package io.astrbot.android.core

/** Tracks a confirmed connection for one pair of service processes. */
class OneBotDropTracker(private val requiredConsecutiveDrops: Int = 1) {
    init {
        require(requiredConsecutiveDrops >= 1) { "requiredConsecutiveDrops must be >= 1" }
    }

    private var generation: Pair<Long, Long>? = null
    private var armed = false
    private var consecutiveDrops = 0

    fun observe(state: OneBotState, snowGeneration: Long, astrGeneration: Long, canRecover: Boolean): Boolean {
        val currentGeneration = snowGeneration to astrGeneration
        if (generation != currentGeneration) {
            generation = currentGeneration
            armed = false
            consecutiveDrops = 0
        }
        when (state) {
            OneBotState.CONNECTED -> {
                armed = true
                consecutiveDrops = 0
            }
            OneBotState.UNCONFIGURED -> {
                armed = false
                consecutiveDrops = 0
            }
            OneBotState.DISCONNECTED -> if (armed) {
                consecutiveDrops = (consecutiveDrops + 1).coerceAtMost(requiredConsecutiveDrops)
                if (consecutiveDrops >= requiredConsecutiveDrops && canRecover) {
                    armed = false
                    consecutiveDrops = 0
                    return true
                }
            }
            else -> Unit
        }
        return false
    }
}
