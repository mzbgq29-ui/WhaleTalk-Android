// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.astrbot.android.StudioPage.*
import io.astrbot.android.core.ServiceId
import io.astrbot.android.runtime.ManagerState

private fun studioPageIcon(page: StudioPage): Int = when (page) {
    StudioPage.MODEL, StudioPage.PROVIDERS -> R.drawable.ic_ai
    StudioPage.ACCESS -> R.drawable.ic_reply_rules
    StudioPage.PERSONAS, StudioPage.PERSONA_LIBRARY, StudioPage.COMPANIONS -> R.drawable.ic_persona
    StudioPage.HISTORY, StudioPage.SESSIONS, StudioPage.QQ -> R.drawable.ic_bot
    StudioPage.STATS, StudioPage.LOGS, StudioPage.DIAGNOSTICS -> R.drawable.ic_logs
    StudioPage.PLUGINS, StudioPage.PLUGIN_MARKET -> R.drawable.ic_plugin
    StudioPage.CAPABILITIES, StudioPage.EXTENSIONS -> R.drawable.ic_link
    StudioPage.FISH_LETTERS -> R.drawable.ic_letter
    StudioPage.KNOWLEDGE, StudioPage.GUIDE, StudioPage.LICENSES -> R.drawable.ic_document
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
    "对话与模型" to listOf(MODEL, ACCESS, SESSIONS, HISTORY, STATS, PROVIDERS),
    "插件与任务" to listOf(PLUGINS, PLUGIN_MARKET, CAPABILITIES, SCHEDULE),
)

internal const val SHORTCUT_PREF = "management_shortcuts"
internal val defaultShortcuts = listOf(MODEL, ACCESS, PERSONA_LIBRARY, PLUGINS)
private val shortcutOptions = (defaultShortcuts + tools.flatMap { it.second }).distinct()

internal fun decodeShortcuts(stored: String?): List<StudioPage> = stored.orEmpty().split(',')
    .mapNotNull { name -> shortcutOptions.firstOrNull { it.name == name } }
    .distinct().take(defaultShortcuts.size).ifEmpty { defaultShortcuts }

internal fun encodeShortcuts(pages: List<StudioPage>) = pages.joinToString(",") { it.name }

internal fun managementGroups(shortcuts: List<StudioPage>) = tools.mapNotNull { (title, group) ->
    (group - shortcuts.toSet()).takeIf { it.isNotEmpty() }?.let { title to it }
}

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
        listOf(page.title, page.section, section, group).map { it.filterNot(Char::isWhitespace) } +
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

@Composable internal fun StudioDirectory(
    vm: StudioModel,
    state: ManagerState,
    command: (String, ServiceId?) -> Unit,
    showSearch: Boolean,
    closeSearch: (() -> Unit)?,
) {
    // The short-lived compact search field owns its query. Closing it discards the query,
    // while following a result keeps it in the tab's SaveableStateProvider.
    if (showSearch && DirectorySearch(vm, closeSearch)) return
    if (vm.page == TOOLS) {
        StudioManagementPanel(vm, state, command)
        ManagementDirectory(vm, compact = closeSearch != null)
    } else {
        StudioSectionHeader("常用")
        DirectorySurface { DirectoryRows(vm, common) }
        StudioSectionHeader("数据与管理")
        DirectorySurface {
            Column {
                DirectoryRows(vm, data)
                StudioInsetDivider(46.dp)
                StudioDisclosure("高级管理") { DirectoryRows(vm, advanced) }
            }
        }
        StudioSectionHeader("帮助与版本")
        DirectorySurface {
            Column {
                ReplayTile(vm)
                StudioInsetDivider(46.dp)
                DirectoryRows(vm, help)
            }
        }
    }
}

@Composable private fun DirectorySearch(vm: StudioModel, closeSearch: (() -> Unit)?): Boolean {
    var query by rememberSaveable { mutableStateOf("") }
    val focus = LocalFocusManager.current
    fun clear() { query = ""; focus.clearFocus() }
    BackHandler(enabled = closeSearch != null || query.isNotEmpty()) {
        clear()
        closeSearch?.invoke()
    }
    val focusOnOpen = remember { closeSearch != null && query.isEmpty() }
    StudioField(query, { query = it.take(80) }, "搜索设置和工具", search = true, clearable = true,
        focusOnOpen = focusOnOpen, onDone = { focus.clearFocus() })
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
    }
    return term.isNotEmpty()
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

@Composable private fun DirectorySurface(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().studioGlass().padding(horizontal = 16.dp, vertical = 6.dp), content = content)
}

@Composable private fun ManagementDirectory(vm: StudioModel, compact: Boolean) {
    val context = LocalContext.current
    val prefs = remember(context) { context.getSharedPreferences("bigfish-ui", 0) }
    var shortcuts by remember(prefs) { mutableStateOf(decodeShortcuts(prefs.all[SHORTCUT_PREF] as? String)) }
    var editing by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            StudioSectionHeader("常用入口", Modifier.weight(1f))
            TextButton(onClick = { editing = true }) { Text("编辑") }
        }
        BoxWithConstraints(Modifier.fillMaxWidth().studioGlass().padding(if (compact) 5.dp else 8.dp)) {
            val em = with(LocalDensity.current) { MaterialTheme.typography.labelMedium.fontSize.toDp() }
            val minCell = if (compact) em * 4 + 42.dp else em * 5 + 4.dp
            val columns = when {
                compact -> if (maxWidth >= minCell * 2 && shortcuts.size > 1) 2 else 1
                maxWidth >= minCell * shortcuts.size -> shortcuts.size
                maxWidth >= minCell * 2 -> 2
                else -> 1
            }
            Column {
                shortcuts.chunked(columns).forEach { row ->
                    Row(Modifier.fillMaxWidth()) {
                        row.forEach { page ->
                            val cell = Modifier.weight(1f).clip(MaterialTheme.shapes.medium)
                                .clickable(role = Role.Button) { vm.go(page) }
                            if (compact) Row(cell.heightIn(min = 48.dp).padding(horizontal = 3.dp, vertical = 4.dp),
                                horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                                ShortcutIcon(page, small = true)
                                Text(page.title, style = MaterialTheme.typography.labelMedium)
                            } else Column(cell.padding(vertical = 10.dp),
                                verticalArrangement = Arrangement.spacedBy(7.dp),
                                horizontalAlignment = Alignment.CenterHorizontally) {
                                ShortcutIcon(page)
                                Text(page.title, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center)
                            }
                        }
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
    for ((title, pages) in remember(shortcuts) { managementGroups(shortcuts) }) {
        StudioSectionHeader(title)
        DirectorySurface { DirectoryRows(vm, pages) }
    }
    if (editing) ShortcutEditor(shortcuts, dismiss = { editing = false }) { selected ->
        prefs.edit().putString(SHORTCUT_PREF, encodeShortcuts(selected)).apply()
        shortcuts = selected
        editing = false
    }
}

@Composable private fun ShortcutEditor(current: List<StudioPage>, dismiss: () -> Unit, save: (List<StudioPage>) -> Unit) {
    var draft by rememberSaveable { mutableStateOf(encodeShortcuts(current)) }
    val selected = if (draft.isEmpty()) emptyList() else decodeShortcuts(draft)
    val limit = defaultShortcuts.size
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("编辑常用入口", style = MaterialTheme.typography.titleLarge) },
        text = {
            Column {
                Text(if (selected.size == limit) "已选 4 项，先取消一项再替换。" else "按勾选顺序排列，可选 1 至 4 项。",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
                    TextButton(onClick = { draft = encodeShortcuts(defaultShortcuts) }) { Text("恢复默认") }
                    shortcutOptions.forEach { page ->
                        val checked = page in selected
                        val enabled = checked || selected.size < limit
                        Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                            .toggleable(checked, enabled = enabled, role = Role.Checkbox) { add ->
                                draft = encodeShortcuts(if (add) selected + page else selected - page)
                            }.heightIn(min = 52.dp).padding(horizontal = 4.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Checkbox(checked, onCheckedChange = null, enabled = enabled)
                            Text(page.title, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium,
                                color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                            if (checked) Text((selected.indexOf(page) + 1).toString(),
                                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                        }
                    }
                }
            }
        },
        dismissButton = { TextButton(onClick = dismiss) { Text("取消") } },
        confirmButton = { TextButton(onClick = { save(selected) }, enabled = selected.isNotEmpty()) { Text("保存") } },
    )
}

@Composable private fun ShortcutIcon(page: StudioPage, small: Boolean = false) {
    val dark = LocalBigFishDark.current
    val tint = when (page) {
        ACCESS, FISH_LETTERS, SCHEDULE, BACKUP -> if (dark) Color(0xFF78E4CC) else Color(0xFF00766C)
        PERSONA_LIBRARY, PERSONAS, COMPANIONS -> if (dark) Color(0xFFCAB4FF) else Color(0xFF744BC4)
        PLUGINS, PLUGIN_MARKET, CAPABILITIES -> if (dark) Color(0xFFFFBE91) else Color(0xFFAF501D)
        else -> MaterialTheme.colorScheme.primary
    }
    Box(Modifier.size(if (small) 30.dp else 42.dp).background(Brush.linearGradient(listOf(tint.copy(alpha = .22f),
        tint.copy(alpha = .06f))), CircleShape), contentAlignment = Alignment.Center) {
        Icon(painterResource(studioPageIcon(page)), null, Modifier.size(if (small) 19.dp else 23.dp), tint)
    }
}

@Composable internal fun HomeLinks(
    first: StudioPage, firstLabel: String, second: StudioPage, secondLabel: String, vm: StudioModel, badge: String? = null,
) {
    val links = listOf(first to firstLabel, second to secondLabel)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val stacked = maxWidth < 318.dp * LocalDensity.current.fontScale
        if (stacked) {
            DirectorySurface {
                links.forEachIndexed { index, (page, label) ->
                    if (index > 0) StudioInsetDivider(46.dp)
                    StudioTile(label, if (index == 1) badge.orEmpty() else "", { vm.go(page) }, iconRes = studioPageIcon(page))
                }
            }
        } else {
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                links.forEach { (page, label) ->
                    Row(Modifier.weight(1f).fillMaxHeight().studioGlass().clickable(role = Role.Button) { vm.go(page) }
                        .padding(vertical = 16.dp, horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ShortcutIcon(page)
                        Column(Modifier.weight(1f)) {
                            Text(label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            if (page == second && badge != null) Text(badge, style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary)
                        }
                    }
                }
            }
        }
    }
}
