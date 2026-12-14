// SPDX-License-Identifier: MIT
package io.astrbot.android

import io.astrbot.android.StudioAction.*
import io.astrbot.android.core.*
import io.astrbot.android.runtime.AutoReconnectStatus
import org.junit.Assert.*
import org.junit.Test

class StudioControlStateTest {
    private val stopped = ServiceStatus(ServiceId.ASTRBOT)
    private val idleQq = ServiceStatus(ServiceId.SNOWLUMA)
    private val ready = stopped.copy(desiredRunning = true, process = ProcessState.RUNNING, health = HealthState.AVAILABLE)
    private val online = ready.copy(id = ServiceId.SNOWLUMA, qq = QqState.ONLINE, oneBot = OneBotState.CONNECTED)
    private fun controls(
        bot: ServiceStatus = ready, qq: ServiceStatus = online, loaded: Boolean = true, prepared: Boolean = true,
        configured: Boolean = true, owner: Boolean = true, pending: Boolean = false, chat: Boolean = false,
        reconnect: AutoReconnectStatus = AutoReconnectStatus(),
    ) = studioControls(bot, qq, loaded, prepared, configured, owner, pending, chat, reconnect)

    @Test fun setupAndPendingChangesTakePrecedenceOverStart() {
        for ((state, expected) in listOf(controls(loaded = false) to WAIT,
            controls(prepared = false) to SETUP, controls(configured = false) to RESUME,
            controls(stopped, idleQq, pending = true) to REVIEW,
            controls(configured = false, pending = true) to REVIEW)) {
            assertEquals(expected, state.home)
            assertEquals(expected, state.management)
        }
    }

    @Test fun offersOnlyTheMissingServiceAndRespectsLocalOnly() {
        assertEquals(START_BOTH, controls(stopped, idleQq).home)
        assertFalse(controls(stopped, idleQq).active)
        assertEquals(START_LOCAL, controls(stopped, idleQq, owner = false).management)
        assertEquals("可选", controls(stopped, idleQq, owner = false).connection.text)
        assertEquals(START_LOCAL, controls(bot = stopped).management)
        assertEquals(START_QQ, controls(qq = idleQq).management)
        assertEquals(STOP, controls(qq = idleQq, owner = false).management)
        assertEquals(TRY_CHAT, controls(qq = idleQq).home)
        assertEquals(CHAT, controls(chat = true).home)
    }

    @Test fun accountAloneNeverMeansMessagesCanReachTheBot() {
        val ok = controls()
        assertEquals(StudioBadgeTone.OK, ok.connection.tone)
        assertEquals("QQ 在线", ok.summary.text)
        assertEquals(STOP, ok.management)
        assertFalse(ok.showHelp)
        for (route in OneBotState.entries - OneBotState.CONNECTED) {
            val state = controls(qq = online.copy(oneBot = route))
            assertNotEquals("QQ 在线", state.summary.text)
            assertNotEquals(StudioBadgeTone.OK, state.connection.tone)
            assertTrue(state.showHelp)
        }
        assertEquals(FIX, controls(qq = online.copy(oneBot = OneBotState.DISCONNECTED)).management)
        assertEquals("等待引擎", controls(bot = stopped).connection.text)
    }

    @Test fun ignoresOldObservationsDuringReconciliationAndHealthChanges() {
        val old = listOf(online.awaitingReconciliation(), online.copy(process = ProcessState.STARTING),
            online.copy(process = ProcessState.STOPPING), online.copy(process = ProcessState.STOPPED),
            online.copy(process = ProcessState.CRASHED), online.copy(health = HealthState.RECHECKING),
            online.copy(health = HealthState.UNRESPONSIVE), online.copy(health = HealthState.DISABLED))
        for (service in old) {
            assertFalse(service.signedIn)
            assertNotEquals("QQ 在线", controls(qq = service).summary.text)
            assertNotEquals("QQ 在线", controls(bot = service.copy(id = ServiceId.ASTRBOT)).summary.text)
        }
        assertEquals(PROGRESS, controls(bot = ready.copy(health = HealthState.RECHECKING)).home)
    }

    @Test fun guidesLoginAndVerificationWithoutHidingLocalChat() {
        for ((qq, expected) in listOf(QqState.VERIFICATION_REQUIRED to VERIFY, QqState.LOGGED_OUT to LOGIN,
            QqState.OFFLINE to LOGIN, QqState.UNKNOWN to PROGRESS)) {
            val state = controls(qq = online.copy(qq = qq), chat = true)
            assertEquals(expected, state.management)
            assertEquals(CHAT, state.home)
            assertTrue(state.showHelp)
        }
    }

    @Test fun restartBackoffIsDifferentFromTerminalFailure() {
        val crashed = ready.copy(process = ProcessState.CRASHED)
        val waiting = controls(bot = crashed.copy(retryPending = true))
        assertEquals("等待重启", waiting.engine.text)
        assertEquals(PROGRESS, waiting.management)
        assertTrue(waiting.active)
        assertEquals(FIX, controls(bot = crashed).home)
        assertEquals(FIX, controls(bot = ready.copy(health = HealthState.UNRESPONSIVE)).management)
        assertEquals(PROGRESS, controls(bot = ready.copy(process = ProcessState.STOPPING)).home)
    }

    @Test fun reconnectDelaysDoNotAskForAnotherLogin() {
        val offline = online.copy(qq = QqState.OFFLINE)
        val paused = AutoReconnectStatus(exhausted = true)
        val backoff = controls(qq = offline, reconnect = AutoReconnectStatus(attempt = 2, delayMillis = 5000))
        assertEquals("等待重连", backoff.connection.text)
        assertEquals(PROGRESS, backoff.management)
        assertEquals(FIX, controls(qq = offline, reconnect = paused).management)
        assertEquals("QQ 在线", controls(reconnect = paused).summary.text)
        assertEquals("未启动", controls(stopped, idleQq, reconnect = paused).summary.text)
    }
}
