// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File

// The top app bar can have the same title as the selected tab.
internal fun ComposeTestRule.managementTab() = onNode(
    hasText("管理") and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)
)

internal fun ComposeTestRule.assertDefaultShortcutsVisible() {
    for (label in listOf("云端模型", "回复规则", "人设仓库", "插件")) {
        onNodeWithText(label).assertIsDisplayed().assertHasClickAction().assertHeightIsAtLeast(48.dp)
    }
}

internal fun ComposeTestRule.captureStudioPreview(name: String) {
    if (InstrumentationRegistry.getArguments().getString("capture") != "true") return
    val instrumentation = InstrumentationRegistry.getInstrumentation()
    waitForIdle()
    instrumentation.waitForIdleSync()
    val folder = File(instrumentation.targetContext.filesDir, "ui-preview").apply { mkdirs() }
    // Capture the frame drawn by Compose, not the previously presented display buffer.
    val bitmap = try {
        onRoot().captureToImage().asAndroidBitmap()
    } catch (_: ComposeTimeoutException) {
        // The emulator sometimes misses the redraw callback when a window finishes resizing.
        waitForIdle()
        requireNotNull(instrumentation.uiAutomation.takeScreenshot()) { "Could not capture $name" }
    }
    try {
        File(folder, "$name.png").outputStream().use { check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) }
    } finally { bitmap.recycle() }
}

/** CI starts each scenario on a fresh disposable emulator installation. */
class StudioOnboardingTest {
    @get:Rule val rule = createAndroidComposeRule<BigFishStudioActivity>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val prefs get() = instrumentation.targetContext.getSharedPreferences("bigfish-ui", 0)
    private fun visible(text: String) {
        try {
            rule.waitUntil(15_000) { rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }
        } catch (timeout: ComposeTimeoutException) {
            screen("timeout")
            throw AssertionError("Missing text: $text", timeout)
        }
    }
    private fun press(text: String) {
        visible(text)
        rule.onNodeWithText(text).assertIsEnabled().performClick()
    }
    private fun back() = rule.runOnIdle { rule.activity.onBackPressedDispatcher.onBackPressed() }
    private fun screen(name: String) = rule.captureStudioPreview(name)
    @Test fun firstVisitResumesThenUnlocksAndReplayIsOptional() {
        visible("欢迎来到鲸语")
        rule.onNodeWithText("运行").assertDoesNotExist()
        rule.onNodeWithText("跳过").assertDoesNotExist()
        screen("01-welcome")
        press("下一步")
        visible("连接你的模型")
        assertEquals(1, prefs.getInt("guide_step", -1))
        rule.activityRule.scenario.recreate()
        visible("连接你的模型")
        screen("02-model")
        back()
        visible("欢迎来到鲸语")
        press("下一步")
        visible("连接你的模型")
        press("下一步")
        visible("试着打个招呼")
        rule.onNodeWithText("下一步").assertDoesNotExist()
        press("试发「你好」")
        visible("你好呀！今天有什么想分享的？")
        rule.onNodeWithText("你好呀！今天有什么想分享的？").assertIsDisplayed()
        rule.onNodeWithText("试着打个招呼").assertIsDisplayed()
        screen("03-demo")
        press("下一步")
        visible("想在 QQ 上聊？")
        assertFalse(prefs.getBoolean("guide_finished", false))
        screen("04-qq")
        press("开始设置")
        visible("初次设置")
        assertTrue(prefs.getBoolean("guide_finished", false))
        assertFalse(prefs.contains("guide_step"))
        screen("05-setup")
        back()
        visible("运行")
        screen("06-home")
        press("设置")
        visible("搜索设置和工具")
        rule.onNodeWithText("终端").assertDoesNotExist()
        screen("07-settings")
        rule.onNodeWithText("高级管理").performScrollTo().performClick()
        visible("终端")
        rule.onNodeWithText("终端").performScrollTo().assertIsDisplayed()
        screen("07a-advanced")
        rule.onNodeWithText("高级管理").performScrollTo().performClick()
        rule.onNodeWithText("重看新手引导").performScrollTo().performClick()
        visible("结束重看")
        press("下一步")
        visible("连接你的模型")
        press("结束重看")
        visible("搜索设置和工具")
        assertTrue(prefs.getBoolean("guide_finished", false))
        assertFalse(prefs.contains("guide_step"))
        rule.onNode(hasSetTextAction()).performScrollTo().performTextInput("掉线")
        rule.onNode(hasSetTextAction()).performImeAction()
        visible("后台运行")
        press("后台运行")
        visible("掉线通知")
        screen("08-background")
        back()
        visible("搜索设置和工具")
        rule.onNode(hasSetTextAction()).assertTextContains("掉线").performTextReplacement("字号")
        rule.onNode(hasSetTextAction()).performImeAction()
        visible("外观与字号")
        press("外观与字号")
        visible("放大界面文字")
        press("放大界面文字")
        assertTrue(prefs.getBoolean("large_text", false))
        screen("09-appearance")
        back()
        visible("搜索设置和工具")
        press("清除")
        visible("高级管理")
        screen("10-large-settings")
        rule.managementTab().assertIsDisplayed().performClick()
        visible("人设仓库")
        visible("云端模型")
        rule.managementTab().assertIsSelected()
        val fullHeight = rule.onRoot().fetchSemanticsNode().boundsInRoot.height
        fun awaitManagementViewport() {
            // IME dismissal can finish after Compose becomes idle on adjustResize windows.
            rule.waitUntil(15_000) {
                rule.onRoot().fetchSemanticsNode().boundsInRoot.height >= fullHeight &&
                    rule.managementTab().isDisplayed()
            }
        }
        screen("11-management")
        rule.assertDefaultShortcutsVisible()
        rule.onNodeWithText("回复规则").performClick()
        visible("允许谁聊天")
        screen("11a-rules")
        back()
        visible("人设仓库")
        rule.managementTab().assertIsSelected()
        val compact = rule.activity.resources.configuration.let { it.screenWidthDp < 360 || it.fontScale > 1.25f || it.screenHeightDp < 520 }
        if (compact) {
            fun openSearch() {
                rule.onNodeWithContentDescription("搜索设置和工具").assertIsDisplayed().performClick()
                rule.onNode(hasSetTextAction()).assertIsDisplayed().assertIsFocused()
            }
            rule.onNodeWithText("定时任务").performScrollTo().assertIsDisplayed()
            openSearch()
            rule.onNode(hasSetTextAction()).performTextInput("字号")
            visible("外观与字号")
            press("取消搜索")
            rule.onNode(hasSetTextAction()).assertDoesNotExist()
            awaitManagementViewport()
            rule.onNodeWithText("定时任务").assertIsDisplayed()
            openSearch()
            rule.onNodeWithText("思考引擎").assertExists()
            rule.onNode(hasSetTextAction()).performTextInput("重连")
            rule.onNode(hasSetTextAction()).performImeAction()
            visible("后台运行")
            back()
            rule.onNode(hasSetTextAction()).assertDoesNotExist()
            awaitManagementViewport()
            rule.managementTab().assertIsSelected()
            openSearch()
        }
        rule.onNode(hasSetTextAction()).performScrollTo().assertIsDisplayed().performTextInput("密钥")
        rule.onNode(hasSetTextAction()).assertTextContains("密钥")
        rule.onNode(hasSetTextAction()).performImeAction()
        awaitManagementViewport()
        rule.onNode(hasSetTextAction()).assertTextContains("密钥")
        rule.onNodeWithText("常用入口").assertDoesNotExist()
        // The shortcut has the same title but only a search result has the section text.
        val result = rule.onNode(hasText("云端模型") and hasText(StudioPage.MODEL.section))
        result.assertIsDisplayed().assertHasClickAction()
        screen("11b-search")
        result.performClick()
        visible("模型 API 填写教程")
        screen("12-model-form")
        rule.activityRule.scenario.recreate()
        visible("模型 API 填写教程")
        rule.onNodeWithText("鲸语  ·  新手引导").assertDoesNotExist()
        back()
        visible("搜索设置和工具")
        rule.onNode(hasSetTextAction()).assertTextContains("密钥")
        back()
        visible("常用入口")
        rule.managementTab().assertIsSelected()
    }
}
