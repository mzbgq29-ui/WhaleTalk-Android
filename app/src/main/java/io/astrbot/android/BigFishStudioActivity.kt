// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import android.net.Uri
import android.provider.Settings
import android.text.format.Formatter
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.astrbot.android.core.*
import io.astrbot.android.runtime.*
import kotlinx.coroutines.*
import org.json.JSONObject

/** Product UI. Runtime code is a dependency; upstream Android screens are never launched. */
open class BigFishStudioActivity : ComponentActivity() {
    private val model by viewModels<StudioModel>()
    private var firstCreation = false
    private val notifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }
    private fun command(operation: String, id: ServiceId? = null) {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
        runCatching { RuntimeService.command(this, operation, id) }.onFailure { model.error = "任务未能启动，请检查后台运行权限" }
    }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState); firstCreation = savedInstanceState == null; enableEdgeToEdge()
        setContent { BigFishTheme { StudioApp(model, ::command) { if (isTaskRoot) moveTaskToBack(true) else finish() } } }
    }
    @OptIn(ExperimentalMaterial3Api::class)
    @Composable private fun StudioApp(vm: StudioModel, command: (String, ServiceId?) -> Unit, exit: () -> Unit) {
        val state by RuntimeStore.state.collectAsStateWithLifecycle()
        val keyboard = WindowInsets.ime.getBottom(LocalDensity.current) > 0
        val roots = listOf(StudioPage.HOME, StudioPage.CHAT, StudioPage.TOOLS, StudioPage.ME)
        val root = vm.page in roots
        val context = LocalContext.current
        val diagnostics = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
            if (uri != null) RuntimeService.command(context, "export-diagnostics", sourceUri = uri.toString())
        }
        BackHandler { if (!vm.back()) { if (!root && vm.page != StudioPage.SETUP) vm.go(StudioPage.HOME, true) else exit() } }
        LaunchedEffect(vm.loaded) {
            if (vm.loaded && firstCreation) {
                val requested = intent.getStringExtra("studioPage")
                val old = intent.getStringExtra("openSettingsRoute")
                val route = StudioPage.entries.firstOrNull { it.name == requested } ?: when {
                    intent.hasExtra("openLogService") -> StudioPage.LOGS
                    old == "BACKUPS" -> StudioPage.BACKUP
                    old == "BACKGROUND" -> StudioPage.BACKGROUND
                    old == "DIAGNOSTICS" -> StudioPage.DIAGNOSTICS
                    intent.getStringExtra("openManagerPage") == "PERSONAS" -> StudioPage.PERSONAS
                    intent.getBooleanExtra("editModel", false) -> StudioPage.MODEL
                    else -> null
                }
                if (route != null) vm.go(route)
            }
        }
        LaunchedEffect(Unit) {
            withContext(Dispatchers.IO) { runCatching { AppUpdateChecker(context).checkIfDue() } }
        }
        LaunchedEffect(state.completedOperation, state.busy) {
            if (!state.busy) vm.onConfigOperationCompleted(state.completedOperation, state.error == null)
        }
        vm.configPreview?.let { preview ->
            val running = state.services.getValue(ServiceId.ASTRBOT).desiredRunning
            AlertDialog(
                onDismissRequest = vm::closeConfigPreview,
                title = { Text("应用设置") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text("改动：" + preview.changes.joinToString("、"))
                        Text(when {
                            preview.firstSetup -> "首次配置会启动 AstrBot。QQ 消息通道需要更新时，正在运行的 QQ 服务也会重启。"
                            running -> "现在应用会重启 AstrBot，QQ 继续运行。"
                            else -> "现在应用会保存设置，服务保持停止。"
                        })
                        if (!preview.firstSetup) {
                            TextButton(onClick = { vm.confirmConfig(deferred = true) }, enabled = !state.busy) {
                                Text("下次启动时应用")
                            }
                        }
                    }
                },
                confirmButton = {
                    TextButton(onClick = { vm.confirmConfig(deferred = false) }, enabled = !state.busy) { Text("现在应用") }
                },
                dismissButton = { TextButton(onClick = vm::closeConfigPreview) { Text("取消") } },
            )
        }
        vm.verificationFailure?.let { failure ->
            AlertDialog(
                onDismissRequest = vm::closeVerificationFailure,
                title = { Text("直连测试未通过") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(failure.reason)
                        Text(
                            "直连测试由手机端直接发起，不会经过 AstrBot 插件。如果该服务依赖自定义请求头或 AstrBot 社区插件（如 OpenCode 请求头插件），可以先跳过测试并保存，再到聊天页验证。",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                },
                confirmButton = {
                    TextButton(
                        onClick = { vm.confirmConfig(deferred = failure.deferred, skipVerification = true) },
                        enabled = !state.busy && !vm.busy,
                    ) { Text("跳过测试并保存") }
                },
                dismissButton = { TextButton(onClick = vm::closeVerificationFailure) { Text("返回修改") } },
            )
        }
        val dockVisible = root && !keyboard
        val dockInset = if (dockVisible) 92.dp else 0.dp
        val qq = state.services.getValue(ServiceId.SNOWLUMA)
        val bot = state.services.getValue(ServiceId.ASTRBOT)
        val headerOnline = qq.qq == QqState.ONLINE && qq.oneBot == OneBotState.CONNECTED && qq.ready && bot.ready
        Box(Modifier.fillMaxSize()) {
            Scaffold(
                containerColor = MaterialTheme.colorScheme.background,
                topBar = {
                    Column {
                        TopAppBar(
                            colors = TopAppBarDefaults.topAppBarColors(
                                containerColor = MaterialTheme.colorScheme.background,
                                scrolledContainerColor = MaterialTheme.colorScheme.background,
                            ),
                            title = {
                                Text(
                                    when (vm.page) {
                                        StudioPage.HOME -> "鲸语"
                                        StudioPage.CHAT -> vm.chatTitle
                                        else -> vm.page.title
                                    },
                                    maxLines = 1,
                                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                    style = if (vm.page == StudioPage.CHAT) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge,
                                    fontWeight = FontWeight.Bold,
                                )
                            },
                            navigationIcon = {
                                if (!root) {
                                    IconButton(onClick = { if (!vm.back()) vm.go(StudioPage.HOME, true) }) {
                                        Icon(
                                            painter = painterResource(R.drawable.ic_back),
                                            contentDescription = "返回",
                                        )
                                    }
                                }
                            },
                            actions = {
                                if (vm.page == StudioPage.CHAT) ChatHeaderActions(vm)
                                if (vm.page == StudioPage.HOME) {
                                    val pillText = when {
                                        headerOnline -> "QQ 在线"
                                        bot.ready -> "本机就绪"
                                        state.busy || vm.busy -> "处理中"
                                        state.services.values.any { it.desiredRunning } -> "连接中"
                                        else -> "未启动"
                                    }
                                    val pillTone = when {
                                        headerOnline || bot.ready -> StudioBadgeTone.OK
                                        state.busy || vm.busy -> StudioBadgeTone.BUSY
                                        else -> StudioBadgeTone.NEUTRAL
                                    }
                                    Box(
                                        Modifier
                                            .padding(end = 12.dp)
                                            .clip(CircleShape)
                                            .clickable(role = Role.Button) { vm.go(StudioPage.SERVICES) },
                                    ) {
                                        StudioBadge(pillText, pillTone)
                                    }
                                }
                            },
                        )
                        if (vm.busy || state.busy) {
                            Surface(
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp),
                                shape = MaterialTheme.shapes.medium,
                                color = MaterialTheme.colorScheme.surface,
                                border = BorderStroke(0.75.dp, MaterialTheme.colorScheme.outlineVariant),
                            ) {
                                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    PrepareProgressBar(state, fallback = if (vm.busy) vm.task else state.phase, saving = vm.busy)
                                    TextButton(onClick = { if (vm.busy) vm.cancel() else command("stop", null) }) {
                                        Text(if (vm.busy) "取消当前操作" else "取消任务并停止服务")
                                    }
                                }
                            }
                        }
                    }
                },
            ) { padding ->
                Column(
                    Modifier
                        .fillMaxSize()
                        .padding(padding)
                        .clipToBounds()
                        .imePadding(),
                ) {
                    (vm.error ?: state.error)?.let { text ->
                        Surface(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 12.dp),
                            shape = RoundedCornerShape(18.dp),
                            color = MaterialTheme.colorScheme.errorContainer,
                            border = BorderStroke(0.75.dp, MaterialTheme.colorScheme.error.copy(alpha = 0.25f)),
                        ) {
                            Column(Modifier.padding(start = 14.dp, end = 8.dp, top = 12.dp, bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer)
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                                    TextButton(onClick = { vm.go(StudioPage.LOGS) }) { Text("日志") }
                                    TextButton(onClick = { diagnostics.launch("WhaleTalk-diagnostics.zip") }) { Text("导出诊断包") }
                                    if (vm.error != null) TextButton(onClick = { vm.error = null }) { Text("关闭") }
                                }
                            }
                        }
                    }
                    vm.notice?.let {
                        Surface(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp),
                            shape = RoundedCornerShape(14.dp),
                            color = MaterialTheme.colorScheme.primaryContainer,
                        ) {
                            Row(
                                Modifier.fillMaxWidth().padding(start = 14.dp, end = 6.dp, top = 4.dp, bottom = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    it,
                                    Modifier.weight(1f).padding(vertical = 6.dp),
                                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                                TextButton(onClick = { vm.notice = null }) { Text("关闭") }
                            }
                        }
                    }
                    if (vm.page == StudioPage.CHAT) StudioChat(vm, dockInset)
                    else if (vm.page == StudioPage.FISH_LETTERS) StudioFishLetters(dockInset)
                    else if (vm.page == StudioPage.PERSONA_LIBRARY) StudioPersonaLibrary(vm, dockInset)
                    else key(vm.page) {
                        Column(
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(rememberScrollState())
                                .padding(horizontal = 16.dp)
                                .padding(top = 4.dp, bottom = dockInset + 24.dp),
                            verticalArrangement = Arrangement.spacedBy(14.dp),
                        ) {
                            when (vm.page) {
                                StudioPage.HOME -> StudioHome(vm, state, command)
                                StudioPage.SETUP -> StudioSetup(vm, state, command)
                                StudioPage.MODEL -> StudioModelPage(vm, state)
                                StudioPage.PROVIDERS -> StudioProviders(vm)
                                StudioPage.ENGINE -> StudioEngineSettings(vm)
                                StudioPage.CAPABILITIES -> StudioCapabilities(vm)
                                StudioPage.PLUGIN_MARKET -> StudioPluginMarket(vm)
                                StudioPage.QQ -> StudioQQ(vm, state, command)
                                StudioPage.ACCESS -> StudioAccess(vm, state)
                                StudioPage.TOOLS -> StudioTools(vm)
                                StudioPage.ME -> StudioMe(vm)
                                StudioPage.SERVICES -> StudioServices(vm, state, command)
                                StudioPage.PERSONAS, StudioPage.HISTORY, StudioPage.SESSIONS, StudioPage.PLUGINS,
                                StudioPage.KNOWLEDGE, StudioPage.SCHEDULE, StudioPage.STATS -> StudioCollection(vm, state)
                                else -> StudioMaintenance(vm, state, command)
                            }
                        }
                    }
                }
            }
            AnimatedVisibility(
                visible = dockVisible,
                enter = if (LocalReduceMotion.current) androidx.compose.animation.EnterTransition.None else fadeIn() + slideInVertically { it / 2 },
                exit = if (LocalReduceMotion.current) androidx.compose.animation.ExitTransition.None else fadeOut() + slideOutVertically { it / 2 },
                modifier = Modifier.align(Alignment.BottomCenter),
            ) {
                LiquidGlassBottomBar(
                    items = roots,
                    selected = vm.page,
                    onSelect = { vm.go(it, true) },
                    label = { it.title },
                    icon = { page, focused ->
                        StudioGlyph(page.title, color = LocalContentColor.current, selected = focused)
                    },
                )
            }
        }
    }
}

@Composable private fun StudioHome(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val qq = state.services.getValue(ServiceId.SNOWLUMA)
    val bot = state.services.getValue(ServiceId.ASTRBOT)
    val fish by rememberFishCompanionState()
    val fishBrowsing = bot.ready && fish.browsing
    val online = qq.qq == QqState.ONLINE && qq.oneBot == OneBotState.CONNECTED && qq.ready && bot.ready
    val reconnect by AutoReconnectStore.state.collectAsStateWithLifecycle()
    val running = state.services.values.any { it.desiredRunning }
    val needsSetup = !state.componentsReady || !vm.configured
    val enabled = !state.busy && !vm.busy && vm.loaded
    val localReady = bot.ready && !needsSetup && !vm.pendingConfig
    val title = when {
        !vm.loaded -> "正在读取状态"
        needsSetup -> "欢迎来到鲸语"
        vm.pendingConfig -> "模型配置待应用"
        localReady -> when (java.util.Calendar.getInstance().get(java.util.Calendar.HOUR_OF_DAY)) {
            in 5..10 -> "早上好"
            in 11..13 -> "中午好"
            in 14..17 -> "下午好"
            else -> "晚上好"
        }
        bot.desiredRunning -> "正在连接引擎"
        else -> "开始本机对话"
    }
    val action = when {
        !vm.loaded -> "请稍候"
        needsSetup -> "开始设置"
        vm.pendingConfig -> "查看待应用配置"
        localReady -> if (vm.receivedChatReply || vm.messages.isNotEmpty()) "继续对话" else "试发第一句话"
        bot.desiredRunning -> "查看运行详情"
        else -> "启动本机对话"
    }
    val colors = MaterialTheme.colorScheme
    Box(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.extraLarge)) {
        StudioSea(Modifier.matchParentSize())
        Column(Modifier.fillMaxWidth().padding(20.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Box(Modifier.size(62.dp).clip(MaterialTheme.shapes.large)
                    .clickable(role = Role.Button, onClickLabel = "打开鱼鱼来信") { vm.go(StudioPage.FISH_LETTERS) }) {
                    StudioFishMascot(fishBrowsing, Modifier.fillMaxSize())
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(title, style = MaterialTheme.typography.titleLarge, color = colors.onSurface)
                    Text(
                        when {
                            !vm.loaded -> "正在检查运行环境"
                            needsSetup -> "准备环境，配置模型，就能开始聊天"
                            vm.pendingConfig -> "应用改动后再试聊"
                            localReady -> vm.model
                            else -> "本机聊天无需登录 QQ"
                        },
                        maxLines = 2, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant,
                    )
                }
            }
            LiquidButton(
                onClick = {
                    when {
                        needsSetup || vm.pendingConfig -> vm.go(StudioPage.SETUP)
                        localReady -> vm.go(StudioPage.CHAT, true)
                        bot.desiredRunning -> vm.go(StudioPage.SERVICES)
                        else -> command("start", ServiceId.ASTRBOT)
                    }
                },
                modifier = Modifier.fillMaxWidth(), enabled = enabled,
            ) { Text(action) }
        }
    }
    StudioPendingConfig(vm, enabled)
    StudioCard {
        StudioTile("人设仓库", "选择角色，或导入酒馆角色卡", { vm.go(StudioPage.PERSONA_LIBRARY) }, iconRes = R.drawable.ic_persona)
        StudioInsetDivider(46.dp)
        val fishStatus = when {
            fishBrowsing -> "鱼鱼正在挑内容"
            fish.hasNewLetter -> "鱼鱼有新来信"
            fish.letters.isNotEmpty() -> "鱼鱼在休息 · 回看日记与来信"
            else -> "鱼鱼在休息 · 来信与日记"
        }
        StudioTile("鱼鱼来信", fishStatus, { vm.go(StudioPage.FISH_LETTERS) }, iconRes = R.drawable.ic_document)
    }
    StudioSectionHeader("服务与连接")
    StudioCard {
        StudioTile("运行详情", if (bot.ready) "思考引擎已就绪" else "组件状态、资源用量和启停",
            { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
        StudioInsetDivider(46.dp)
        val qqLabel = when {
            online -> qqAccountLabel(state, qq)
            reconnect.exhausted -> "自动重连已暂停"
            !qq.desiredRunning && !qq.ready -> "可选 · 未启用"
            else -> qqAccountLabel(state, qq)
        }
        StudioTile("QQ 登录", qqLabel, { vm.go(StudioPage.QQ) }, iconRes = R.drawable.ic_bot)
        if (qq.desiredRunning || qq.ready || reconnect.exhausted) {
            StudioInsetDivider(46.dp)
            val channel = if (reconnect.delayMillis != null) "等待第 ${reconnect.attempt} 次重连" else channelLabel(state, qq)
            StudioTile("消息通道", channel, { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_link)
        }
        StudioInsetDivider(46.dp)
        StudioTile("云端模型", if (vm.configured) vm.model else "尚未配置", { vm.go(StudioPage.MODEL) }, iconRes = R.drawable.ic_ai)
    }
    StudioCard {
        StudioTile("为什么没回复？", "检查模型、消息通道和回复规则", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_info)
        StudioInsetDivider(46.dp)
        StudioTile("回复规则", "允许名单和唤醒方式", { vm.go(StudioPage.ACCESS) }, iconRes = R.drawable.ic_persona)
    }
    if (!needsSetup) {
        LiquidOutlinedButton(onClick = { command(if (running) "stop" else "start", null) },
            modifier = Modifier.fillMaxWidth(), enabled = enabled) {
            Text(if (running) "停止服务" else "启动全部服务")
        }
        TextButton(onClick = { vm.go(StudioPage.SETUP) }) { Text("继续初次设置") }
    }
    StudioHomeUpdateBanner()
}

@Composable private fun StudioPendingConfig(vm: StudioModel, enabled: Boolean) {
    if (!vm.pendingConfig) return
    StudioCard("有待应用的设置", accent = true) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(vm::applyPendingConfig, enabled = enabled) { Text("现在应用") }
            TextButton(vm::discardPendingConfig, enabled = enabled) { Text("丢弃草稿") }
        }
    }
}

@Composable private fun StudioSetup(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val context = LocalContext.current
    val arm = Build.SUPPORTED_ABIS.contains("arm64-v8a")
    val space = context.filesDir.usableSpace / (1024.0 * 1024 * 1024)
    val bot = state.services.getValue(ServiceId.ASTRBOT)
    val qq = state.services.getValue(ServiceId.SNOWLUMA)
    val canChat = state.componentsReady && vm.configured && !vm.pendingConfig
    val qqConnected = qq.qq == QqState.ONLINE && qq.oneBot == OneBotState.CONNECTED && qq.ready && bot.ready
    val enabled = !state.busy && !vm.busy && vm.loaded
    StudioPendingConfig(vm, enabled)
    StudioCard("1. 准备运行环境", "首次解压时请保持应用在前台。") {
        StudioStatus("运行环境", if (state.componentsReady) "已准备" else "待准备", state.componentsReady)
        StudioStatus("手机架构", if (arm) "ARM64" else "当前架构不支持", arm)
        StudioStatus("剩余空间", String.format(java.util.Locale.ROOT, "%.1f GB", space), space >= 6)
        Text("建议预留 6 GB。环境已经包含在完整安装包中。", style = MaterialTheme.typography.bodySmall)
        if (!BuildConfig.BUNDLED_RUNTIME) {
            Text("当前是验证包。请安装完整 ARM64 APK 后再准备环境。", style = MaterialTheme.typography.bodySmall)
        }
        LiquidButton(onClick = { command("initialize", null) }, Modifier.fillMaxWidth(), enabled = enabled && arm && BuildConfig.BUNDLED_RUNTIME) {
            Text(if (state.componentsReady) "重新检查环境" else "准备环境")
        }
    }
    StudioCard("2. 保存云端模型", "从服务商控制台获取 API 地址、模型名称和 API Key。") {
        StudioTile("配置云端模型", "首次本机聊天可以留空主人 QQ，查看改动后选择「现在应用」", { vm.go(StudioPage.MODEL) },
            if (vm.pendingConfig) "待应用" else if (vm.configured) "已保存" else null, iconRes = R.drawable.ic_ai)
    }
    StudioCard("3. 试发第一句话", "本机对话无需登录 QQ。收到回复后，再试 QQ 收发。") {
        when {
            !canChat -> Text("请先准备环境并应用模型配置。")
            bot.ready -> StudioTile("打开本机对话", if (vm.receivedChatReply) "已收到文字回复，可以继续聊天" else "发送「你好」，收到回复后可返回这里", { vm.go(StudioPage.CHAT) }, iconRes = R.drawable.ic_ai)
            bot.desiredRunning -> StudioTile("查看运行详情", "等思考引擎就绪后即可打开对话", { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
            else -> LiquidOutlinedButton(onClick = { command("start", ServiceId.ASTRBOT) }, Modifier.fillMaxWidth(), enabled = enabled) { Text("启动思考引擎") }
        }
    }
    StudioCard("4. 接入 QQ（可选）", "登录画面里使用机器人小号，再用主人 QQ 给小号发私聊。") {
        StudioStatus("QQ 登录", if (qq.qq == QqState.ONLINE) "已登录" else "待登录", qq.qq == QqState.ONLINE)
        StudioStatus("消息通道", if (qqConnected) "已连通" else "等待连接", qqConnected)
        if (canChat && vm.owner.isBlank()) {
            StudioTile("绑定主人 QQ", "填写日常使用的 QQ 号并保存", { vm.go(StudioPage.MODEL) }, iconRes = R.drawable.ic_persona)
        } else if (canChat) {
            StudioTile("打开 QQ 登录", "点击「启动 QQ 服务」，按 QQ 提示登录", { vm.go(StudioPage.QQ) }, iconRes = R.drawable.ic_bot)
        } else {
            Text("模型配置应用后即可登录机器人 QQ。")
        }
        if (qqConnected) {
            StudioTile("为什么没回复？", "检查回复规则、模型和连接状态", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_link)
        }
    }
    LiquidOutlinedButton(onClick = { vm.go(StudioPage.HOME, true) }, Modifier.fillMaxWidth()) { Text("返回运行页") }
    StudioTile("使用指南", "回复规则、图片识别、人设与插件", { vm.go(StudioPage.GUIDE) }, iconRes = R.drawable.ic_document)
}

@Composable private fun StudioModelPage(vm: StudioModel, state: ManagerState) {
    val enabled = !vm.busy && !state.busy
    StudioPendingConfig(vm, enabled)
    StudioCard("云端模型", "兼容 Chat Completions 的服务均可手动配置。") {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            BigFishModelPresets.all.forEach { preset ->
                LiquidChoice(vm.endpoint == preset.endpoint, {
                    if (vm.endpoint != preset.endpoint) { vm.key = ""; vm.customHeaders = "" }
                    vm.endpoint = preset.endpoint; vm.model = preset.model
                }, { Text(preset.title) }, enabled = enabled)
            }
        }
        StudioModelHelp()
        StudioField(vm.endpoint, { if (vm.endpoint != it) { vm.key = ""; vm.customHeaders = "" }; vm.endpoint = it }, "API 地址", enabled = enabled)
        StudioField(vm.model, { vm.model = it }, "模型名称", enabled = enabled)
        StudioField(vm.key, { vm.key = it }, "API Key", secret = true, enabled = enabled,
            hint = if (vm.configured) "留空可继续使用此地址已保存的密钥" else "仅用于连接你选择的服务商")
        StudioField(vm.customHeaders, { vm.customHeaders = it }, "自定义请求头（可选）", multiline = true, enabled = enabled,
            hint = "每行一条 Name: Value，或填 JSON 对象；如 User-Agent: opencode/1.0")
        val context = androidx.compose.ui.platform.LocalContext.current
        val discoveryEndpoint = vm.endpoint
        val discoveryKey = vm.key
        val discoveryHeaders = vm.customHeaders
        StudioModelPicker(discoveryEndpoint, enabled, keyReader = {
            discoveryKey.ifBlank { kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                BigFishSetupRepository(context).savedKeyFor(io.astrbot.android.core.BigFishInput.normalizeEndpoint(discoveryEndpoint))
            } }
        }, choose = { vm.model = it }, headersReader = { io.astrbot.android.core.BigFishInput.parseHeaders(discoveryHeaders) })
    }
    StudioCard("QQ 接入（可选）", "首次本机聊天可以留空。已绑定请保留原号码，机器人小号稍后在「QQ 登录」中登录。") {
        StudioField(vm.owner, { vm.owner = it.take(20) }, "主人 QQ 号", numeric = true, enabled = enabled)
    }
    StudioCard("让机器人理解图片", "所选云端模型必须支持图片输入。文本连接测试不会验证识图能力。") {
        StudioSwitch("云端识图", "开启后图片会随消息发送给该模型服务商，可能产生 API 费用。", vm.options.vision, enabled) {
            vm.options = vm.options.copy(vision = it)
        }
        Text("先用普通静态图片测试。QQ 表情包或动态贴图的转发格式可能不同。", style = MaterialTheme.typography.bodySmall)
    }
    LiquidOutlinedButton(vm::testModel, Modifier.fillMaxWidth(), enabled = enabled) { Text("测试当前模型（不保存）") }
    Text("直连测试由手机端直接发起，不会经过 AstrBot 插件，可能产生少量费用。若服务依赖社区请求头插件，可在保存时跳过直连测试。", style = MaterialTheme.typography.bodySmall)
    LiquidButton(vm::saveConfig, Modifier.fillMaxWidth(), enabled = enabled && state.componentsReady && vm.loaded) { Text("查看改动") }
    if (!vm.configured && state.componentsReady) Text("首次配置请选择「现在应用」，验证成功后可试用本机对话。", style = MaterialTheme.typography.bodySmall)
    if (!state.componentsReady) StudioEmpty("先准备运行环境", "在初次设置中完成环境准备后即可保存。")
    Text("云端调用由服务商计费。密钥不会出现在页面状态、日志导出或分享内容中。", style = MaterialTheme.typography.bodySmall)
}

@Composable private fun StudioAccess(vm: StudioModel, state: ManagerState) {
    val enabled = !vm.busy && !state.busy
    var presetUndo by remember { mutableStateOf<Triple<String, String, BigFishOptions>?>(null) }
    var selectedPreset by remember { mutableStateOf("") }
    fun preset(name: String, apply: () -> Unit) {
        presetUndo = Triple(vm.friends, vm.groups, vm.options)
        apply(); selectedPreset = name
    }
    StudioPendingConfig(vm, enabled)
    StudioCard("回复预设", "选择预设后，可在保存前检查并修改草稿。") {
        LiquidOutlinedButton(onClick = {
            preset("只和主人聊") {
                vm.friends = ""; vm.groups = ""
                vm.options = vm.options.copy(friendNeedsWake = false, groupMentionOnly = true)
            }
        }, Modifier.fillMaxWidth(), enabled = enabled) { Text("只和主人聊 · 暂时清空好友与群名单") }
        LiquidOutlinedButton(onClick = {
            preset("好友自然聊") {
                vm.groups = ""
                vm.options = vm.options.copy(friendNeedsWake = false, replyWithQuote = false)
            }
        }, Modifier.fillMaxWidth(), enabled = enabled) { Text("好友自然聊 · 私聊无需唤醒，关闭群聊") }
        LiquidOutlinedButton(onClick = {
            preset("群聊仅 @") {
                vm.options = vm.options.copy(groupMentionOnly = true, replyWithQuote = true, replyWithMention = false)
            }
        }, Modifier.fillMaxWidth(), enabled = enabled) { Text("群聊仅 @ · 保留名单，引用原消息") }
        if (selectedPreset.isNotBlank()) Text("当前草稿预设：$selectedPreset", style = MaterialTheme.typography.bodySmall)
        presetUndo?.let { previous ->
            TextButton(onClick = {
                vm.friends = previous.first; vm.groups = previous.second; vm.options = previous.third
                presetUndo = null; selectedPreset = ""
            }, enabled = enabled) { Text("撤销上次预设") }
        }
    }
    StudioCard("允许谁聊天", "用逗号或换行分隔 QQ 号、群号。主人始终被允许。") {
        StudioField(vm.friends, { vm.friends = it }, "好友 QQ 号", multiline = true, enabled = enabled)
        StudioField(vm.groups, { vm.groups = it }, "允许的群号", multiline = true, enabled = enabled)
    }
    StudioCard("唤醒方式") {
        StudioField(vm.wakeWord, { vm.wakeWord = it }, "唤醒词", enabled = enabled)
        StudioOptionFields(vm, enabled)
    }
    StudioReplyPreview(vm)
    LiquidButton(vm::saveConfig, Modifier.fillMaxWidth(), enabled = enabled && state.componentsReady) { Text("查看改动") }
}

@Composable private fun StudioReplyPreview(vm: StudioModel) {
    var group by rememberSaveable { mutableStateOf(true) }
    var recipient by rememberSaveable { mutableStateOf("") }
    var mentioned by rememberSaveable { mutableStateOf(false) }
    var sample by rememberSaveable { mutableStateOf("") }
    StudioCard("回复规则试算", "使用当前草稿检查允许名单与唤醒方式。") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiquidChoice(group, { group = true; recipient = "" }, { Text("群聊") })
            LiquidChoice(!group, { group = false; recipient = "" }, { Text("私聊") })
        }
        StudioField(recipient, { recipient = it.take(20) }, if (group) "群号" else "好友 QQ 号", numeric = true)
        StudioField(sample, { sample = it.take(160) }, "示例消息", hint = "可在开头输入唤醒词或 / 命令")
        if (group) StudioSwitch("@机器人", "", mentioned) { mentioned = it }
        if (recipient.isNotBlank()) {
            val result = remember(group, recipient, mentioned, sample, vm.owner, vm.friends, vm.groups, vm.options, vm.wakeWord) {
                runCatching {
                    ReplyRulePreview.evaluate(vm.owner, vm.friends, vm.groups, vm.options.copy(wakeWord = vm.wakeWord.trim()),
                        recipient.trim(), group, group && mentioned, sample)
                }.getOrNull()
            }
            Text(when (result) {
                ReplyRulePreview.Result.ALLOWED -> "允许回复"
                ReplyRulePreview.Result.NOT_ALLOWED -> "未加入允许名单"
                ReplyRulePreview.Result.NOT_AWAKENED -> "未满足唤醒条件"
                null -> "请检查号码、允许名单与唤醒词的格式"
            }, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable private fun StudioQQ(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val service = state.services.getValue(ServiceId.SNOWLUMA)
    val context = LocalContext.current
    var fullScreen by remember { mutableStateOf(false) }
    var offeredLogin by remember { mutableStateOf(false) }
    var automaticLogin by remember { mutableStateOf(false) }
    val qqVersion = remember(context) { io.astrbot.android.runtime.DesktopRepository(context).qqVersion }
    val snowLuma = remember(context) { BigFishSnowLuma(context) }
    var statusCommand by remember { mutableStateOf(snowLuma.statusCommandEnabled()) }
    var fullDesktop by remember { mutableStateOf(snowLuma.fullDesktopEnabled()) }
    LaunchedEffect(service.canOpenWebUi, service.qq) {
        if (service.canOpenWebUi && service.qq != QqState.ONLINE && !offeredLogin) {
            offeredLogin = true; automaticLogin = true; fullScreen = true
        }
    }
    LaunchedEffect(service.qq, automaticLogin) {
        if (service.qq == QqState.ONLINE && automaticLogin) {
            delay(1500); fullScreen = false; automaticLogin = false
        }
    }
    StudioCard("QQ 登录", "SnowLuma · QQ $qqVersion · ARM64") {
        Text("请在登录画面里使用机器人小号。扫码时，在另一台设备上登录小号并打开 QQ 扫一扫。", style = MaterialTheme.typography.bodySmall)
        Text(if (service.qq == QqState.ONLINE) "QQ 已登录。登录画面按需打开，收起后停止传输画面，QQ 保持在线。" else "服务就绪后自动打开大屏登录。若画面里出现二维码，会放大显示在上方，便于扫码。SnowLuma 2.4.2 没有稳定的二维码或一键登录接口，识别失败时请直接使用登录画面。安全验证也在画面中处理。")
        if (!service.canOpenWebUi) {
            LiquidButton(onClick = { command("start", ServiceId.SNOWLUMA) }, Modifier.fillMaxWidth(), enabled = state.componentsReady && !state.busy) { Text("启动 QQ 服务") }
        } else {
            LiquidButton(onClick = { automaticLogin = false; fullScreen = true }, Modifier.fillMaxWidth()) { Text("打开大屏登录画面") }
        }
        LiquidOutlinedButton(onClick = {
            runCatching { context.startActivity(context.packageManager.getLaunchIntentForPackage("com.tencent.mobileqq") ?: error("未安装 QQ")) }
                .onFailure { vm.error = "这台手机尚未安装 QQ，可在另一台设备扫码" }
        }, Modifier.fillMaxWidth()) { Text("打开手机 QQ") }
    }
    if (service.canOpenWebUi && !fullScreen) {
        LiquidOutlinedButton(onClick = { command("restart", ServiceId.SNOWLUMA) }, Modifier.fillMaxWidth(), enabled = !state.busy) { Text("重新启动 QQ 服务") }
    }
    if (fullScreen) androidx.compose.ui.window.Dialog(onDismissRequest = { fullScreen = false; automaticLogin = false },
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
            Column(Modifier.fillMaxSize().systemBarsPadding().padding(12.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("QQ 登录", style = MaterialTheme.typography.titleLarge)
                    TextButton(onClick = { fullScreen = false; automaticLogin = false }) { Text("收起画面") }
                }
                StudioQqDesktop(Modifier.weight(1f), initiallyEnlarged = true)
            }
        }
    }
    StudioCard("连接状态") {
        StudioStatus("QQ 在线", if (service.qq == QqState.ONLINE) "已确认" else "待确认", service.qq == QqState.ONLINE)
        StudioStatus("消息通道", if (service.oneBot == OneBotState.CONNECTED) "已连通" else "等待连接", service.oneBot == OneBotState.CONNECTED)
        Text("两项都就绪后，用主人 QQ 给小号发一条私聊。「为什么没回复？」可检查模型或回复规则。", style = MaterialTheme.typography.bodySmall)
        StudioInsetDivider()
        StudioTile("为什么没回复？", "检查模型、消息通道与回复规则", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_link)
        StudioTile("运行服务", "启动机器人引擎、重连和停止服务", { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
    }
    StudioCard("状态查询") {
        StudioSwitch("启用 SnowLuma 状态指令", "默认指令 #sl，直接返回版本和运行时间，不调用模型。修改开关会重新启动正在运行的 QQ 服务。", statusCommand, !state.busy && !vm.busy) { value ->
            runCatching {
                snowLuma.setStatusCommandEnabled(value)
                statusCommand = value
                if (service.desiredRunning) command("restart", ServiceId.SNOWLUMA)
            }.onFailure { vm.error = "状态指令设置未能保存，请重试" }
        }
        Text("在 QQ 中单独发送纯文字 #sl，不要同时 @、引用或带图片。默认两次查询至少间隔 5 秒；已有的自定义触发词和冷却时间会保留。", style = MaterialTheme.typography.bodySmall)
    }
    StudioCard("QQ 版本锁定") {
        var versionLock by remember { mutableStateOf(snowLuma.versionLockEnabled()) }
        val pinned = remember(context) { QqHotUpdateGuard.pinnedVersion(context) }
        StudioSwitch("锁定 Linux QQ 版本", "默认开启。发现热更新模块时，会把当前版本改回 $pinned，并把新版本记入错误列表。不会删除账号数据。", versionLock, !state.busy && !vm.busy) { value ->
            runCatching {
                snowLuma.setVersionLockEnabled(value)
                versionLock = value
            }.onFailure { vm.error = "QQ 版本锁定设置未能保存，请重试" }
        }
    }
    StudioCard("掉线通知与重连") {
        val alerts = remember(context) { ConnectionAlerts(context) }
        var disconnectAlerts by remember { mutableStateOf(alerts.enabled()) }
        StudioSwitch("QQ 或消息通道掉线时通知我", "只在已经成功连接之后断开时提醒，恢复成功也会通知。启动过程中的「未知」状态不会通知。", disconnectAlerts, !vm.busy) { value ->
            runCatching { alerts.setEnabled(value); disconnectAlerts = value }
                .onFailure { vm.error = "掉线通知设置未能保存，请重试" }
        }
        val reconnect = remember(context) { AutoReconnectSettings(context) }
        var autoReconnect by remember { mutableStateOf(reconnect.enabled()) }
        StudioSwitch("掉线后自动重连", "默认开启。若 QQ 仍在线而仅消息通道断开，会优先仅重启桥接或 AstrBot 以保持 QQ 登录不断；仅在进程退出或 QQ 离线时按退避重试。手动暂停不会被拉起。", autoReconnect, !vm.busy) { value ->
            runCatching { reconnect.setEnabled(value); autoReconnect = value }
                .onFailure { vm.error = "自动重连设置未能保存，请重试" }
        }
    }
    StudioCard("画面与占用") {
        StudioSwitch("完整电脑桌面", "默认使用 720×960 手机竖屏。若验证窗口放不下，可切换为 1280×800 完整桌面；修改会重启 QQ 服务。", fullDesktop, !state.busy && !vm.busy) { value ->
            runCatching {
                snowLuma.setFullDesktopEnabled(value); fullDesktop = value
                if (service.desiredRunning) command("restart", ServiceId.SNOWLUMA)
            }.onFailure { vm.error = "画面设置未能保存，请重试" }
        }
        Text("离开登录画面会断开画面连接，保持机器人消息服务在线。", style = MaterialTheme.typography.bodySmall)
    }
}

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

@Composable private fun StudioTools(vm: StudioModel) {
    var query by rememberSaveable { mutableStateOf("") }
    StudioField(query, { query = it }, "搜索工具", clearable = true)
    val groups = listOf(
        "角色与记忆" to listOf(StudioPage.PERSONA_LIBRARY, StudioPage.PERSONAS, StudioPage.COMPANIONS, StudioPage.KNOWLEDGE),
        "模型与会话" to listOf(StudioPage.MODEL, StudioPage.PROVIDERS, StudioPage.SESSIONS, StudioPage.HISTORY, StudioPage.STATS),
        "QQ 与回复" to listOf(StudioPage.QQ, StudioPage.ACCESS, StudioPage.DIAGNOSTICS),
        "插件与自动化" to listOf(StudioPage.PLUGINS, StudioPage.CAPABILITIES, StudioPage.SCHEDULE),
        "数据与备份" to listOf(StudioPage.BACKUP, StudioPage.STORAGE),
        "高级管理" to listOf(StudioPage.SERVICES, StudioPage.LOGS, StudioPage.ENGINE, StudioPage.TERMINAL, StudioPage.EXTENSIONS),
    )
    var found = false
    for ((title, pages) in groups) {
        val visible = pages.filter { (title + it.title + it.section).contains(query.trim(), true) }
        if (visible.isNotEmpty()) {
            found = true
            StudioPageGroup(vm, title, visible)
        }
    }
    if (!found) StudioEmpty("没有匹配的工具", "试试搜索「模型」「角色」或「备份」。")
}

@Composable private fun StudioPageGroup(vm: StudioModel, title: String, pages: List<StudioPage>) {
    StudioSectionHeader(title)
    StudioCard {
        Column {
            pages.forEachIndexed { index, page ->
                if (index > 0) StudioInsetDivider(46.dp)
                StudioTile(page.title, page.section, { vm.go(page) }, iconRes = studioPageIcon(page))
            }
        }
    }
}

@Composable private fun StudioMe(vm: StudioModel) {
    StudioPageGroup(vm, "外观与运行", listOf(StudioPage.APPEARANCE, StudioPage.BACKGROUND))
    StudioPageGroup(vm, "账号与数据", listOf(StudioPage.ACCOUNT, StudioPage.BACKUP, StudioPage.STORAGE))
    StudioPageGroup(vm, "帮助与反馈", listOf(StudioPage.DIAGNOSTICS, StudioPage.GUIDE))
    StudioPageGroup(vm, "关于", listOf(StudioPage.ABOUT, StudioPage.LICENSES))
}

@Composable private fun StudioServices(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val snow = state.services.getValue(ServiceId.SNOWLUMA)
    val bot = state.services.getValue(ServiceId.ASTRBOT)
    if (state.busy || snow.desiredRunning) StartupChecklist(state, snow, vm.configured)
    ServiceId.entries.forEach { id ->
        val status = state.services.getValue(id)
        StudioCard(if (id == ServiceId.ASTRBOT) "思考引擎" else "QQ 连接", if (id == ServiceId.ASTRBOT) "AstrBot" else "SnowLuma 2.4.2 · Linux QQ") {
            StudioStatus("当前状态", layerLabel(status), status.ready)
            state.versions[id.label]?.let { StudioStatus("组件版本", it) }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                LiquidButton(onClick = { command(if (status.desiredRunning) "stop" else "start", id) }, Modifier.weight(1f), enabled = !state.busy && state.componentsReady) { Text(if (status.desiredRunning) "停止" else "启动") }
                LiquidOutlinedButton(onClick = { command("restart", id) }, Modifier.weight(1f), enabled = !state.busy && state.componentsReady) { Text("重启") }
            }
        }
    }
    StudioRuntimeDashboard(state, snow, bot)
    StudioCard {
        StudioTile("查看日志", "启动失败、掉线与配置问题", { vm.go(StudioPage.LOGS) }, iconRes = R.drawable.ic_logs)
        StudioInsetDivider(46.dp)
        StudioTile("初次设置", "准备环境、试用本机对话与连接 QQ", { vm.go(StudioPage.SETUP) }, iconRes = R.drawable.ic_settings)
        LiquidOutlinedButton(onClick = { command("reconcile", null) }, Modifier.fillMaxWidth(), enabled = !state.busy) { Text("恢复中断的任务") }
    }
}

private fun preparingRuntime(state: ManagerState): Boolean {
    val phase = state.phase
    return state.busy && listOf("准备 SnowLuma", "校验内置包", "解压", "切换运行层", "清理旧文件").any { it in phase }
}

private fun qqAccountLabel(state: ManagerState, qq: ServiceStatus): String = when {
    preparingRuntime(state) -> "正在准备运行层"
    qq.qq == QqState.ONLINE -> "已登录"
    qq.qq == QqState.OFFLINE -> "已掉线"
    qq.qq == QqState.VERIFICATION_REQUIRED -> "等待验证"
    qq.desiredRunning && qq.process == ProcessState.RUNNING -> "已启动，等待登录"
    qq.desiredRunning || state.busy -> "正在启动"
    else -> "尚未连接"
}

private fun channelLabel(state: ManagerState, qq: ServiceStatus): String = when {
    qq.oneBot == OneBotState.CONNECTED -> "已连通"
    preparingRuntime(state) -> "等待运行层准备完成"
    qq.desiredRunning && qq.process == ProcessState.RUNNING && qq.qq == QqState.ONLINE -> "已登录，等待消息通道"
    qq.desiredRunning || state.busy -> "等待连接"
    else -> "等待连接"
}

@Composable private fun StartupChecklist(state: ManagerState, qq: ServiceStatus, configured: Boolean) {
    val prepared = state.componentsReady && !preparingRuntime(state)
    val started = qq.process == ProcessState.RUNNING || qq.ready
    val loggedIn = qq.qq == QqState.ONLINE
    val connected = qq.oneBot == OneBotState.CONNECTED
    StudioCard("启动进度") {
        StudioStatus("环境就绪", if (state.componentsReady) "完成" else "进行中", state.componentsReady)
        StudioStatus("准备运行层", when {
            preparingRuntime(state) -> state.phase
            prepared -> "完成"
            else -> "等待开始"
        }, prepared)
        StudioStatus("启动服务", if (started) "完成" else if (prepared && qq.desiredRunning) "进行中" else "等待开始", started)
        StudioStatus("扫码登录", if (loggedIn) "完成" else if (started) "等待扫码或确认" else "等待开始", loggedIn)
        StudioStatus("通道已连接", if (connected) "完成" else if (loggedIn) "进行中" else "等待开始", connected)
        if (!configured) Text("还可以先去配置云端模型。", style = MaterialTheme.typography.bodySmall)
    }
}

@Composable private fun StudioHomeUpdateBanner() {
    val update by AppUpdateStore.state.collectAsStateWithLifecycle()
    val candidate = update?.candidate ?: return
    val uriHandler = LocalUriHandler.current
    val sizeHint = candidate.apkBytes?.let { "安装包约 ${it / 1024 / 1024} MiB。" }.orEmpty()
    StudioCard("发现新版本 ${candidate.versionName}", "${sizeHint}同签名版本可直接覆盖升级，不会自动下载或安装。") {
        LiquidButton(onClick = { uriHandler.openUri(candidate.pageUrl) }, Modifier.fillMaxWidth()) { Text("打开下载页") }
    }
}

@Composable private fun StudioRuntimeDashboard(state: ManagerState, qq: ServiceStatus, bot: ServiceStatus) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var resources by remember { mutableStateOf(ResourceSnapshot()) }
    var nowElapsed by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(lifecycle, context) {
        val monitor = ResourceMonitor(context)
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (isActive) {
                try { resources = monitor.sample(400) }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* Keep the last complete reading if procfs is unavailable. */ }
                delay(2600)
            }
        }
    }
    LaunchedEffect(lifecycle, state.runtimeStartedAtElapsed) {
        if (state.runtimeStartedAtElapsed != null) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                while (isActive) {
                    nowElapsed = SystemClock.elapsedRealtime()
                    delay(1000)
                }
            }
        }
    }
    val reconnect by AutoReconnectStore.state.collectAsStateWithLifecycle()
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
    val colorOs = listOf(Build.MANUFACTURER, Build.BRAND, Build.FINGERPRINT).any { it.contains("oneplus", true) || it.contains("oppo", true) || it.contains("realme", true) }
    StudioCard("资源用量") {
        val memoryBytes = (resources.memory.totalKiB ?: resources.memory.partialKiB)?.times(1024)
        StudioStatus("CPU", resources.cpuPercent?.let { String.format(java.util.Locale.CHINA, "约 %.1f%%", it) } ?: "测量中", resources.cpuPercent != null)
        StudioStatus("内存", memoryBytes?.let { Formatter.formatShortFileSize(context, it) } ?: "测量中", memoryBytes != null)
        val uptime = state.runtimeStartedAtElapsed?.let { nowElapsed - it }?.takeIf { it >= 0 }
        StudioStatus("运行时长", uptime?.let { formatUptime(it) } ?: "未运行", uptime != null)
        StudioStatus("Ubuntu 环境", if (state.componentsReady) "已就绪" else if (state.environmentInstalled) "基础已安装" else "未准备", state.componentsReady)
        val retryDelay = reconnect.delayMillis
        if (reconnect.exhausted) Text("自动重连已暂停：${reconnect.layer ?: "服务"}多次恢复失败，请手动检查。", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        else if (retryDelay != null) Text("正在自动重连${reconnect.layer ?: ""}（第 ${reconnect.attempt} 次，约 ${retryDelay / 1000} 秒后重试）。", style = MaterialTheme.typography.bodySmall)
    }
    if (!exempt && (qq.desiredRunning || bot.desiredRunning)) StudioCard("后台容易被系统结束") {
        Text(if (colorOs) "ColorOS 还需要在「应用启动管理」中允许鲸语自启动和关联启动，并在最近任务中锁定应用。" else "建议先关闭电池优化，再在系统设置里允许后台运行。")
        LiquidOutlinedButton(onClick = {
            runCatching { context.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))) }
        }, Modifier.fillMaxWidth()) { Text("申请电池优化豁免") }
    }
}

private fun layerLabel(status: ServiceStatus): String = when (status.process) {
    ProcessState.RUNNING -> if (status.ready) "运行中" else "已启动，等待就绪"
    ProcessState.STARTING -> "正在启动"
    ProcessState.STOPPING -> "正在停止"
    ProcessState.CRASHED -> status.detail.ifBlank { "异常退出" }
    ProcessState.STOPPED -> "已停止"
}

private fun formatUptime(ms: Long): String {
    val total = ms / 1000
    val hours = total / 3600
    val minutes = (total % 3600) / 60
    val seconds = total % 60
    return when {
        hours > 0 -> "${hours} 小时 ${minutes} 分"
        minutes > 0 -> "${minutes} 分 ${seconds} 秒"
        else -> "${seconds} 秒"
    }
}
