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
        setContent {
            BigFishTheme {
                val exit = { if (isTaskRoot) moveTaskToBack(true) else finish(); Unit }
                StudioFirstVisit(model, exit, openSetup = {
                    firstCreation = false
                    model.go(StudioPage.SETUP)
                }) {
                    StudioApp(model, ::command, exit)
                }
            }
        }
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
                firstCreation = false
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
                    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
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
                    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(failure.reason)
                        Text(
                            "手机直连测试不会经过 AstrBot 插件。如果服务依赖插件，可以跳过测试并保存，再到聊天页验证。",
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
        val dockInset = if (dockVisible) studioDockHeight() + 28.dp else 0.dp
        var hiddenError by remember(state.error, state.completedOperation) { mutableStateOf(false) }
        val directoryState = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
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
                    (vm.error ?: state.error?.takeUnless { hiddenError })?.let { text ->
                        var details by remember(text) { mutableStateOf(false) }
                        Surface(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp),
                            shape = MaterialTheme.shapes.medium,
                            color = MaterialTheme.colorScheme.errorContainer,
                        ) {
                            Row(Modifier.padding(start = 14.dp, end = 4.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(text, Modifier.weight(1f).clickable(role = Role.Button) { details = true },
                                    maxLines = 2, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer)
                                TextButton({ details = true }) { Text("详情") }
                                TextButton({ if (vm.error != null) vm.error = null else hiddenError = true }) { Text("关闭") }
                            }
                        }
                        if (details) AlertDialog(onDismissRequest = { details = false }, title = { Text("操作未完成") },
                            text = { Column(Modifier.verticalScroll(rememberScrollState())) {
                                Text(text)
                                TextButton(onClick = { details = false; diagnostics.launch("WhaleTalk-diagnostics.zip") }) { Text("导出诊断包") }
                            } },
                            confirmButton = { TextButton({ details = false; vm.go(StudioPage.LOGS) }) { Text("查看日志") } },
                            dismissButton = { TextButton({ details = false }) { Text("返回") } },
                        )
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
                                    Modifier.weight(1f).heightIn(max = 100.dp).verticalScroll(rememberScrollState()).padding(vertical = 6.dp),
                                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                                TextButton(onClick = { vm.notice = null }) { Text("关闭") }
                            }
                        }
                    }
                    if (vm.page == StudioPage.CHAT) StudioChat(vm, dockInset) { command("start", ServiceId.ASTRBOT) }
                    else if (vm.page == StudioPage.FISH_LETTERS) StudioFishLetters(dockInset)
                    else if (vm.page == StudioPage.PERSONA_LIBRARY) StudioPersonaLibrary(vm, dockInset)
                    else if (vm.page == StudioPage.ME || vm.page == StudioPage.TOOLS) {
                        directoryState.SaveableStateProvider(vm.page.name) {
                            // Exclude the floating dock from the scroll viewport so focus and
                            // accessibility scrolling never place a setting behind a tab.
                            Column(Modifier.fillMaxSize().padding(bottom = dockInset)
                                .verticalScroll(rememberScrollState())
                                .padding(horizontal = 16.dp).padding(top = 4.dp, bottom = 12.dp),
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                            ) {
                                Column(Modifier.widthIn(max = 640.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                    StudioDirectory(vm)
                                }
                            }
                        }
                    }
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
        needsSetup -> if (state.componentsReady) "连接云端模型" else "欢迎来到鲸语"
        vm.pendingConfig -> "模型配置待应用"
        localReady -> when (java.util.Calendar.getInstance().get(java.util.Calendar.HOUR_OF_DAY)) {
            in 5..10 -> "早上好"
            in 11..13 -> "中午好"
            in 14..17 -> "下午好"
            else -> "晚上好"
        }
        bot.desiredRunning -> "正在连接引擎"
        else -> if (vm.ownerSaved) "机器人已停止" else "开始本机对话"
    }
    val action = when {
        !vm.loaded -> "请稍候"
        needsSetup -> if (state.componentsReady) "继续设置" else "开始设置"
        vm.pendingConfig -> "查看待应用配置"
        localReady -> if (vm.receivedChatReply || vm.messages.isNotEmpty()) "继续对话" else "试发第一句话"
        bot.desiredRunning -> "查看运行详情"
        vm.ownerSaved && !running -> "启动机器人和 QQ"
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
                            needsSetup -> if (state.componentsReady) "运行环境已就绪" else "准备好环境和模型，就能聊天"
                            vm.pendingConfig -> "应用改动后再试聊"
                            localReady -> vm.model
                            vm.ownerSaved -> vm.model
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
                        vm.ownerSaved && !running -> command("start", null)
                        else -> command("start", ServiceId.ASTRBOT)
                    }
                },
                modifier = Modifier.fillMaxWidth(), enabled = enabled,
            ) { Text(action) }
        }
    }
    StudioPendingConfig(vm, enabled)
    if (!needsSetup && !running && vm.ownerSaved && !vm.pendingConfig) {
        LiquidOutlinedButton(onClick = { command("start", ServiceId.ASTRBOT) },
            modifier = Modifier.fillMaxWidth(), enabled = enabled) { Text("只启动本机对话") }
    }
    if (!needsSetup || running) {
        StudioCard {
            Column {
                val qqLabel = when {
                    online -> "已连接"
                    reconnect.exhausted -> "自动重连已暂停"
                    reconnect.delayMillis != null -> "等待第 ${reconnect.attempt} 次重连"
                    !qq.desiredRunning && !qq.ready -> if (vm.ownerSaved) "未启动" else "可选"
                    qq.qq == QqState.ONLINE -> channelLabel(state, qq)
                    else -> qqAccountLabel(state, qq)
                }
                StudioTile("QQ 登录", qqLabel, { vm.go(StudioPage.QQ) }, iconRes = R.drawable.ic_bot)
                StudioInsetDivider(46.dp)
                StudioTile("运行详情", "", { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
                if (running && (!bot.ready || (qq.desiredRunning && !online))) {
                    StudioInsetDivider(46.dp)
                    StudioTile("为什么没回复？", "", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_info)
                }
            }
        }
        if (running) LiquidOutlinedButton(onClick = { command("stop", null) },
            modifier = Modifier.fillMaxWidth(), enabled = enabled) { Text("停止服务") }
    }
    StudioCard {
        Column {
            if (needsSetup) {
                StudioTile("从备份恢复", "", { vm.go(StudioPage.BACKUP) }, iconRes = R.drawable.ic_backup)
                StudioInsetDivider(46.dp)
                StudioTile("使用指南", "", { vm.go(StudioPage.GUIDE) }, iconRes = R.drawable.ic_document)
            } else {
                StudioTile("人设仓库", "", { vm.go(StudioPage.PERSONA_LIBRARY) }, iconRes = R.drawable.ic_persona)
                StudioInsetDivider(46.dp)
                StudioTile("鱼鱼来信", if (fishBrowsing) "鱼鱼正在挑内容" else "", { vm.go(StudioPage.FISH_LETTERS) },
                    badge = if (fish.hasNewLetter) "新来信" else null, iconRes = R.drawable.ic_document)
            }
        }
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
    val space by produceState<Double?>(null, state.busy) {
        value = withContext(Dispatchers.IO) { context.filesDir.usableSpace / (1024.0 * 1024 * 1024) }
    }
    val bot = state.services.getValue(ServiceId.ASTRBOT)
    val enabled = !state.busy && !vm.busy && vm.loaded
    val stage = when {
        !state.componentsReady -> 0
        !vm.configured || vm.pendingConfig -> 1
        !vm.receivedChatReply -> 2
        else -> 3
    }
    if (!vm.loaded) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        return
    }
    val stages = listOf("准备运行环境", "连接云端模型", "试发第一句话")
    val title = if (stage == stages.size) "已经可以聊天了" else stages[stage]
    StudioCard(accent = true) {
        Text(if (stage == stages.size) "设置完成" else "第 ${stage + 1} 步，共 3 步",
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
        Text(title, style = MaterialTheme.typography.titleLarge)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            repeat(stages.size) { i ->
                Spacer(Modifier.weight(1f).height(5.dp).background(if (i <= stage) MaterialTheme.colorScheme.primary
                    else MaterialTheme.colorScheme.primary.copy(alpha = 0.16f), CircleShape))
            }
        }
        when (stage) {
            0 -> {
                Text(when {
                    !BuildConfig.BUNDLED_RUNTIME -> "这是验证包。请安装完整的 ARM64 版鲸语。"
                    !arm -> "当前设备不支持 ARM64，无法运行这个安装包。"
                    else -> "环境已包含在安装包里。建议预留 6 GB，首次解压时请保持应用在前台。"
                })
                space?.let { available ->
                    StudioStatus("可用空间", String.format(java.util.Locale.ROOT, "%.1f GB", available), available >= 6)
                }
                LiquidButton(onClick = { command("initialize", null) }, Modifier.fillMaxWidth(),
                    enabled = enabled && arm && BuildConfig.BUNDLED_RUNTIME) {
                    Text(if (state.busy) "正在准备…" else "准备环境")
                }
            }
            1 -> {
                Text(if (vm.pendingConfig) "有一份模型配置等待应用。" else "选择服务商，填入密钥和模型名称。本机聊天可以先不绑 QQ。")
                if (!vm.pendingConfig) LiquidButton({ vm.go(StudioPage.MODEL) }, Modifier.fillMaxWidth(), enabled) {
                    Text("配置云端模型")
                }
            }
            else -> {
                Text(if (vm.receivedChatReply) "已收到模型回复。你可以继续聊天，或按需接入 QQ。"
                    else "在聊天里发一句「你好」，收到回复就完成了。")
                when {
                    bot.ready -> LiquidButton({ vm.go(StudioPage.CHAT) }, Modifier.fillMaxWidth()) { Text("打开本机对话") }
                    bot.desiredRunning -> LiquidOutlinedButton({ vm.go(StudioPage.SERVICES) }, Modifier.fillMaxWidth()) { Text("查看启动进度") }
                    else -> LiquidButton({ command("start", ServiceId.ASTRBOT) }, Modifier.fillMaxWidth(), enabled) { Text("启动本机对话") }
                }
            }
        }
    }
    StudioPendingConfig(vm, enabled)
    StudioCard {
        Column {
            if (stage >= 2) {
                StudioTile("接入 QQ", if (vm.ownerSaved) "登录机器人小号" else "可选，先绑定主人 QQ",
                    { if (vm.ownerSaved) vm.go(StudioPage.QQ) else vm.bindOwner() }, iconRes = R.drawable.ic_bot)
                StudioInsetDivider(46.dp)
                StudioTile("云端模型", vm.model, { vm.go(StudioPage.MODEL) }, iconRes = R.drawable.ic_ai)
            } else {
                StudioTile("从备份恢复", "", { vm.go(StudioPage.BACKUP) }, iconRes = R.drawable.ic_import)
            }
            StudioInsetDivider(46.dp)
            StudioTile("使用指南", "", { vm.go(StudioPage.GUIDE) }, iconRes = R.drawable.ic_document)
            if (state.componentsReady) {
                StudioInsetDivider(46.dp)
                StudioDisclosure("运行环境已准备") {
                    StudioStatus("设备架构", if (arm) "ARM64" else "不支持", arm)
                    LiquidOutlinedButton({ command("initialize", null) }, Modifier.fillMaxWidth(), enabled && arm && BuildConfig.BUNDLED_RUNTIME) {
                        Text("重新检查环境")
                    }
                }
            }
        }
    }
    TextButton({ vm.go(StudioPage.HOME, true) }, Modifier.fillMaxWidth()) { Text("返回运行页") }
}

@Composable private fun StudioModelPage(vm: StudioModel, state: ManagerState) {
    val enabled = !vm.busy && !state.busy && vm.loaded
    val context = LocalContext.current
    val selected = BigFishModelPresets.all.firstOrNull { it.endpoint == vm.endpoint }
    StudioPendingConfig(vm, enabled)
    if (vm.showOwnerField) StudioCard("绑定主人 QQ") { OwnerField(vm, enabled) }
    StudioCard {
        var choosing by remember { mutableStateOf(false) }
        StudioTile("模型服务商", selected?.title ?: "自定义兼容接口", { if (enabled) choosing = true }, iconRes = R.drawable.ic_ai)
        if (choosing) AlertDialog(
            onDismissRequest = { choosing = false },
            title = { Text("选择服务商") },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Text("切换地址会清空输入框中的密钥和请求头。", style = MaterialTheme.typography.bodySmall)
                    BigFishModelPresets.all.forEach { preset ->
                        StudioTile(preset.title, preset.model, {
                            if (vm.endpoint != preset.endpoint) {
                                vm.key = ""
                                vm.customHeaders = ""
                                vm.endpoint = preset.endpoint
                                vm.model = preset.model
                            }
                            choosing = false
                        })
                    }
                    StudioTile("自定义地址", "兼容 Chat Completions 的服务", {
                        if (selected != null) {
                            vm.key = ""
                            vm.customHeaders = ""
                            vm.endpoint = ""
                            vm.model = ""
                        }
                        choosing = false
                    })
                }
            },
            confirmButton = { TextButton({ choosing = false }) { Text("取消") } },
        )
        StudioField(vm.endpoint, {
            if (vm.endpoint != it) { vm.key = ""; vm.customHeaders = "" }
            vm.endpoint = it
        }, "API 地址", enabled = enabled)
        StudioField(vm.key, { vm.key = it }, "API Key", secret = true, enabled = enabled,
            hint = if (vm.configured) "地址不变时，留空沿用原密钥" else null)
        StudioField(vm.model, { vm.model = it }, "模型名称", enabled = enabled)
        val endpoint = vm.endpoint
        val key = vm.key
        val headers = vm.customHeaders
        StudioModelPicker(endpoint, enabled && endpoint.isNotBlank(), keyReader = {
            key.ifBlank { withContext(Dispatchers.IO) {
                BigFishSetupRepository(context).savedKeyFor(BigFishInput.normalizeEndpoint(endpoint))
            } }
        }, choose = { vm.model = it }, headersReader = { BigFishInput.parseHeaders(headers) })
        StudioModelHelp()
    }
    StudioCard {
        Column {
            if (!vm.showOwnerField) {
                StudioDisclosure("主人 QQ", summary = if (vm.ownerSaved) "已绑定" else "仅接入 QQ 时需要") { OwnerField(vm, enabled) }
                StudioInsetDivider()
            }
            StudioSwitch("云端识图", "图片会发送给支持识图的模型，可能产生费用。", vm.options.vision, enabled) {
                vm.options = vm.options.copy(vision = it)
            }
            StudioInsetDivider()
            StudioDisclosure("自定义请求头", summary = if (vm.customHeaders.isNotBlank()) "已填写" else null) {
                StudioField(vm.customHeaders, { vm.customHeaders = it }, "请求头", multiline = true, enabled = enabled,
                    hint = "每行一条 Name: Value，或填写 JSON 对象。不要在此填写 API Key。")
            }
        }
    }
    Text("连接测试会向服务商发送少量文字，可能产生费用。", style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    LiquidOutlinedButton(vm::testModel, Modifier.fillMaxWidth(), enabled = enabled) { Text("仅测试连接") }
    if (state.componentsReady) {
        LiquidButton(vm::saveConfig, Modifier.fillMaxWidth(), enabled = enabled) { Text("查看改动") }
    } else {
        StudioTile("先准备运行环境", "完成后即可保存，当前输入会保留", { vm.go(StudioPage.SETUP) }, iconRes = R.drawable.ic_home)
    }
}

@Composable private fun OwnerField(vm: StudioModel, enabled: Boolean) {
    StudioField(vm.owner, { vm.owner = it.take(20) }, "主人 QQ 号", numeric = true, enabled = enabled,
        hint = "填你平常使用的号码。机器人小号在「QQ 登录」中登录。")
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
    if (!vm.ownerSaved) StudioCard("先绑定主人 QQ") {
        Text("绑定后就能保存好友和群的回复规则。")
        LiquidButton(vm::bindOwner, Modifier.fillMaxWidth(), enabled) { Text("绑定主人 QQ") }
    }
    StudioCard("允许谁聊天", "主人始终可以聊。多个号码用逗号或换行分隔。") {
        StudioField(vm.friends, { vm.friends = it }, "好友 QQ 号", multiline = true, enabled = enabled, minimumLines = 2)
        StudioField(vm.groups, { vm.groups = it }, "允许的群号", multiline = true, enabled = enabled, minimumLines = 2)
        StudioInsetDivider()
        StudioDisclosure("使用回复预设", summary = selectedPreset.takeIf { it.isNotBlank() }) {
            Text("先改草稿，确认后才会生效。", style = MaterialTheme.typography.bodySmall)
            LiquidOutlinedButton(onClick = {
                preset("只和主人聊") {
                    vm.friends = ""; vm.groups = ""
                    vm.options = vm.options.copy(friendNeedsWake = false, groupMentionOnly = true)
                }
            }, Modifier.fillMaxWidth(), enabled = enabled) { Text("只和主人聊 · 清空名单") }
            LiquidOutlinedButton(onClick = {
                preset("好友自然聊") {
                    vm.groups = ""
                    vm.options = vm.options.copy(friendNeedsWake = false, replyWithQuote = false)
                }
            }, Modifier.fillMaxWidth(), enabled = enabled) { Text("好友免唤醒 · 清空群名单") }
            LiquidOutlinedButton(onClick = {
                preset("群聊仅 @") {
                    vm.options = vm.options.copy(groupMentionOnly = true, replyWithQuote = true, replyWithMention = false)
                }
            }, Modifier.fillMaxWidth(), enabled = enabled) { Text("群聊仅 @ · 引用原消息") }
            if (selectedPreset.isNotBlank()) Text("已选 · $selectedPreset", style = MaterialTheme.typography.bodySmall)
            presetUndo?.let { previous ->
                TextButton(onClick = {
                    vm.friends = previous.first; vm.groups = previous.second; vm.options = previous.third
                    presetUndo = null; selectedPreset = ""
                }, enabled = enabled) { Text("撤销上次预设") }
            }
        }
    }
    StudioCard("怎样唤醒") {
        StudioField(vm.wakeWord, { vm.wakeWord = it }, "唤醒词", enabled = enabled)
        StudioOptionFields(vm, enabled)
    }
    StudioCard { StudioReplyPreview(vm) }
    LiquidButton(vm::saveConfig, Modifier.fillMaxWidth(), enabled = enabled && state.componentsReady && vm.ownerSaved) { Text("查看改动") }
}

@Composable private fun StudioReplyPreview(vm: StudioModel) {
    var group by rememberSaveable { mutableStateOf(true) }
    var recipient by rememberSaveable { mutableStateOf("") }
    var mentioned by rememberSaveable { mutableStateOf(false) }
    var sample by rememberSaveable { mutableStateOf("") }
    StudioDisclosure("回复规则试算") {
        Text("用当前草稿检查一条消息，不会真的发送。", style = MaterialTheme.typography.bodyMedium)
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
    val bot = state.services.getValue(ServiceId.ASTRBOT)
    val enabled = !state.busy && !vm.busy && vm.loaded
    val online = service.qq == QqState.ONLINE
    val connected = service.oneBot == OneBotState.CONNECTED
    val showSetup = !state.componentsReady || !vm.configured || vm.pendingConfig
    StudioCard(when {
        online && connected && bot.ready -> "QQ 已连接"
        showSetup -> "先完成初次设置"
        !vm.ownerSaved -> "先绑定主人 QQ"
        service.qq == QqState.VERIFICATION_REQUIRED -> "请完成 QQ 验证"
        online -> "等待消息通道"
        else -> "登录机器人小号"
    }, accent = true) {
        Text(when {
            showSetup -> "先准备运行环境，应用模型设置。"
            !vm.ownerSaved -> "填你日常使用的号码，用来给机器人发消息。"
            online && connected && bot.ready -> "用主人 QQ 私聊小号试试。收起画面后，机器人会继续运行。"
            online && !bot.desiredRunning -> "启动思考引擎后，机器人才能回复消息。"
            online -> "QQ 已经登录，等消息通道连通后再试聊。"
            else -> "在登录画面里使用机器人小号。扫码时，在另一台设备上用小号打开 QQ 扫一扫。"
        })
        when {
            showSetup -> LiquidButton({ vm.go(StudioPage.SETUP) }, Modifier.fillMaxWidth()) { Text("初次设置") }
            !vm.ownerSaved -> LiquidButton(vm::bindOwner, Modifier.fillMaxWidth(), enabled) { Text("绑定主人 QQ") }
            !service.canOpenWebUi && !service.desiredRunning -> {
                val both = !bot.desiredRunning
                LiquidButton({ command("start", if (both) null else ServiceId.SNOWLUMA) }, Modifier.fillMaxWidth(), enabled) {
                    Text(if (both) "启动机器人和 QQ" else "启动 QQ 服务")
                }
            }
            !bot.desiredRunning -> LiquidButton({ command("start", ServiceId.ASTRBOT) }, Modifier.fillMaxWidth(), enabled) { Text("启动思考引擎") }
            !service.canOpenWebUi -> StudioTile("查看启动进度", "", { vm.go(StudioPage.SERVICES) })
        }
        if (service.canOpenWebUi) {
            LiquidButton({ automaticLogin = false; fullScreen = true }, Modifier.fillMaxWidth()) { Text("打开登录画面") }
        }
        if (!online && service.canOpenWebUi) TextButton(onClick = {
            runCatching { context.startActivity(context.packageManager.getLaunchIntentForPackage("com.tencent.mobileqq") ?: error("未安装 QQ")) }
                .onFailure { vm.error = "这台手机尚未安装 QQ，可在另一台设备扫码" }
        }) { Text("打开手机 QQ") }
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
    if (service.desiredRunning || service.canOpenWebUi) StudioCard {
        StudioStatus("QQ 登录", qqAccountLabel(state, service), online)
        StudioStatus("消息通道", channelLabel(state, service), connected)
        StudioInsetDivider()
        StudioTile("为什么没回复？", "", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_link)
    }
    StudioCard {
        Column {
            StudioTile("回复规则", "", { vm.go(StudioPage.ACCESS) }, iconRes = R.drawable.ic_persona)
            StudioInsetDivider(46.dp)
            StudioTile("掉线通知与重连", "", { vm.go(StudioPage.BACKGROUND) }, iconRes = R.drawable.ic_battery)
            StudioInsetDivider(46.dp)
            StudioTile("运行详情", "", { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
            StudioInsetDivider(46.dp)
            StudioDisclosure("更多 QQ 设置") {
                Text("SnowLuma · QQ $qqVersion · ARM64", style = MaterialTheme.typography.bodySmall)
                StudioSwitch("完整电脑桌面", "验证窗口放不下时，切换到横屏桌面。切换会重启 QQ 服务。", fullDesktop, enabled) { value ->
                    runCatching {
                        snowLuma.setFullDesktopEnabled(value)
                        fullDesktop = value
                        if (service.desiredRunning) command("restart", ServiceId.SNOWLUMA)
                    }.onFailure { vm.error = "画面设置未能保存，请重试" }
                }
                StudioInsetDivider()
                StudioSwitch("启用状态指令", "在 QQ 单独发 #sl 查询运行时间，不调用模型。切换会重启 QQ 服务。", statusCommand, enabled) { value ->
                    runCatching {
                        snowLuma.setStatusCommandEnabled(value)
                        statusCommand = value
                        if (service.desiredRunning) command("restart", ServiceId.SNOWLUMA)
                    }.onFailure { vm.error = "状态指令设置未能保存，请重试" }
                }
                StudioInsetDivider()
                var versionLock by remember { mutableStateOf(snowLuma.versionLockEnabled()) }
                val pinned = remember(context) { QqHotUpdateGuard.pinnedVersion(context) }
                StudioSwitch("锁定 Linux QQ 版本", "检测到热更新时恢复到 $pinned，保留账号数据。", versionLock, enabled) { value ->
                    runCatching {
                        snowLuma.setVersionLockEnabled(value)
                        versionLock = value
                    }.onFailure { vm.error = "QQ 版本锁定设置未能保存，请重试" }
                }
                if (service.canOpenWebUi && !fullScreen) LiquidOutlinedButton({ command("restart", ServiceId.SNOWLUMA) },
                    Modifier.fillMaxWidth(), enabled) { Text("重启 QQ 服务") }
            }
        }
    }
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

internal fun qqAccountLabel(state: ManagerState, qq: ServiceStatus): String = when {
    preparingRuntime(state) -> "正在准备运行层"
    qq.qq == QqState.ONLINE -> "已登录"
    qq.qq == QqState.OFFLINE -> "已掉线"
    qq.qq == QqState.VERIFICATION_REQUIRED -> "等待验证"
    qq.desiredRunning && qq.process == ProcessState.RUNNING -> "已启动，等待登录"
    qq.desiredRunning || state.busy -> "正在启动"
    else -> "尚未连接"
}

internal fun channelLabel(state: ManagerState, qq: ServiceStatus): String = when {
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

internal fun layerLabel(status: ServiceStatus): String = when (status.process) {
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
