// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.astrbot.android.StudioAction.*
import io.astrbot.android.core.ServiceId
import io.astrbot.android.runtime.AutoReconnectStore
import io.astrbot.android.runtime.ManagerState

@Composable internal fun studioControls(vm: StudioModel, state: ManagerState): StudioControlState {
    val reconnect by AutoReconnectStore.state.collectAsStateWithLifecycle()
    return studioControls(state.services.getValue(ServiceId.ASTRBOT), state.services.getValue(ServiceId.SNOWLUMA),
        vm.loaded, state.componentsReady, vm.configured, vm.ownerSaved, vm.pendingConfig,
        vm.receivedChatReply || vm.messages.isNotEmpty(), reconnect)
}

@Composable private fun signalColor(signal: StudioSignal) = when (signal.tone) {
    StudioBadgeTone.OK -> LocalBigFishSuccess.current
    StudioBadgeTone.WARN -> MaterialTheme.colorScheme.error
    StudioBadgeTone.BUSY -> MaterialTheme.colorScheme.primary
    StudioBadgeTone.NEUTRAL -> MaterialTheme.colorScheme.onSurfaceVariant
}

@Composable private fun SignalLabel(signal: StudioSignal, modifier: Modifier = Modifier) {
    val color = signalColor(signal)
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(13.dp).background(color.copy(alpha = .16f), CircleShape), contentAlignment = Alignment.Center) {
            Box(Modifier.size(7.dp).background(color, CircleShape))
        }
        Text(signal.text, style = MaterialTheme.typography.labelMedium, color = color)
    }
}

@Composable internal fun HomeStatus(vm: StudioModel, state: ManagerState) {
    val signal = studioControls(vm, state).summary
    Box(Modifier.padding(end = 12.dp).heightIn(min = 48.dp).clip(CircleShape)
        .clickable(role = Role.Button, onClickLabel = "查看运行详情") { vm.go(StudioPage.SERVICES) },
        contentAlignment = Alignment.Center) {
        SignalLabel(signal, Modifier.studioGlass(CircleShape, tint = signalColor(signal))
            .padding(horizontal = 12.dp, vertical = 6.dp))
    }
}

/** Reuse the exact same command path as the home screen, including notification permission. */
@Composable private fun ControlButton(
    action: StudioAction,
    vm: StudioModel,
    state: ManagerState,
    command: (String, ServiceId?) -> Unit,
    secondary: Boolean = false,
    label: String = action.title,
) {
    val sendsCommand = action == STOP || action == START_BOTH || action == START_LOCAL || action == START_QQ
    val enabled = vm.loaded && action != WAIT && (!sendsCommand || (!state.busy && !vm.busy))
    var confirm by remember(action) { mutableStateOf(false) }
    val run: () -> Unit = {
        when (action) {
            WAIT -> Unit
            SETUP, RESUME, REVIEW -> vm.go(StudioPage.SETUP)
            LOGIN, VERIFY -> vm.go(StudioPage.QQ)
            CHAT, TRY_CHAT -> vm.go(StudioPage.CHAT, true)
            PROGRESS -> vm.go(StudioPage.SERVICES)
            FIX -> vm.go(StudioPage.DIAGNOSTICS)
            START_BOTH -> command("start", null)
            START_LOCAL -> command("start", ServiceId.ASTRBOT)
            START_QQ -> command("start", ServiceId.SNOWLUMA)
            STOP -> confirm = true
        }
    }
    val colors = MaterialTheme.colorScheme
    val quiet = secondary || action == STOP
    val fill = if (quiet || !enabled) Modifier.studioGlass(CircleShape, overSea = true) else {
        val hues = if (LocalBigFishDark.current) listOf(Color(0xFF9DD8FF), Color(0xFFABB9FF))
            else listOf(Color(0xFF1565B6), Color(0xFF4656BE))
        Modifier.clip(CircleShape).background(Brush.linearGradient(hues))
            .border(1.dp, Brush.verticalGradient(listOf(Color.White.copy(alpha = .50f), Color.Transparent)), CircleShape)
    }
    Row(Modifier.fillMaxWidth().then(fill).clickable(enabled = enabled, role = Role.Button, onClick = run)
        .heightIn(min = if (quiet) 48.dp else 52.dp).padding(horizontal = 12.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
        val ink = when {
            !enabled -> colors.onSurfaceVariant
            action == STOP -> colors.onSurface
            secondary -> colors.primary
            else -> colors.onPrimary
        }
        val glyph = when (action) {
            START_LOCAL, START_BOTH, START_QQ -> R.drawable.ic_play
            STOP -> R.drawable.ic_stop
            else -> null
        }
        if (glyph != null) Icon(painterResource(glyph), null, Modifier.size(21.dp), tint = ink)
        Text(label, style = MaterialTheme.typography.labelLarge, color = ink,
            fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
    }
    if (confirm) AlertDialog(onDismissRequest = { confirm = false },
        title = { Text("停止服务？") },
        text = { Text("本机对话和 QQ 回复将暂停，聊天记录与配置会保留。之后可在运行页重新启动。") },
        dismissButton = { TextButton({ confirm = false }) { Text("取消") } },
        confirmButton = { TextButton({ confirm = false; command("stop", null) }, enabled = enabled) {
            Text("确认停止", color = colors.error)
        } })
}

@Composable internal fun StudioManagementPanel(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val controls = studioControls(vm, state)
    StudioTidePanel {
        Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ServiceLink("思考引擎", controls.engine) { vm.go(StudioPage.SERVICES) }
            ServiceLink("QQ 连接", controls.connection) { vm.go(StudioPage.QQ) }
        }
        ControlButton(controls.management, vm, state, command)
        if (controls.active && controls.management != STOP) ControlButton(STOP, vm, state, command)
    }
}

@Composable private fun RowScope.ServiceLink(title: String, signal: StudioSignal, open: () -> Unit) {
    Column(Modifier.weight(1f).fillMaxHeight().studioGlass(MaterialTheme.shapes.medium, overSea = true)
        .clickable(role = Role.Button, onClick = open).padding(if (LocalBigFishCompact.current) 9.dp else 12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            if (!LocalBigFishCompact.current) Icon(painterResource(R.drawable.ic_chevron), null,
                Modifier.size(15.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        SignalLabel(signal)
    }
}

@Composable internal fun StudioHome(vm: StudioModel, state: ManagerState, command: (String, ServiceId?) -> Unit) {
    val controls = studioControls(vm, state)
    val fish by rememberFishCompanionState()
    val browsing = state.services.getValue(ServiceId.ASTRBOT).ready && fish.browsing
    val colors = MaterialTheme.colorScheme
    val title = when (controls.home) {
        WAIT -> "正在读取状态"
        SETUP -> "欢迎来到鲸语"
        RESUME -> "连接云端模型"
        REVIEW -> "设置待应用"
        START_BOTH -> "机器人已停止"
        START_LOCAL -> "开始本机对话"
        FIX -> "引擎需要检查"
        PROGRESS -> controls.engine.text
        else -> when (java.util.Calendar.getInstance().get(java.util.Calendar.HOUR_OF_DAY)) {
            in 5..10 -> "早上好"
            in 11..13 -> "中午好"
            in 14..17 -> "下午好"
            else -> "晚上好"
        }
    }
    val subtitle = when (controls.home) {
        WAIT -> "正在检查运行环境"
        SETUP -> "三步开启聊天"
        RESUME -> "运行环境已就绪"
        REVIEW -> "应用改动后再试聊"
        else -> vm.savedModel.ifBlank { "本机聊天无需登录 QQ" }
    }
    StudioTidePanel(moving = true) {
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(Modifier.size(if (LocalBigFishCompact.current) 58.dp else 76.dp)
                .studioGlass(CircleShape, overSea = true)
                .clickable(role = Role.Button, onClickLabel = "打开鱼鱼来信") { vm.go(StudioPage.FISH_LETTERS) }
                .padding(4.dp)) {
                StudioFishMascot(browsing, Modifier.fillMaxSize().clip(CircleShape))
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(title, style = if (LocalBigFishCompact.current) MaterialTheme.typography.titleMedium
                    else MaterialTheme.typography.headlineSmall, color = colors.onSurface, fontWeight = FontWeight.Bold)
                Text(subtitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
            }
        }
        ControlButton(controls.home, vm, state, command)
        if (controls.home == START_BOTH) ControlButton(START_LOCAL, vm, state, command,
            secondary = true, label = "只启动本机对话")
    }
    if (!controls.needsSetup || controls.active) {
        Column(Modifier.fillMaxWidth().studioGlass().padding(horizontal = 16.dp, vertical = 6.dp)) {
            StudioTile("QQ 登录", controls.connection.text, { vm.go(StudioPage.QQ) }, iconRes = R.drawable.ic_bot)
            StudioInsetDivider(46.dp)
            StudioTile("运行详情", "", { vm.go(StudioPage.SERVICES) }, iconRes = R.drawable.ic_settings)
            if (controls.showHelp && controls.home != FIX) {
                StudioInsetDivider(46.dp)
                StudioTile("为什么没回复？", "", { vm.go(StudioPage.DIAGNOSTICS) }, iconRes = R.drawable.ic_info)
            }
        }
    }
    if (controls.needsSetup) {
        HomeLinks(StudioPage.BACKUP, "从备份恢复", StudioPage.GUIDE, "使用指南", vm)
    } else {
        HomeLinks(StudioPage.PERSONA_LIBRARY, "人设仓库", StudioPage.FISH_LETTERS, "鱼鱼来信", vm,
            when { fish.hasNewLetter -> "新来信"; browsing -> "挑选中"; else -> null })
    }
    if (controls.active) ControlButton(STOP, vm, state, command)
}
