// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun ChatHeaderActions(vm: StudioModel) {
    var historyOpen by remember { mutableStateOf(false) }
    var confirmNew by remember { mutableStateOf(false) }
    val enabled = !vm.chatting && !vm.stoppingChat && !vm.switchingChat
    TextButton(onClick = { historyOpen = true }, enabled = enabled) { Text("最近") }
    TextButton(onClick = {
        if (vm.messages.isEmpty() && vm.chatDraft.isBlank()) vm.newChat() else confirmNew = true
    }, enabled = enabled) { Text("新对话") }

    if (confirmNew) AlertDialog(
        onDismissRequest = { confirmNew = false },
        title = { Text("开始新对话？") },
        text = { Text("已保存的聊天记录可从「最近」重新打开。") },
        confirmButton = { TextButton(onClick = { confirmNew = false; vm.newChat() }) { Text("新对话") } },
        dismissButton = { TextButton(onClick = { confirmNew = false }) { Text("取消") } },
    )
    if (historyOpen) ModalBottomSheet(onDismissRequest = { historyOpen = false }) {
        var rows by remember { mutableStateOf<List<Pair<String, String>>?>(null) }
        var query by remember { mutableStateOf("") }
        var failed by remember { mutableStateOf(false) }
        var attempt by remember { mutableIntStateOf(0) }
        LaunchedEffect(attempt) {
            failed = false
            try { rows = vm.recentChats() }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { failed = true }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("最近对话", style = MaterialTheme.typography.titleLarge)
            val result = rows
            when {
                failed -> {
                    Text("暂时读不到会话，请检查思考引擎和本机账号。")
                    TextButton(onClick = { attempt++ }) { Text("重试") }
                }
                result == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
                result.isEmpty() -> Text("还没有保存的本机对话")
                else -> {
                    StudioField(query, { query = it }, "搜索会话", clearable = true)
                    val matches = result.filter { it.second.contains(query.trim(), true) }
                    if (matches.isEmpty()) Text("没有匹配的对话")
                    LazyColumn(Modifier.heightIn(max = 380.dp)) {
                        items(matches) { (id, title) ->
                            StudioTile(title.substringBeforeLast(" · "), title.substringAfterLast(" · ", ""),
                                { historyOpen = false; vm.selectChat(id) },
                                badge = if (vm.isCurrentChat(id)) "当前" else null,
                                iconRes = R.drawable.ic_document)
                        }
                    }
                }
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable internal fun ChatTools(vm: StudioModel, enabled: Boolean) {
    var open by remember { mutableStateOf(false) }
    var replacement by remember { mutableStateOf<String?>(null) }
    IconButton(onClick = { open = true }, enabled = enabled) {
        Icon(painterResource(R.drawable.ic_more), contentDescription = "对话工具")
    }
    if (open) ModalBottomSheet(onDismissRequest = { open = false }) {
        fun fill(command: String, useDraft: Boolean = false) {
            open = false
            val text = "/鲸语 $command"
            when {
                useDraft -> vm.chatDraft = text + vm.chatDraft
                vm.chatDraft.isBlank() -> vm.chatDraft = text
                else -> replacement = text
            }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)) {
            Text("对话工具", style = MaterialTheme.typography.titleLarge)
            Text("先填入输入框，确认后再发送。", style = MaterialTheme.typography.bodySmall)
            StudioTile("记下进度", "将草稿作为书签正文，最多 500 字", { fill("记下 ", true) }, iconRes = R.drawable.ic_document)
            StudioTile("我的书签", "查看当前会话和角色的书签编号", { fill("书签") }, iconRes = R.drawable.ic_logs)
            StudioTile("接着聊", "填写书签编号，续聊会调用模型", { fill("接着 ") }, iconRes = R.drawable.ic_ai)
            StudioTile("查资料", "从绑定的知识库查找原文，可能使用检索额度", { fill("查资料 ", true) }, iconRes = R.drawable.ic_link)
            StudioTile("为什么没回", "检查最近 10 分钟内的主人 QQ 私聊", { fill("为什么没回") }, iconRes = R.drawable.ic_bot)
            Spacer(Modifier.height(18.dp))
        }
    }
    replacement?.let { text ->
        AlertDialog(onDismissRequest = { replacement = null }, title = { Text("替换现有草稿？") },
            text = { Text(text) },
            confirmButton = { TextButton(onClick = { vm.chatDraft = text; replacement = null }, enabled = enabled) { Text("替换") } },
            dismissButton = { TextButton(onClick = { replacement = null }) { Text("保留草稿") } })
    }
}
