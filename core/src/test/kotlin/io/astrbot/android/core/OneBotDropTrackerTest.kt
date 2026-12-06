package io.astrbot.android.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OneBotDropTrackerTest {
    @Test fun confirmedDropSurvivesAnUnknownSampleAndBusyRuntime() {
        val tracker = OneBotDropTracker()
        assertFalse(tracker.observe(OneBotState.CONNECTED, 1, 2, canRecover = false))
        assertFalse(tracker.observe(OneBotState.UNKNOWN, 1, 2, canRecover = false))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = false))
        assertTrue(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
    }

    @Test fun changingEitherProcessOrDisablingTheChannelClearsPreviousConnection() {
        val tracker = OneBotDropTracker()
        tracker.observe(OneBotState.CONNECTED, 1, 2, canRecover = false)
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 3, canRecover = true))
        tracker.observe(OneBotState.CONNECTED, 1, 3, canRecover = false)
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 2, 3, canRecover = true))
        tracker.observe(OneBotState.CONNECTED, 2, 3, canRecover = false)
        tracker.observe(OneBotState.UNCONFIGURED, 2, 3, canRecover = false)
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 2, 3, canRecover = true))
    }

    @Test fun consecutiveDropThresholdIgnoresTransientBlipsAndResetsOnReconnectOrUnknown() {
        val tracker = OneBotDropTracker(requiredConsecutiveDrops = 3)
        assertFalse(tracker.observe(OneBotState.CONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        // Non-consecutive UNKNOWN resets drop streak while keeping armed.
        assertFalse(tracker.observe(OneBotState.UNKNOWN, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        // Self-healing before threshold must reset the drop counter.
        assertFalse(tracker.observe(OneBotState.CONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertTrue(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 2, canRecover = true))
    }

    @Test fun recoversFreshAstrBotGenerationWhenQqIsAlreadyOnline() {
        val tracker = OneBotDropTracker(requiredConsecutiveDrops = 3)
        // New AstrBot generation never saw CONNECTED, but QQ is confirmed ONLINE.
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 5, canRecover = true, qqOnline = true))
        assertFalse(tracker.observe(OneBotState.DISCONNECTED, 1, 5, canRecover = true, qqOnline = true))
        assertTrue(tracker.observe(OneBotState.DISCONNECTED, 1, 5, canRecover = true, qqOnline = true))
    }
}
