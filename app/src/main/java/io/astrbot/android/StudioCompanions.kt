package io.astrbot.android

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.astrbot.android.core.ServiceId
import io.astrbot.android.runtime.*
import kotlinx.coroutines.*
import org.json.JSONObject
import java.io.File
import kotlinx.coroutines.sync.withLock

@Composable internal fun StudioCompanions(vm: StudioModel, state: ManagerState) {
    val context = LocalContext.current
    val repository = remember { BundledCompanionPlugins(context) }
    var options by remember { mutableStateOf(CompanionSettings()) }
    var loaded by remember { mutableStateOf(false) }
    var memoryInstalled by remember { mutableStateOf(false) }
    var chatInstalled by remember { mutableStateOf(false) }
    LaunchedEffect(state.completedOperation) {
        try {
            withContext(Dispatchers.IO) { Triple(repository.readSettings(), repository.installed(CompanionConfiguration.MEMORY), repository.installed(CompanionConfiguration.GROUP)) }
                .let { (saved, memory, chat) -> options = saved; memoryInstalled = memory; chatInstalled = chat }
            loaded = true
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { vm.error = "增强设置暂时无法读取，请查看日志" }
    }
    val enabled = loaded && !state.busy && !vm.busy
    StudioCard("记忆", "偏好按会话和角色保存在本机。使用记忆时会消耗模型额度。") {
        StudioSwitch("长期记忆", "记住偏好和约定。关闭后保留已有数据。", options.memory, enabled) { options = options.copy(memory = it) }
        StudioSwitch("自动整理长对话", "用当前模型生成摘要，会增加调用费用。", options.summaries, enabled && options.memory) { options = options.copy(summaries = it) }
        if (options.summaries) {
            Text("每 ${options.summaryEvents} 条对话事件尝试整理（用户消息和机器人回复分别计数）")
            Slider(options.summaryEvents.toFloat(), { options = options.copy(summaryEvents = it.toInt()) }, valueRange = 8f..100f, steps = 91, enabled = enabled)
            Text("只按消息数量触发，不在空闲时批量调用；每会话每小时最多 4 次自动总结调用。", style = MaterialTheme.typography.bodySmall)
        }
    }
    StudioCard("更自然地聊天") {
        StudioSwitch("拟人分段回复", "分几次发送短句，无需额外调用模型。", options.naturalReplies, enabled) { options = options.copy(naturalReplies = it) }
        StudioSwitch("群聊区分发言人", "在消息里带上群成员昵称和 QQ 号。", options.groupMemberIdentity, enabled) { options = options.copy(groupMemberIdentity = it) }
        StudioSwitch("拟人群聊增强", "只在允许的群内判断何时回复，会增加模型用量。", options.groupChat, enabled) { options = options.copy(groupChat = it) }
        if (options.groupChat) Text("请先添加群号，并允许文字唤醒。", style = MaterialTheme.typography.bodySmall)
        StudioTile("回复规则", "调整群号、唤醒方式与允许名单", { vm.go(StudioPage.ACCESS) })
    }
    val running = state.services.getValue(ServiceId.ASTRBOT).desiredRunning
    LiquidButton(onClick = { vm.run("保存陪伴增强设置") {
        val selected = options
        withContext(Dispatchers.IO) { RuntimeStore.operationLock.withLock {
            check(!RuntimeStore.state.value.busy) { "请等待当前任务完成" }
            if (selected.groupChat) {
                val bot = requireNotNull(DurableFiles.read(File(context.filesDir, "persistent/astrbot/data/cmd_config.json"))) { "请先保存模型和允许的群号" }
                check(CompanionConfiguration.groupChat(JSONObject(), bot, selected).getBoolean("enable_group_chat")) {
                    "请先在「回复规则」添加群号并允许文字唤醒，保存后再启用群聊增强"
                }
            }
            repository.saveSettings(selected)
        } }
        if (running) RuntimeService.command(context, "restart", ServiceId.ASTRBOT)
        vm.notice = if (running) "增强设置已保存，正在重新启动思考引擎" else "已保存，下次启动思考引擎时应用"
    } }, Modifier.fillMaxWidth(), enabled = enabled && state.componentsReady) {
        Text(if (running) "保存并重启思考引擎" else "保存增强设置")
    }
    if (!state.componentsReady) Text("先在初次设置中准备运行环境，再保存设置。", style = MaterialTheme.typography.bodySmall)
    StudioCard {
        StudioDisclosure("插件状态与许可") {
            Text("首次启动会离线部署插件，保留已有同名安装。")
            StudioStatus("Memory Companion 2.6.6", if (memoryInstalled) "已部署，加载状态见插件页" else "随包，等待首次启动")
            StudioStatus("Chat Plus 1.2.3.hotfix.2", if (chatInstalled) "已部署，加载状态见插件页" else "随包，等待首次启动")
            StudioTile("插件加载状态", "查看运行状态或错误", { vm.go(StudioPage.PLUGINS) })
            Text("在 QQ 发送 /mcomp status 查看记忆状态，用 /mcomp search 关键词 搜索记忆。")
            Text("Memory Companion · menglimi · MIT\nChat Plus · Him666233 · AGPL-3.0\n原始源码、固定提交、原许可与移动配置改动说明均随包提供。", style = MaterialTheme.typography.bodySmall)
            StudioTile("开源许可", "查看原作者与完整许可声明", { vm.go(StudioPage.LICENSES) })
        }
    }
}
