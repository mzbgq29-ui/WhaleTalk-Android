// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.text.format.Formatter
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.astrbot.android.core.*
import io.astrbot.android.runtime.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.zip.ZipInputStream

@Composable internal fun StudioMaintenance(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    when (vm.page) {
        StudioPage.COMPANIONS -> StudioCompanions(vm, state)
        StudioPage.DIAGNOSTICS -> StudioDiagnostics(vm, state)
        StudioPage.LOGS -> StudioLogs(vm)
        StudioPage.BACKUP -> StudioBackups(vm, state)
        StudioPage.STORAGE -> StudioStorage(vm)
        StudioPage.BACKGROUND -> StudioBackground(vm)
        StudioPage.APPEARANCE -> StudioAppearance()
        StudioPage.ACCOUNT -> StudioAccount(vm, state, command)
        StudioPage.LICENSES -> StudioLicenses(vm)
        StudioPage.TERMINAL -> StudioTerminal(vm, state, command)
        StudioPage.EXTENSIONS -> StudioExtensions(vm, state, command)
        StudioPage.ABOUT -> {
            val colors = MaterialTheme.colorScheme
            StudioCard {
                Column(
                    Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Box(
                        Modifier
                            .size(92.dp)
                            .clip(RoundedCornerShape(28.dp))
                            .border(2.dp, colors.primary.copy(alpha = 0.25f), RoundedCornerShape(28.dp)),
                    ) {
                        StudioMascot(Modifier.fillMaxSize())
                    }
                    Text("鲸语", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
                    StudioBadge("v${BuildConfig.VERSION_NAME}", StudioBadgeTone.OK)
                    Text(
                        "给手机上的 QQ 伙伴，一个自己的小世界。",
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurfaceVariant,
                    )
                }
                StudioInsetDivider()
                StudioStatus("作者", "mzbgq")
                StudioStatus("版本", BuildConfig.VERSION_NAME)
                StudioStatus("版本代码", BuildConfig.VERSION_CODE.toString())
            }
            StudioAppUpdateCard()
            if (BuildConfig.APPLICATION_ID.endsWith(".qqfix")) StudioCard("与旧版并存") {
                Text("这是独立安装的修复版，数据与旧版分别保存。启动本版服务前，请先在旧版停止服务，避免端口占用。")
                StudioTile("迁移已有设置", "先在旧版导出备份，再到本版的备份与恢复中导入", { vm.go(StudioPage.BACKUP) }, iconRes = R.drawable.ic_backup)
            }
            StudioCard("关于这个应用") {
                Text("独立设计的安卓操作界面。运行环境内置于完整安装包，机器人和 QQ 连接在本机运行，模型使用你配置的云端 API。")
                Text("此私用版本使用 SnowLuma 2.4.2 连接 QQ，运行层还包含 PRoot、AstrBot 等组件。各组件的原作者与许可声明均保留。", style = MaterialTheme.typography.bodySmall)
                StudioTile("开源许可与原作者", "查看随包分发的完整声明", { vm.go(StudioPage.LICENSES) }, iconRes = R.drawable.ic_document)
            }
            StudioArtwork(vm)
        }
        else -> {
            StudioCard {
                Column {
                    StudioTile("重看新手引导", "", { vm.replayingGuide = true }, iconRes = R.drawable.ic_play)
                    StudioInsetDivider(46.dp)
                    StudioTile("继续初次设置", "", { vm.go(StudioPage.SETUP) }, iconRes = R.drawable.ic_settings)
                    StudioInsetDivider(46.dp)
                    StudioTile("为什么没回复？", "", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_info)
                }
            }
            StudioSectionHeader("常见问题")
            StudioCard {
                Column {
                    StudioDisclosure("如何配置云端模型？") {
                        Text("准备好环境，填入服务商给的 API 地址、密钥和模型名称。点「查看改动」再选「现在应用」。")
                        StudioModelHelp()
                        StudioTile("云端模型", "", { vm.go(StudioPage.MODEL) })
                    }
                    StudioInsetDivider()
                    StudioDisclosure("如何接入 QQ？") {
                        Text("先绑定日常使用的主人 QQ，再用机器人小号登录。QQ 在线且消息通道连通后，用主人 QQ 私聊小号。")
                        StudioTile("QQ 登录", "", { vm.go(StudioPage.QQ) })
                    }
                    StudioInsetDivider()
                    StudioDisclosure("如何让机器人回复群聊？") {
                        Text("在「回复规则」填入允许的群号，试算后点「查看改动」保存。在群里 @机器人并发一句「你好」。")
                        StudioTile("回复规则", "", { vm.go(StudioPage.ACCESS) })
                    }
                    StudioInsetDivider()
                    StudioDisclosure("怎样让机器人看懂图片？") {
                        Text("选择支持图片输入的聊天模型，开启「云端识图」并应用。先试一张普通静态图。图片会发送给模型服务商，可能产生额外费用。")
                        StudioTile("云端模型", "", { vm.go(StudioPage.MODEL) })
                    }
                    StudioInsetDivider()
                    StudioDisclosure("怎么换角色或添加功能？") {
                        Text("启动思考引擎后可以应用人设或安装插件。只从可信来源安装插件。")
                        StudioTile("人设仓库", "选择角色，或导入 PNG、JSON 角色卡", { vm.go(StudioPage.PERSONA_LIBRARY) })
                        StudioTile("插件", "从社区、GitHub 仓库或手机 ZIP 安装", { vm.go(StudioPage.PLUGINS) })
                    }
                    StudioInsetDivider()
                    StudioDisclosure("如何减少后台掉线？") {
                        StudioTile("后台运行", "开启自动重连，检查电池和通知权限", { vm.go(StudioPage.BACKGROUND) })
                    }
                }
            }
            StudioCard {
                StudioDisclosure("QQ 快捷指令") {
                    Text("复制后请自行粘贴到 QQ 发送。")
                    val commandClipboard = LocalClipboardManager.current
                    listOf("/help" to "查看已启用命令", "/new" to "开始新会话", "/reset" to "重置当前上下文", "/sid" to "查看当前会话标识").forEach { (command, description) ->
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Column(Modifier.weight(1f)) {
                                Text(command, fontFamily = FontFamily.Monospace)
                                Text(description, style = MaterialTheme.typography.bodySmall)
                            }
                            TextButton(onClick = { commandClipboard.setText(AnnotatedString(command)); vm.notice = "已复制 $command，请在 QQ 中自行发送" }) { Text("复制") }
                        }
                    }
                    Text("点击聊天页顶部「最近」切换本机会话。点输入框左侧的更多按钮，可以记下进度、查看书签、查资料或排查私聊。命令填入后需要手动发送。")
                    Text("手机聊天页的会话与 QQ 会话分别保存。", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable private fun StudioLogs(vm: StudioModel) {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    var category by rememberSaveable { mutableStateOf(LogCategory.RUNTIME) }
    var paused by rememberSaveable { mutableStateOf(false) }
    var text by remember { mutableStateOf("") }
    var query by rememberSaveable { mutableStateOf("") }
    var issuesOnly by rememberSaveable { mutableStateOf(false) }
    val issuePattern = remember { Regex("\\b([A-Za-z_]*error|[A-Za-z_]*exception|warn(?:ing)?|fatal|failed|failure|panic)\\b|错误|警告|失败|异常", RegexOption.IGNORE_CASE) }
    val visible = remember(text, query, issuesOnly) {
        text.lineSequence().filter { line ->
            (query.isBlank() || line.contains(query.trim(), ignoreCase = true)) &&
                (!issuesOnly || issuePattern.containsMatchIn(line))
        }.joinToString("\n")
    }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        if (uri != null) vm.run("导出运行日志") { withContext(Dispatchers.IO) {
            requireNotNull(context.contentResolver.openOutputStream(uri, "wt")) { "无法写入目标文件" }.bufferedWriter().use { RuntimeStore.log(context, category).exportTo(it) }
        }; vm.notice = "日志已保存" }
    }
    val diagnostics = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) RuntimeService.command(context, "export-diagnostics", sourceUri = uri.toString())
    }
    val logLifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(logLifecycle, category, paused) {
        logLifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            text = withContext(Dispatchers.IO) { RuntimeStore.log(context, category).tail(200) }
            if (!paused) while (isActive) {
                delay(2000)
                text = withContext(Dispatchers.IO) { RuntimeStore.log(context, category).tail(200) }
            }
        }
    }
    val recent=remember { runCatching { io.astrbot.android.runtime.DurableFiles.read(java.io.File(context.filesDir,"manager/last-preparation-error.json")) }.getOrNull() }
    recent?.let { item -> StudioCard("最近一次操作失败", java.text.DateFormat.getDateTimeInstance().format(java.util.Date(item.optLong("at")))) {
        SelectionContainer { Text(item.optString("details"),style=MaterialTheme.typography.bodySmall) }
    } }
    StudioCard {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LogCategory.entries.forEach { value ->
                LiquidChoice(category == value, { category = value }, { Text(if (value == LogCategory.MANAGER) "应用" else value.label) })
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiquidOutlinedButton(onClick = { paused = !paused }, Modifier.weight(1f)) { Text(if (paused) "继续刷新" else "暂停刷新") }
            LiquidOutlinedButton(onClick = { export.launch("WhaleTalk-${category.name.lowercase()}.log") }, Modifier.weight(1f)) { Text("导出日志") }
        }
        StudioField(query, { query = it.take(120) }, "搜索日志", hint = "输入关键词，仅筛选最近 200 行", clearable = true)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiquidChoice(issuesOnly, { issuesOnly = !issuesOnly }, { Text("只看警告与错误") })
            TextButton(onClick = { query = ""; issuesOnly = false }, enabled = query.isNotEmpty() || issuesOnly) { Text("清除筛选") }
        }
        LiquidOutlinedButton(onClick = {
            clipboard.setText(AnnotatedString(visible)); vm.notice = "已复制当前筛选结果"
        }, Modifier.fillMaxWidth(), enabled = visible.isNotBlank()) { Text("复制当前结果") }
    }
    StudioCard("最近 200 行", "日志由运行层脱敏后展示。暂停刷新后可长按选取文字。") {
        SelectionContainer { Text(visible.ifBlank { if (text.isBlank()) "还没有日志" else "没有匹配的日志，可清除筛选查看上下文" }, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) }
        if (issuesOnly) Text("筛选仅显示匹配行。查看完整报错上下文请关闭筛选；导出日志仍保留完整内容。", style = MaterialTheme.typography.bodySmall)
    }
    LiquidOutlinedButton(onClick = { diagnostics.launch("WhaleTalk-diagnostics.zip") }, Modifier.fillMaxWidth()) { Text("导出诊断包") }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable private fun StudioBackups(vm: StudioModel, state: ManagerState) {
    val context = LocalContext.current
    var confirm by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) RuntimeService.command(context, "export-backup", sourceUri = uri.toString())
    }
    val import = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            runCatching { context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            RuntimeService.command(context, "prepare-backup", sourceUri = uri.toString())
        }
    }
    StudioCard("备份与恢复", "备份可能包含 QQ 登录信息和 API 密钥，请保存在可信位置。") {
        LiquidButton(onClick = { RuntimeService.command(context, "backup") }, Modifier.fillMaxWidth(), enabled = !state.busy && state.componentsReady) { Text("创建本机快照") }
        LiquidButton(onClick = { RuntimeService.command(context, "shared-backup") }, Modifier.fillMaxWidth(), enabled = !state.busy && state.componentsReady) { Text("立即备份到下载目录") }
        LiquidOutlinedButton(onClick = { export.launch("WhaleTalk-backup.zip") }, Modifier.fillMaxWidth(), enabled = !state.busy && state.componentsReady) { Text("导出便携备份（不含 QQ 登录）") }
        LiquidOutlinedButton(onClick = { import.launch(arrayOf("application/zip", "application/octet-stream")) }, Modifier.fillMaxWidth(), enabled = !state.busy) { Text("选择备份文件恢复") }
    }
    if (state.portableImport != null) StudioCard("备份已准备好", "恢复会替换当前机器人数据，运行层会先保存恢复前快照。") {
        LiquidButton(onClick = { confirm = "使用选中的备份替换当前数据？" to { RuntimeService.command(context, "apply-backup") } }, Modifier.fillMaxWidth(), enabled = !state.busy) { Text("恢复这份备份") }
        TextButton(onClick = { RuntimeService.command(context, "discard-backup") }) { Text("取消导入") }
    }
    StudioCard("自动备份", "含登录状态，保留最近 5 份。QQ 在线时会推迟。") {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(SharedBackupInterval.OFF to "关闭", SharedBackupInterval.DAILY to "每天", SharedBackupInterval.WEEKLY to "每周").forEach { (id, label) ->
                LiquidChoice(state.sharedBackupInterval == id, {
                    runCatching {
                        SharedBackupStore(context).setInterval(id)
                        RuntimeStore.state.update { it.copy(sharedBackupInterval = id) }
                    }.onFailure { vm.error = it.message ?: "自动备份设置未能保存" }
                }, { Text(label) }, enabled = !state.busy)
            }
        }
        Text("存到 Download/WhaleTalk/backups", style = MaterialTheme.typography.bodySmall)
    }
    if (state.sharedBackups.isNotEmpty()) StudioCard("下载目录中的备份") {
        state.sharedBackups.forEach { item ->
            StudioStatus(item.name, Formatter.formatFileSize(context, item.bytes))
            TextButton(onClick = { confirm = "使用这份下载目录备份恢复？当前数据会被替换，恢复前会自动保存一份快照，运行层会先停止。" to {
                runCatching {
                    context.contentResolver.takePersistableUriPermission(item.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                RuntimeService.command(context, "prepare-backup", sourceUri = item.uri.toString())
            } }, enabled = !state.busy) { Text("恢复此备份") }
        }
    }
    if (state.backups.isEmpty()) StudioEmpty("还没有快照", "创建后，可在这里恢复或删除。")
    state.backups.forEach { backup ->
        StudioCard(java.text.DateFormat.getDateTimeInstance().format(java.util.Date(backup.createdAt))) {
            StudioStatus("占用空间", Formatter.formatFileSize(context, backup.bytes))
            Row {
                TextButton(onClick = { confirm = "恢复此快照？当前数据会被替换，恢复前会自动保存一份快照。" to {
                    RuntimeService.command(context, "restore", backupId = backup.id)
                } }, enabled = !state.busy) { Text("恢复") }
                TextButton(onClick = { confirm = "删除此快照？" to { RuntimeService.command(context, "delete-backup", backupId = backup.id) } },
                    enabled = !state.busy && backup.id !in state.protectedBackupIds) { Text("删除") }
            }
        }
    }
    confirm?.let { (message, action) -> AlertDialog(onDismissRequest = { confirm = null }, title = { Text("确认恢复与备份操作") }, text = { Text(message) },
        confirmButton = { TextButton(onClick = { confirm = null; action() }) { Text("确认") } }, dismissButton = { TextButton(onClick = { confirm = null }) { Text("取消") } }) }
}

@Composable private fun StudioStorage(vm: StudioModel) {
    val context = LocalContext.current
    var report by remember { mutableStateOf<StorageUsageReport?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    var reading by remember { mutableStateOf(false) }
    LaunchedEffect(refresh) { reading = true
        try { report = StorageUsageRepository(context).scan() } catch (_: Exception) { vm.error = "读取存储占用失败" }
        finally { reading = false }
    }
    StudioCard("空间概览") {
        StudioStatus("剩余空间", Formatter.formatFileSize(context, context.filesDir.usableSpace))
        report?.app?.let { StudioStatus("应用安装", Formatter.formatFileSize(context, it.app)); StudioStatus("应用数据", Formatter.formatFileSize(context, it.data)) }
        TextButton(onClick = { refresh++ }, enabled = !reading) { Text(if (reading) "正在统计…" else "重新统计") }
    }
    report?.groups?.forEach { group -> StudioCard(group.title, group.scope) {
        StudioStatus("占用", Formatter.formatFileSize(context, group.bytes)); StudioStatus("文件数", group.files.toString())
        if (!group.complete) Text("统计未遍历全部内容，实际占用可能更多。", style = MaterialTheme.typography.bodySmall)
    } }
    StudioCard { StudioTile("管理快照", "在备份页删除不再需要的快照", { vm.go(StudioPage.BACKUP) })
        Text("系统的「清除数据」会删除 QQ 登录、模型配置和机器人数据。", style = MaterialTheme.typography.bodySmall) }
}

@Composable private fun StudioBackground(vm: StudioModel) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var recovery by remember { mutableStateOf(BackgroundRecovery.enabled(context)) }
    var exempt by remember { mutableStateOf(context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)) }
    DisposableEffect(lifecycle, context) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                exempt = context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    fun open(intent: Intent) { runCatching { context.startActivity(intent) }.onFailure { vm.error = "系统没有提供此设置入口，请在应用信息中手动设置" } }
    val colorOs = listOf(android.os.Build.MANUFACTURER, android.os.Build.BRAND).any { it.contains("oneplus", true) || it.contains("oppo", true) || it.contains("realme", true) }
    StudioCard("保持在线") {
        val reconnect = remember { AutoReconnectSettings(context) }
        var autoReconnect by remember { mutableStateOf(reconnect.enabled()) }
        StudioSwitch("掉线后自动重连", "优先修复消息通道。手动停止的服务会保持关闭。", autoReconnect, !vm.busy) { value ->
            runCatching { reconnect.setEnabled(value); autoReconnect = value }
                .onFailure { vm.error = "自动重连设置未能保存，请重试" }
        }
        StudioInsetDivider()
        val alerts = remember(context) { ConnectionAlerts(context) }
        var disconnectAlerts by remember { mutableStateOf(alerts.enabled()) }
        StudioSwitch("掉线通知", "QQ 或消息通道断开、恢复时提醒我。", disconnectAlerts, !vm.busy) { value ->
            runCatching { alerts.setEnabled(value); disconnectAlerts = value }
                .onFailure { vm.error = "掉线通知设置未能保存，请重试" }
        }
        StudioInsetDivider()
        StudioSwitch("开机后恢复服务", "解锁后恢复先前运行的服务，终端命令除外。", recovery) { value ->
            if (BackgroundRecovery.setEnabled(context, value)) recovery = value else vm.error = "设置未能保存，请重试"
        }
    }
    StudioCard("系统权限") {
        StudioStatus("电池优化", if (exempt) "已豁免" else "尚未豁免", exempt)
        if (!exempt) LiquidOutlinedButton(onClick = { open(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))) }, Modifier.fillMaxWidth()) { Text("申请电池优化豁免") }
        LiquidOutlinedButton(onClick = { open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}"))) }, Modifier.fillMaxWidth()) { Text("应用信息与后台权限") }
        LiquidOutlinedButton(onClick = { open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)) }, Modifier.fillMaxWidth()) { Text("运行通知设置") }
        if (colorOs) Text("ColorOS 还需要在「应用启动管理」中允许鲸语自启动和关联启动，并在最近任务中锁定应用，否则后台仍可能被系统结束。", style = MaterialTheme.typography.bodySmall)
        else Text("部分手机还需要在系统中允许自启动，并在最近任务中锁定应用。强行停止应用后，需要你手动再打开。", style = MaterialTheme.typography.bodySmall)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable private fun StudioAppearance() {
    val context = LocalContext.current
    val preferences = remember { context.getSharedPreferences("bigfish-ui", 0) }
    var theme by remember { mutableStateOf(preferences.getString("theme", "system")) }
    var dynamicColor by remember { mutableStateOf(preferences.getBoolean("dynamic_color", false)) }
    var reduced by remember { mutableStateOf(preferences.getBoolean("reduce_motion", false)) }
    var large by remember { mutableStateOf(preferences.getBoolean("large_text", false)) }
    var chatSize by remember { mutableIntStateOf(preferences.getInt("chat_size", 17)) }
    StudioCard("文字大小") {
        StudioSwitch("放大界面文字", "菜单、说明和按钮随系统字号一起放大。", large) { value ->
            large = value
            preferences.edit().putBoolean("large_text", value).apply()
        }
        StudioInsetDivider()
        Text("聊天字号", style = MaterialTheme.typography.bodyLarge)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(14 to "紧凑", 17 to "标准", 20 to "大字").forEach { (size, label) ->
                LiquidChoice(chatSize == size || (chatSize == 16 && size == 17) || (chatSize == 18 && size == 20), {
                    chatSize = size
                    preferences.edit().putInt("chat_size", size).apply()
                }, { Text(label) })
            }
        }
        Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.medium) {
            Text("海风刚好，今天想聊些什么？", Modifier.padding(14.dp), style = chatTextStyle(chatSize))
        }
    }
    StudioCard("主题") {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("system" to "跟随系统", "light" to "浅色", "dark" to "深色").forEach { (id, label) ->
                LiquidChoice(theme == id, { theme = id; preferences.edit().putString("theme", id).apply() }, { Text(label) })
            }
        }
        if (android.os.Build.VERSION.SDK_INT >= 31) StudioSwitch("背景跟随壁纸颜色", "", dynamicColor) { value ->
            dynamicColor = value
            preferences.edit().putBoolean("dynamic_color", value).apply()
        }
        StudioSwitch("减少动态效果", "关闭底栏过渡、回弹和海面动效。", reduced) { value ->
            reduced = value
            preferences.edit().putBoolean("reduce_motion", value).apply()
        }
    }
}

@Composable private fun StudioAccount(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val context = LocalContext.current
    val enabled = !vm.busy && !state.busy
    var username by rememberSaveable { mutableStateOf("astrbot") }
    var password by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var newPassword by remember { mutableStateOf("") }
    var confirmReset by remember { mutableStateOf(false) }
    StudioCard("连接本机引擎", "首次登录可填入初始密码。已经改过密码时，请输入自己设置的密码。") {
        LiquidOutlinedButton(onClick = { vm.run("读取初始密码") {
            val initial = withContext(Dispatchers.IO) { WebUiCredentials.initialLogin(context, ServiceId.ASTRBOT) }
                ?: error("当前没有可用的初始密码。请使用已设置的密码，或在本页重置后台密码。")
            username = initial.username
            password = initial.password
        } }, Modifier.fillMaxWidth(), enabled = enabled && state.componentsReady) { Text("填入初始密码") }
        StudioField(username, { username = it }, "管理用户名")
        StudioField(password, { password = it }, "管理密码", secret = true)
        StudioField(code, { code = it }, "两步验证码（未启用可留空）", secret = true)
        LiquidButton(onClick = { vm.run("登录本机引擎") {
            val changeRequired = vm.api.login(username, password, code)
            code = ""
            if (!changeRequired) password = ""
            vm.notice = if (changeRequired) "已登录，请在下方设置新的管理密码" else "本机连接已建立"
        } }, Modifier.fillMaxWidth(), enabled = enabled && username.isNotBlank() && password.isNotBlank()) { Text("登录") }
    }
    StudioCard("更换管理密码", "仅修改本机引擎的管理账号，不影响 QQ 账号密码。") {
        Text("更换密码前，请在上方再次填写当前管理密码。", style = MaterialTheme.typography.bodySmall)
        StudioField(newPassword, { newPassword = it }, "新管理密码", secret = true, hint = "请使用至少 12 位的大小写字母、数字与符号")
        LiquidOutlinedButton(onClick = { vm.run("更新管理密码") {
            vm.api.bot("/api/auth/account/edit", "POST", JSONObject().put("password", password).put("new_password", newPassword).put("confirm_password", newPassword).put("new_username", username))
            password = ""; newPassword = ""; vm.notice = "管理密码已更新"
        } }, Modifier.fillMaxWidth(), enabled = enabled && newPassword.isNotBlank() && password.isNotBlank()) { Text("更新密码") }
        LiquidOutlinedButton(onClick = { confirmReset = true }, Modifier.fillMaxWidth(),
            enabled = enabled && state.componentsReady) { Text(AppText.get(R.string.credentials_reset_password)) }
    }
    if (confirmReset) AlertDialog(
        onDismissRequest = { confirmReset = false },
        title = { Text(AppText.get(R.string.credentials_reset_password)) },
        text = { Text(AppText.get(R.string.credentials_reset_astrbot_notice)) },
        confirmButton = { TextButton(onClick = {
            confirmReset = false
            password = ""
            code = ""
            newPassword = ""
            vm.error = null
            vm.notice = null
            command("reset-webui-password", ServiceId.ASTRBOT)
        }, enabled = enabled) { Text(AppText.get(R.string.credentials_reset_confirm)) } },
        dismissButton = { TextButton(onClick = { confirmReset = false }) { Text(AppText.get(R.string.ui_cancel)) } },
    )
}

@Composable private fun StudioArtwork(vm: StudioModel) {
    val context = LocalContext.current
    var text by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { text = withContext(Dispatchers.IO) { runCatching { context.assets.open("bigfish/artwork.txt").bufferedReader().use { it.readText() } }.getOrDefault("形象来源请见开源声明") } }
    StudioCard("鲸鱼娘形象") { Text(text, style = MaterialTheme.typography.bodySmall) }
}

@Composable private fun StudioLicenses(vm: StudioModel) {
    val context = LocalContext.current
    var names by remember { mutableStateOf(emptyList<String>()) }
    var query by rememberSaveable { mutableStateOf("") }
    var content by remember { mutableStateOf<Pair<String, String>?>(null) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) vm.run("保存开源声明") { withContext(Dispatchers.IO) {
            requireNotNull(context.contentResolver.openOutputStream(uri, "wt")) { "无法写入目标文件" }.use { output -> context.assets.open("third-party/notices.zip").use { it.copyTo(output) } }
        }; vm.notice = "开源声明已保存" }
    }
    LaunchedEffect(Unit) { runCatching { withContext(Dispatchers.IO) {
        val list = JSONObject(context.assets.open("third-party/manifest.json").bufferedReader().use { it.readText() }).getJSONArray("names")
        List(list.length()) { list.getString(it) }
    } }.onSuccess { names = it }.onFailure { vm.error = "此构建未包含完整许可材料，请使用完整发布包" } }
    StudioCard("开源贡献者", "mzbgq 维护本应用界面；底层组件与社区作品保留各自作者和许可。") {
        StudioField(query, { query = it }, "搜索项目与许可", clearable = true)
        LiquidOutlinedButton(onClick = { export.launch("WhaleTalk-open-source-notices.zip") }, Modifier.fillMaxWidth()) { Text("导出全部许可") }
    }
    val filtered = names.filter { query.isBlank() || it.contains(query, true) }
    filtered.take(80).forEach { name -> StudioCard {
        TextButton(onClick = { vm.run("读取开源声明") {
            val text = withContext(Dispatchers.IO) {
                ZipInputStream(context.assets.open("third-party/notices.zip")).use { zip ->
                    var entry = zip.nextEntry
                    while (entry != null) {
                        if (entry.name == name) return@use zip.readBytes().toString(Charsets.UTF_8).take(120_000)
                        entry = zip.nextEntry
                    }; "未找到此材料，请导出完整声明查看"
                }
            }; content = name to text
        } }) { Text(name) }
    } }
    if (filtered.size > 80) Text("请搜索具体项目，或导出全部 ${names.size} 份材料。", style = MaterialTheme.typography.bodySmall)
    content?.let { (name, text) -> AlertDialog(onDismissRequest = { content = null }, title = { Text(name) }, text = {
        SelectionContainer { Text(text, Modifier.heightIn(max = 440.dp).verticalScroll(rememberScrollState()), style = MaterialTheme.typography.bodySmall) }
    }, confirmButton = { TextButton(onClick = { content = null }) { Text("关闭") } }) }
}

@Composable private fun WorkbenchTasks() {
    val context = LocalContext.current
    val directory = remember { java.io.File(context.filesDir, "persistent/manager/workbench") }
    var job by remember { mutableStateOf("") }
    var status by remember { mutableStateOf("等待任务") }
    var error by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    LaunchedEffect(directory) {
        while (isActive) {
            val record = withContext(Dispatchers.IO) {
                runCatching { JSONObject(java.io.File(directory, "status.json").readText()) }.getOrNull()
            }
            job = record?.optString("id").orEmpty()
            status = record?.optString("state") ?: "等待任务"
            delay(800)
        }
    }
    StudioCard("鱼鱼工作台", "在主人 QQ 私聊中让鱼鱼检查 Linux、处理文件或逛 B 站。") {
        Text(status)
        LiquidOutlinedButton(onClick = {
            val selected = job
            scope.launch {
                error = withContext(Dispatchers.IO) {
                    runCatching {
                        val tmp = java.io.File.createTempFile("cancel-", ".tmp", directory)
                        tmp.writeText(selected)
                        android.system.Os.rename(tmp.path, java.io.File(directory, "cancel").path)
                    }.exceptionOrNull()?.let { "停止请求写入失败" }.orEmpty()
                }
            }
        }, enabled = job.isNotEmpty() && status in setOf("待确认", "运行中")) { Text("停止鱼鱼任务") }
        if (error.isNotEmpty()) Text(error)
    }
}

@Composable private fun StudioTerminal(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    WorkbenchTasks()
    val terminal by TerminalStore.state.collectAsStateWithLifecycle()
    var input by remember { mutableStateOf("") }
    var text by remember { mutableStateOf("") }
    LaunchedEffect(terminal.selectedId) {
        var generation = -1L; var sequence = 0L; val bytes = ByteArrayOutputStream()
        TerminalStore.resize(72, 24)
        while (isActive) {
            val output = TerminalStore.output(generation, sequence)
            val rendered = withContext(Dispatchers.Default) {
                if (output.optBoolean("reset")) bytes.reset()
                generation = output.optLong("generation"); sequence = output.optLong("sequence")
                val chunk = output.optString("data")
                if (chunk.isNotEmpty()) bytes.write(Base64.decode(chunk, Base64.DEFAULT))
                if (bytes.size() > 65536) {
                    val raw = bytes.toByteArray()
                    var start = (raw.size - 32768).coerceAtLeast(0)
                    while (start < raw.size && (raw[start].toInt() and 0xC0) == 0x80) start++
                    bytes.reset()
                    bytes.write(raw, start, raw.size - start)
                }
                bytes.toString("UTF-8")
                    .replace(Regex("\\u001B\\[[0-?]*[ -/]*[@-~]"), "")
                    .replace(Regex("\\u001B\\][^\\u0007]*\\u0007"), "")
                    .replace("\r", "")
            }
            text = rendered
            delay(500)
        }
    }
    StudioCard("本机终端", "命令在内置运行环境执行。只执行你理解的命令。") {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            terminal.sessions.forEachIndexed { index, session -> LiquidChoice(terminal.selectedId == session.id, { TerminalStore.select(session.id) }, { Text("终端 ${index + 1}") }) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiquidOutlinedButton(onClick = { command("terminal-new", null) }, enabled = state.componentsReady && !state.busy) { Text("新建终端") }
            LiquidOutlinedButton(onClick = { command("terminal-stop", null) }, enabled = terminal.running) { Text("停止") }
        }
    }
    StudioCard { SelectionContainer { Text(text.ifBlank { "创建终端后，输出会显示在这里。" }, Modifier.heightIn(min = 180.dp, max = 400.dp).verticalScroll(rememberScrollState()), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) } }
    StudioCard {
        StudioField(
            input,
            { input = it },
            "输入命令",
            enabled = terminal.running,
            onDone = {
                if (terminal.running && input.isNotEmpty()) {
                    TerminalStore.input(input + "\r")
                    input = ""
                }
            },
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiquidButton(onClick = { TerminalStore.input(input + "\r"); input = "" }, enabled = terminal.running) { Text("执行") }
            LiquidOutlinedButton(onClick = { TerminalStore.input("\u0003") }, enabled = terminal.running) { Text("Ctrl+C") }
            LiquidOutlinedButton(onClick = { TerminalStore.clearScreen() }) { Text("清屏") }
        }
    }
}

@Composable private fun StudioExtensions(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val ssh by SshStore.state.collectAsStateWithLifecycle()
    val desktop by DesktopStore.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var port by rememberSaveable { mutableStateOf("8022") }
    var password by remember { mutableStateOf("") }
    StudioCard("SSH 连接", "默认仅允许本机连接。保存密码后，按需启动。") {
        StudioField(port, { port = it }, "本机端口", numeric = true)
        StudioField(password, { password = it }, "SSH 密码", secret = true)
        LiquidOutlinedButton(onClick = { vm.run("保存 SSH 配置") {
            val value = port.toIntOrNull(); require(value != null && value in 1024..65535) { "端口需在 1024 至 65535 之间" }
            RuntimeService.command(context, "ssh-save", sshPort = value, sshLan = false, sshPassword = password.ifBlank { null }); password = ""
        } }, enabled = !state.busy && !vm.busy) { Text("保存本机连接设置") }
        LiquidButton(onClick = { command(if (ssh.running) "ssh-stop" else "ssh-start", null) }, enabled = !state.busy && state.componentsReady) { Text(if (ssh.running) "停止 SSH" else "启动 SSH") }
        ssh.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
    StudioCard("图形桌面", "QQ 服务运行时，登录桌面由 QQ 服务统一管理。") {
        val qqOwnsDesktop = state.services.getValue(ServiceId.SNOWLUMA).desiredRunning
        if (qqOwnsDesktop) StudioTile("打开 QQ 登录画面", "在手机界面操作本机 QQ", { vm.go(StudioPage.QQ) })
        StudioStatus("桌面状态", if (desktop.running) "运行中" else "已停止", desktop.running)
        LiquidOutlinedButton(onClick = { command(if (desktop.running) "desktop-stop" else "desktop-start", null) }, enabled = !state.busy && state.componentsReady && !qqOwnsDesktop) { Text(if (desktop.running) "停止图形桌面" else "启动图形桌面") }
        if (desktop.webUiReady) LiquidOutlinedButton(onClick = {
            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(DesktopRepository.WEB_UI_URL))) }.onFailure { vm.error = "未找到浏览器" }
        }) { Text("在浏览器打开桌面") }
        desktop.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}

@Composable private fun StudioAppUpdateCard() {
    val context = LocalContext.current
    val update by AppUpdateStore.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var checking by remember { mutableStateOf(false) }
    val uriHandler = androidx.compose.ui.platform.LocalUriHandler.current
    StudioCard("检查更新", "对照本仓库的 GitHub Releases。不会自动下载或安装。") {
        Text("当前版本 ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.bodySmall)
        update?.message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        LiquidButton(onClick = {
            if (checking) return@LiquidButton
            checking = true
            scope.launch {
                try { withContext(Dispatchers.IO) { AppUpdateChecker(context).check() } }
                finally { checking = false }
            }
        }, Modifier.fillMaxWidth(), enabled = !checking) { Text(if (checking) "正在检查…" else "检查更新") }
        val candidate = update?.candidate
        if (candidate != null) {
            Text("发现 ${candidate.versionName}" + (candidate.apkBytes?.let { "，安装包约 ${it / 1024 / 1024} MiB" } ?: ""), style = MaterialTheme.typography.bodySmall)
            val previewNotes = candidate.notes.trim()
            if (previewNotes.isNotBlank()) {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.surfaceContainer,
                ) {
                    Text(
                        previewNotes.take(400) + if (previewNotes.length > 400) "…" else "",
                        Modifier.fillMaxWidth().padding(12.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            LiquidOutlinedButton(onClick = { uriHandler.openUri(candidate.pageUrl) }, Modifier.fillMaxWidth()) { Text("打开下载页") }
        }
    }
}
