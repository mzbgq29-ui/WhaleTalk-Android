// SPDX-License-Identifier: MIT
package io.astrbot.android

import io.astrbot.android.StudioPage.*
import org.junit.Assert.*
import org.junit.Test

class StudioDirectoryTest {
    @Test fun everyDestinationCanBeFoundByName() {
        for (page in StudioPage.entries - setOf(HOME, CHAT, TOOLS, ME)) {
            assertEquals(page.title, page, directoryMatches(page.title).firstOrNull())
        }
    }

    @Test fun wordsUsedByNewUsersReachTheRightSettings() {
        for ((term, page) in listOf(
            "主 人 QQ" to MODEL, "绑定主人qq" to MODEL, "  aPi  kEY " to MODEL,
            "扫码登录" to QQ, "SNOWluma" to QQ, "掉线" to BACKGROUND,
            "字体大小" to APPEARANCE, "白名单" to ACCESS, "命令行" to TERMINAL,
        )) assertEquals(term, page, directoryMatches(term).firstOrNull())
    }

    @Test fun collapsedAndOtherTabDestinationsStaySearchable() {
        assertTrue(TERMINAL in directoryMatches("高级管理"))
        assertTrue(PERSONA_LIBRARY in directoryMatches("角色卡"))
        assertTrue(directoryMatches("  \t").isEmpty())
        assertTrue(directoryMatches("图片识图").isEmpty())
        assertTrue(directoryMatches("没有这个功能").isEmpty())
    }

    @Test fun shortcutsKeepOrderAndRejectObsoleteOrIneligibleRoutes() {
        val pages = listOf(PLUGINS, HISTORY, PERSONAS, ACCESS)
        assertEquals(pages, decodeShortcuts(encodeShortcuts(pages)))
        assertEquals(defaultShortcuts, decodeShortcuts(null))
        assertEquals(defaultShortcuts, decodeShortcuts("HOME,LOGS,TERMINAL,missing"))
        assertEquals(listOf(ACCESS, HISTORY), decodeShortcuts("ACCESS,HISTORY,ACCESS,,ME"))
        assertEquals(pages, decodeShortcuts(encodeShortcuts(pages + MODEL)))
    }

    @Test fun movingShortcutsKeepsEveryManagementPageDiscoverableExactlyOnce() {
        val all = managementGroups(emptyList()).flatMap { it.second }
        for (pins in listOf(defaultShortcuts, listOf(STATS), listOf(PLUGINS, PLUGIN_MARKET, CAPABILITIES, SCHEDULE))) {
            val groups = managementGroups(pins)
            assertTrue(groups.none { it.second.isEmpty() })
            val visible = pins + groups.flatMap { it.second }
            assertEquals(all.toSet(), visible.toSet())
            assertEquals(visible.size, visible.distinct().size)
        }
        assertTrue(ACCESS in directoryMatches("对话与模型"))
    }
}
