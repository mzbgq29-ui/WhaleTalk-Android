// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import io.astrbot.android.StudioPage.*

private fun studioPageIcon(page: StudioPage): Int = when (page) {
    StudioPage.MODEL, StudioPage.PROVIDERS -> R.drawable.ic_ai
    StudioPage.ACCESS, StudioPage.PERSONAS, StudioPage.PERSONA_LIBRARY, StudioPage.COMPANIONS -> R.drawable.ic_persona
    StudioPage.HISTORY, StudioPage.SESSIONS, StudioPage.QQ -> R.drawable.ic_bot
    StudioPage.STATS, StudioPage.LOGS, StudioPage.DIAGNOSTICS -> R.drawable.ic_logs
    StudioPage.PLUGINS, StudioPage.PLUGIN_MARKET, StudioPage.CAPABILITIES, StudioPage.EXTENSIONS -> R.drawable.ic_link
    StudioPage.KNOWLEDGE, StudioPage.GUIDE, StudioPage.LICENSES, StudioPage.FISH_LETTERS -> R.drawable.ic_document
    StudioPage.SCHEDULE -> R.drawable.ic_update
    StudioPage.BACKUP -> R.drawable.ic_backup
    StudioPage.STORAGE, StudioPage.SERVICES, StudioPage.ENGINE, StudioPage.APPEARANCE -> R.drawable.ic_settings
    StudioPage.TERMINAL -> R.drawable.ic_terminal
    StudioPage.BACKGROUND -> R.drawable.ic_battery
    StudioPage.ACCOUNT -> R.drawable.ic_info
    StudioPage.ABOUT -> R.drawable.ic_info
    else -> R.drawable.ic_more
}
private val common = listOf(APPEARANCE, MODEL, QQ, ACCESS, BACKGROUND)
private val data = listOf(BACKUP, STORAGE)
private val advanced = listOf(ACCOUNT, SERVICES, LOGS, ENGINE, EXTENSIONS, TERMINAL)
private val help = listOf(SETUP, GUIDE, DIAGNOSTICS, ABOUT)
private val tools = listOf(
    "角色与记忆" to listOf(PERSONA_LIBRARY, PERSONAS, COMPANIONS, KNOWLEDGE, FISH_LETTERS),
    "对话与模型" to listOf(SESSIONS, HISTORY, STATS, PROVIDERS),
    "插件与任务" to listOf(PLUGINS, PLUGIN_MARKET, CAPABILITIES, SCHEDULE),
)

private val aliases = mapOf(
    APPEARANCE to "字号 字体大小 大字 主题 颜色 壁纸 动效 夜间模式 深色模式 浅色模式 文字大小 放大 聊天字号",
    MODEL to "模型 APIKey API地址 令牌 密钥 请求头 图片 识图 服务商 接口 视觉 绑定主人QQ QQ主人 大模型",
    PROVIDERS to "服务商 嵌入 向量 模型管理",
    QQ to "小号 扫码登录 二维码 登录画面 机器人QQ QQ机器人 状态指令 #sl 版本锁定 完整桌面 SnowLuma",
    BACKGROUND to "自动重连 自启动 开机 掉线 断线 后台保活 电池 省电 通知 提醒 恢复",
    ACCESS to "唤醒词 允许名单 白名单 预设 私聊 群聊 好友 谁能聊 @ 引用 试算 对话长度 上下文",
    BACKUP to "备份 导入 导出 恢复 迁移 快照 定时备份",
    STORAGE to "占用 缓存 清理 磁盘 空间",
    PERSONA_LIBRARY to "酒馆 角色卡 性格 导入 收藏",
    COMPANIONS to "长期记忆 陪伴 分段 拟人 群聊增强",
    PLUGIN_MARKET to "插件市场 社区 下载 安装",
    PLUGINS to "安装插件 ZIP GitHub",
    ABOUT to "检查更新 版本 升级 下载 新版 作者",
    ACCOUNT to "账号 密码 重置 管理员",
    EXTENSIONS to "远程 SSH 桌面",
    GUIDE to "说明 帮助 用法 QQ 指令 教程",
    SETUP to "准备环境 安装 初始化 解压 试聊",
    DIAGNOSTICS to "故障 报错 为什么没回复 不回复 收不到 诊断",
    LOGS to "错误 导出 诊断包",
    SERVICES to "启动 停止 重启 服务 资源",
    TERMINAL to "命令行 控制台",
)

private val index = (common + data + help + advanced + tools.flatMap { it.second } + LICENSES)
    .distinct().associateWith { page ->
        val group = tools.firstOrNull { page in it.second }?.first.orEmpty()
        val section = when (page) {
            in advanced -> "高级管理"
            in common -> "常用"
            in data -> "数据与管理"
            in help -> "帮助与版本"
            else -> group
        }
        // Keep boundaries between keywords. Adjacent, unrelated aliases must not form a match.
        listOf(page.title, page.section, section).map { it.filterNot(Char::isWhitespace) } +
            aliases[page].orEmpty().split(' ')
    }

internal fun directoryMatches(input: String): List<StudioPage> {
    val term = input.filterNot(Char::isWhitespace)
    if (term.isBlank()) return emptyList()
    return index.filterValues { words -> words.any { it.contains(term, ignoreCase = true) } }
        .keys.sortedBy { page ->
            val title = page.title.filterNot(Char::isWhitespace)
            when {
                title.equals(term, ignoreCase = true) -> 0
                title.contains(term, ignoreCase = true) -> 1
                else -> 2
            }
        }
}

@Composable internal fun StudioDirectory(vm: StudioModel) {
    var query by rememberSaveable { mutableStateOf("") }
    val focus = LocalFocusManager.current
    fun clear() { query = ""; focus.clearFocus() }
    BackHandler(enabled = query.isNotEmpty()) { clear() }
    StudioField(query, { query = it.take(80) }, "搜索设置和工具", clearable = true, onDone = { focus.clearFocus() })
    val term = query.filterNot(Char::isWhitespace)
    if (term.isNotEmpty()) {
        val results = remember(term) { directoryMatches(term) }
        val tutorial = listOf("重看新手引导", "新手教程", "入门教程").any { it.contains(term) }
        if (results.isEmpty() && !tutorial) StudioCard {
            Text("没有找到相关功能", style = MaterialTheme.typography.titleMedium)
            Text("试试「模型」「字号」或「重连」。", style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = ::clear) { Text("清空搜索") }
        } else StudioCard {
            Column {
                if (tutorial) ReplayTile(vm)
                results.forEachIndexed { i, page ->
                    if (i > 0 || tutorial) StudioInsetDivider(46.dp)
                    val bindOwner = page == MODEL && (term.contains("主人") || term.contains("绑定"))
                    val hint = if (bindOwner) "绑定主人 QQ" else page.section
                    StudioTile(page.title, hint, {
                        focus.clearFocus()
                        if (bindOwner) vm.bindOwner() else vm.go(page)
                    }, iconRes = studioPageIcon(page))
                }
            }
        }
    } else if (vm.page == TOOLS) {
        for ((title, pages) in tools) {
            StudioSectionHeader(title)
            StudioCard { DirectoryRows(vm, pages) }
        }
    } else {
        StudioSectionHeader("常用")
        StudioCard { DirectoryRows(vm, common) }
        StudioSectionHeader("数据与管理")
        StudioCard {
            Column {
                DirectoryRows(vm, data)
                StudioInsetDivider(46.dp)
                StudioDisclosure("高级管理") { DirectoryRows(vm, advanced) }
            }
        }
        StudioSectionHeader("帮助与版本")
        StudioCard {
            Column {
                ReplayTile(vm)
                StudioInsetDivider(46.dp)
                DirectoryRows(vm, help)
            }
        }
    }
}

@Composable private fun ReplayTile(vm: StudioModel) {
    StudioTile("重看新手引导", "", { vm.replayingGuide = true }, iconRes = R.drawable.ic_play)
}

@Composable private fun DirectoryRows(vm: StudioModel, pages: List<StudioPage>) {
    Column {
        pages.forEachIndexed { i, page ->
            if (i > 0) StudioInsetDivider(46.dp)
            StudioTile(page.title, "", { vm.go(page) }, iconRes = studioPageIcon(page))
        }
    }
}
