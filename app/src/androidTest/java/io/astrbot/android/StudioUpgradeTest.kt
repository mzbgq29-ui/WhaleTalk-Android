// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.ui.test.*
import io.astrbot.android.core.*
import io.astrbot.android.runtime.RuntimeStore
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.rules.RuleChain
import java.io.File

/** Existing configuration, first launch of the version with the tutorial. Never starts a service. */
class StudioUpgradeTest {
    private val ui = createAndroidComposeRule<BigFishStudioActivity>()
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
    private val prefs get() = context.getSharedPreferences("bigfish-ui", 0)
    private val summary get() = File(context.filesDir, "persistent/manager/bigfish-setup.json")
    private val saved = """{"owner":"100001","endpoint":"https://example.org/v1","model":"offline-upgrade"}"""

    @get:Rule val chain: RuleChain = RuleChain.outerRule(object : ExternalResource() {
        override fun before() {
            check(context.packageName.endsWith(".uicheck"))
            check(!summary.exists() && !prefs.contains("guide_finished"))
            summary.parentFile!!.mkdirs()
            summary.writeText(saved)
            val root = File(context.filesDir, "runtime-data/ubuntu")
            for (file in listOf(".astrbot-bootstrap.json", "var/lib/bigfish/runtime-components.json",
                "opt/astrbot/main.py", "opt/astrbot-venv/pyvenv.cfg")) {
                File(root, file).apply { parentFile!!.mkdirs(); writeText("{}") }
            }
        }
    }).around(ui)

    private fun await(text: String) {
        try {
            ui.waitUntil(15_000) { ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }
        } catch (timeout: ComposeTimeoutException) {
            ui.captureStudioPreview("timeout")
            throw AssertionError("Missing text: $text", timeout)
        }
    }

    @Test fun existingOwnerAndModelSurviveFirstVisit() {
        await("欢迎来到鲸语")
        ui.onNodeWithText("运行").assertDoesNotExist()
        for ((action, result) in listOf("下一步" to "连接你的模型", "下一步" to "试着打个招呼",
            "试发「你好」" to "你好呀！今天有什么想分享的？", "下一步" to "想在 QQ 上聊？", "进入鲸语" to "启动机器人和 QQ")) {
            ui.waitUntil(15_000) { ui.onAllNodes(hasText(action) and isEnabled()).fetchSemanticsNodes().isNotEmpty() }
            ui.onNodeWithText(action).performClick()
            await(result)
        }
        ui.onNodeWithText("offline-upgrade").assertExists()
        ui.onNodeWithText("只启动本机对话").assertIsEnabled()
        assertTrue(prefs.getBoolean("guide_finished", false))
        ui.activityRule.scenario.recreate()
        await("启动机器人和 QQ")
        ui.onNodeWithText("鲸语  ·  新手引导").assertDoesNotExist()
        ui.captureStudioPreview("13-configured-home")
        ui.managementTab().assertIsDisplayed().performClick()
        await("思考引擎")
        ui.managementTab().assertIsSelected()
        ui.onNodeWithText("启动机器人和 QQ").assertIsEnabled().assertHasClickAction()
        ui.captureStudioPreview("14-configured-management")
        ui.assertDefaultShortcutsVisible()
        ui.onNodeWithText("思考引擎").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("QQ 连接").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("思考引擎").performClick()
        await("资源用量")
        ui.captureStudioPreview("15-configured-services")
        ui.runOnIdle { ui.activity.onBackPressedDispatcher.onBackPressed() }
        await("常用入口")
        ui.onNodeWithText("编辑").performScrollTo().performClick()
        await("编辑常用入口")
        ui.onNode(hasText("回复规则") and isToggleable()).performScrollTo().assertIsOn().performClick()
        ui.onNode(hasText("知识库") and isToggleable()).performScrollTo().assertIsOff().performClick()
        ui.onNodeWithText("保存").performClick()
        ui.waitForIdle()
        assertEquals("MODEL,PERSONA_LIBRARY,PLUGINS,KNOWLEDGE", prefs.getString(SHORTCUT_PREF, null))
        ui.activityRule.scenario.recreate()
        await("常用入口")
        ui.onNodeWithText("知识库").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("回复规则").assertExists()
        ui.captureStudioPreview("16-shortcuts")
        ui.onNodeWithText("编辑").performScrollTo().performClick()
        await("编辑常用入口")
        ui.onNodeWithText("恢复默认").performScrollTo().performClick()
        ui.onNodeWithText("保存").performClick()
        ui.waitForIdle()
        assertEquals(encodeShortcuts(defaultShortcuts), prefs.getString(SHORTCUT_PREF, null))

        // Render a working engine and a signed-in account with an interrupted channel.
        // This isolated UI fixture never starts QQ or sends a runtime command.
        val previous = RuntimeStore.state.value
        val engine = ServiceStatus(ServiceId.ASTRBOT, true, ProcessState.RUNNING, HealthState.AVAILABLE)
        val account = engine.copy(id = ServiceId.SNOWLUMA, qq = QqState.ONLINE, oneBot = OneBotState.DISCONNECTED)
        fun show(qq: ServiceStatus) = ui.runOnIdle {
            RuntimeStore.state.value = previous.copy(services = mapOf(engine.id to engine, qq.id to qq))
        }
        try {
            show(account)
            await("通道断开")
            ui.onNodeWithText("快速排障").assertIsEnabled()
            ui.onNodeWithText("思考引擎").performScrollTo().assertIsDisplayed()
            ui.captureStudioPreview("17-channel-interrupted")
            show(account.copy(oneBot = OneBotState.CONNECTED))
            await("已连通")
            ui.onNodeWithText("停止服务").performScrollTo().performClick()
            await("确认停止")
            ui.onNodeWithText("取消").performClick()
            ui.onNodeWithText("确认停止").assertDoesNotExist()
            ui.onNodeWithText("已连通").assertExists()
            ui.onNodeWithText("运行").performClick()
            await("QQ 在线")
            ui.captureStudioPreview("18-online-home")
        } finally {
            ui.runOnIdle { RuntimeStore.state.value = previous }
        }
        assertEquals(saved, summary.readText())
    }
}
