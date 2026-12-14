// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.ui.test.*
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
        ui.waitUntil(15_000) { ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }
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
        assertEquals(saved, summary.readText())
    }
}
