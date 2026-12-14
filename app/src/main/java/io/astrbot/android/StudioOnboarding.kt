// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val GUIDE_STEPS = 4
private const val FINISHED = "guide_finished"
private const val CURRENT = "guide_step"

/** All launcher aliases and notification routes must pass the same first-visit gate. */
@Composable internal fun StudioFirstVisit(
    vm: StudioModel,
    exit: () -> Unit,
    openSetup: () -> Unit,
    studio: @Composable () -> Unit,
) {
    val context = LocalContext.current
    val prefs = remember(context) { context.getSharedPreferences("bigfish-ui", 0) }
    var finished by remember { mutableStateOf(prefs.getBoolean(FINISHED, false)) }
    val replay = finished && vm.replayingGuide
    if (finished && !replay) {
        studio()
        return
    }
    var step by rememberSaveable(replay) {
        mutableIntStateOf(if (replay) 0 else prefs.getInt(CURRENT, 0).coerceIn(0, GUIDE_STEPS - 1))
    }
    var saving by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var tried by rememberSaveable { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun move(target: Int) {
        if (saving) return
        if (replay) {
            if (target in 0 until GUIDE_STEPS) step = target else vm.replayingGuide = false
            return
        }
        if (target < 0) { exit(); return }
        saving = true
        failed = false
        scope.launch {
            val saved = withContext(Dispatchers.IO) {
                runCatching {
                    val editor = prefs.edit()
                    if (target == GUIDE_STEPS) editor.putBoolean(FINISHED, true).remove(CURRENT)
                    else editor.putInt(CURRENT, target)
                    editor.commit()
                }.getOrDefault(false)
            }
            if (!saved) failed = true
            else if (target == GUIDE_STEPS) {
                if (!vm.configured && !vm.pendingConfig) openSetup()
                finished = true
            } else step = target
            saving = false
        }
    }
    BackHandler { move(step - 1) }
    val last = step == GUIDE_STEPS - 1
    val practice = step == 2 && !tried
    val colors = MaterialTheme.colorScheme
    Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.TopCenter) {
        val compact = LocalBigFishCompact.current
        Column(Modifier.widthIn(max = 560.dp).fillMaxSize().padding(horizontal = if (compact) 16.dp else 22.dp)) {
            Row(Modifier.fillMaxWidth().heightIn(min = 58.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("鲸语  ·  新手引导", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                if (replay) TextButton(onClick = { move(-1) }) { Text("结束重看") }
                else Text("${step + 1} / $GUIDE_STEPS", style = MaterialTheme.typography.bodyMedium, color = colors.primary)
            }
            Row(Modifier.fillMaxWidth().semantics { progressBarRangeInfo = ProgressBarRangeInfo((step + 1).toFloat(), 0f..GUIDE_STEPS.toFloat()) },
                horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                repeat(GUIDE_STEPS) { index ->
                    Spacer(Modifier.weight(1f).height(5.dp).background(if (index <= step) colors.primary else colors.outlineVariant, CircleShape))
                }
            }
            // Keep a gutter outside the scroller, including after the demo scrolls to its reply.
            Spacer(Modifier.height(8.dp))
            key(step) {
                val scroll = rememberScrollState()
                if (step == 2 && tried) {
                    // Wait for the new bubbles to be measured, including after a font change.
                    LaunchedEffect(scroll.maxValue) {
                        if (scroll.maxValue != Int.MAX_VALUE) scroll.scrollTo(scroll.maxValue)
                    }
                }
                Column(
                    Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(bottom = if (compact) 8.dp else 14.dp),
                    verticalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 16.dp, Alignment.CenterVertically),
                ) {
                    val title = when (step) {
                        0 -> "欢迎来到鲸语"
                        1 -> "连接你的模型"
                        2 -> "试着打个招呼"
                        else -> "想在 QQ 上聊？"
                    }
                    if (step == 0 && !compact) {
                        Box(Modifier.fillMaxWidth().height(134.dp)
                            .clip(MaterialTheme.shapes.extraLarge), contentAlignment = Alignment.Center) {
                            StudioSea(Modifier.matchParentSize())
                            StudioMascot(Modifier.size(106.dp))
                        }
                    }
                    Text(title, Modifier.semantics { heading(); liveRegion = LiveRegionMode.Polite },
                        style = if (compact) MaterialTheme.typography.titleLarge else MaterialTheme.typography.headlineMedium)
                    Text(if (compact) when (step) {
                        0 -> "先在手机聊，QQ 可选。"
                        1 -> "在「云端模型」填写三项。"
                        2 -> "先点「运行」，再去「聊天」。"
                        else -> "请用两个不同的账号。"
                    } else when (step) {
                        0 -> "先在手机里聊天，之后可以接入 QQ。"
                        1 -> "准备好环境后，在「云端模型」填这三项。"
                        2 -> "从「运行」启动机器人，再点「聊天」发消息。"
                        else -> "接入 QQ 需要两个不同的账号。"
                    }, style = MaterialTheme.typography.bodyLarge, color = colors.onSurfaceVariant)
                    when (step) {
                        0 -> if (compact) StudioCard {
                            if (vm.configured || vm.pendingConfig) {
                                Text("已有设置会保留。")
                            } else Text("预留 6 GB，解压时请留在鲸语。")
                            StudioInsetDivider()
                            Text("在设置里搜「字号」或「密钥」，就能直达。")
                        } else StudioCard {
                            if (vm.configured || vm.pendingConfig) {
                                GuideItem(R.drawable.ic_backup, "已有设置会保留", "看完引导就能回到运行页。")
                            } else GuideItem(R.drawable.ic_home, "首次准备", "预留 6 GB，解压时留在应用内。")
                            StudioInsetDivider(46.dp)
                            GuideItem(R.drawable.ic_settings, "设置里可以搜索", "试试搜「字号」或「密钥」。")
                        }
                        1 -> {
                            if (compact) StudioCard {
                                GuideItem(R.drawable.ic_link, "API 地址")
                                GuideItem(R.drawable.ic_visibility_off, "API Key")
                                GuideItem(R.drawable.ic_ai, "模型名称")
                            } else StudioCard {
                                GuideItem(R.drawable.ic_link, "API 地址", "选服务商可自动填入。")
                                GuideItem(R.drawable.ic_visibility_off, "API Key", "向服务商获取，妥善保管。")
                                GuideItem(R.drawable.ic_ai, "模型名称", "从列表选择或手动填写。")
                            }
                            Text(if (compact) "测试和聊天会发给服务商，可能收费。" else "选「查看改动」再「现在应用」。测试和聊天会向服务商发送内容，可能产生费用。",
                                style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
                        }
                        2 -> PracticeChat(tried)
                        else -> {
                            if (compact) StudioCard {
                                Text("在「云端模型」绑定常用的主人 QQ。")
                                StudioInsetDivider()
                                Text("在「QQ 登录」中登录机器人小号。")
                            } else StudioCard {
                                GuideItem(R.drawable.ic_persona, "主人 QQ", "在「云端模型」里填你日常使用的号码。")
                                StudioInsetDivider(46.dp)
                                GuideItem(R.drawable.ic_bot, "机器人 QQ", "在「QQ 登录」中用另一个账号登录。")
                            }
                            Text(if (compact) "连通后，用主人号私聊机器人。" else "等 QQ 在线、消息通道连通后，用主人号私聊机器人。想让好友或群也能聊，就到「回复规则」添加号码。",
                                style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
                        }
                    }
                }
            }
            if (failed) Text("进度未保存，请检查可用空间后重试。", color = colors.error)
            Row(Modifier.fillMaxWidth().padding(vertical = 16.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (step > 0) IconButton(onClick = { move(step - 1) }, enabled = !saving) {
                    Icon(painterResource(R.drawable.ic_back), "上一步")
                }
                LiquidButton(onClick = { if (practice) tried = true else move(step + 1) },
                    modifier = Modifier.weight(1f), enabled = !saving && (!last || vm.loaded || replay)) {
                    Text(when {
                        practice -> "试发「你好」"
                        !last -> "下一步"
                        replay -> "完成"
                        !vm.loaded -> "正在读取设置"
                        vm.configured || vm.pendingConfig -> "进入鲸语"
                        else -> "开始设置"
                    })
                }
            }
        }
    }
}

@Composable private fun GuideItem(icon: Int, title: String, body: String = "") {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(vertical = if (body.isEmpty()) 0.dp else 4.dp),
        verticalAlignment = if (body.isEmpty()) Alignment.CenterVertically else Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.size(36.dp).background(colors.primaryContainer, CircleShape), contentAlignment = Alignment.Center) {
            Icon(painterResource(icon), null, Modifier.size(21.dp), tint = colors.primary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            if (body.isNotEmpty()) Text(body, style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
        }
    }
}

@Composable private fun PracticeChat(tried: Boolean) {
    val colors = MaterialTheme.colorScheme
    StudioCard {
        Text("离线演示 · 不联网", style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            StudioMascot(Modifier.size(44.dp))
            Text(if (LocalBigFishCompact.current) "我是鱼鱼！" else "我叫鱼鱼，想和我聊聊吗？",
                style = MaterialTheme.typography.bodyLarge)
        }
        if (tried) {
            Surface(Modifier.align(Alignment.End), shape = MaterialTheme.shapes.medium, color = colors.primary) {
                Text("你好", Modifier.padding(horizontal = 18.dp, vertical = 10.dp))
            }
            Text("你好呀！今天有什么想分享的？", Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodyLarge)
        }
    }
}
