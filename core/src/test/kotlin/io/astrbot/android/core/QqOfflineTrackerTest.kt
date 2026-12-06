package io.astrbot.android.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class QqOfflineTrackerTest {
    @Test fun triggersAfterThreeConsecutiveOfflineSamplesWithoutPriorOneBotConnection() {
        val tracker = QqOfflineTracker(requiredConsecutiveOffline = 3)
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertTrue(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        // One-shot per drop until ONLINE or new generation.
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.ONLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertTrue(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
    }

    @Test fun resetsStreakOnUnknownLoggedOutAndGenerationChange() {
        val tracker = QqOfflineTracker(requiredConsecutiveOffline = 3)
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.UNKNOWN, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.LOGGED_OUT, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.VERIFICATION_REQUIRED, snowGeneration = 1, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 2, canRecover = true))
        assertFalse(tracker.observe(QqState.OFFLINE, snowGeneration = 2, canRecover = true))
        assertTrue(tracker.observe(QqState.OFFLINE, snowGeneration = 2, canRecover = true))
    }
}
