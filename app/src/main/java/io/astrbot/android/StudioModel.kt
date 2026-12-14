// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.app.Application
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.astrbot.android.core.*
import io.astrbot.android.runtime.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject
import org.json.JSONArray

internal enum class StudioPage(val title: String, val section: String = "鲸鱼工作室") {
    // Keep the stored route name for existing shortcuts and notification intents.
    HOME("运行"), CHAT("聊天"), TOOLS("管理"), ME("设置"),
    SETUP("初次设置", "准备环境、保存模型、试聊，再按需接入 QQ"), MODEL("云端模型", "模型名称、服务地址、密钥和云端识图"), PROVIDERS("模型库", "管理服务商与模型"), QQ("QQ 登录", "扫码登录或完成验证"),
    ACCESS("回复规则", "好友和群允许名单、唤醒词"), PERSONAS("人设", "查看或切换当前人设"), PERSONA_LIBRARY("人设仓库", "浏览或导入角色卡"), ENGINE("引擎设置", "AstrBot 原生设置"), CAPABILITIES("工具与技能", "扩展模型能力"), HISTORY("聊天记录", "查看历史消息"),
    SESSIONS("会话", "配置独立的聊天会话"), PLUGINS("插件", "管理已安装的插件"), PLUGIN_MARKET("发现插件", "浏览社区插件"), KNOWLEDGE("知识库", "管理文档与索引"),
    FISH_LETTERS("鱼鱼来信", "B 站来信收件箱"), SCHEDULE("定时任务", "查看任务计划"), STATS("用量", "查看模型用量"), LOGS("运行日志", "查看组件日志"),
    BACKUP("备份与恢复", "本机快照和共享备份"), STORAGE("存储空间", "查看数据占用"), BACKGROUND("后台运行", "自动重连、掉线通知和开机恢复"),
    APPEARANCE("外观与字号", "浅色、深色或跟随系统"), ABOUT("关于与更新", "版本、作者和更新"), LICENSES("开源许可", "查看第三方许可"),
    SERVICES("运行详情", "组件状态、资源用量和启停"), ACCOUNT("本机管理账号", "登录 AstrBot、填入或重置初始密码"), GUIDE("使用指南", "安装、连接与排障"),
    COMPANIONS("陪伴增强", "记忆与拟人聊天"), DIAGNOSTICS("快速排障", "设备与连接建议"), TERMINAL("终端", "高级工具"), EXTENSIONS("扩展服务", "按需启用")
}

internal data class StudioMessage(val mine: Boolean, val text: String)
internal class StudioConfigPreview(val input: BigFishInput, val preferencesOnly: Boolean, val firstSetup: Boolean, val changes: List<String>, val revision: String)
internal class StudioVerificationFailure(val preview: StudioConfigPreview, val deferred: Boolean, val reason: String)

internal class StudioModel(application: Application) : AndroidViewModel(application) {
    val api by lazy { StudioApi(application) }
    val history = mutableStateListOf<StudioPage>()
    var page by mutableStateOf(StudioPage.HOME)
    var loaded by mutableStateOf(false)
    var replayingGuide by mutableStateOf(false)
    var showOwnerField by mutableStateOf(false)
        private set
    fun bindOwner() {
        go(StudioPage.MODEL)
        showOwnerField = true
    }
    var owner by mutableStateOf("")
    var endpoint by mutableStateOf(BigFishModelPresets.all.first().endpoint)
    var model by mutableStateOf(BigFishModelPresets.all.first().model)
    var savedModel by mutableStateOf("")
        private set
    var key by mutableStateOf("")
    var customHeaders by mutableStateOf("")
    var friends by mutableStateOf("")
    var groups by mutableStateOf("")
    var options by mutableStateOf(BigFishOptions())
    var wakeWord by mutableStateOf("鲸语")
    var configured by mutableStateOf(false)
    var ownerSaved by mutableStateOf(false)
        private set
    var configRequest by mutableStateOf<String?>(null)
    var configPreview by mutableStateOf<StudioConfigPreview?>(null)
        private set
    var verificationFailure by mutableStateOf<StudioVerificationFailure?>(null)
        private set
    var pendingConfig by mutableStateOf(false)
        private set
    private var returnToSetupAfterConfig = false
    var busy by mutableStateOf(false)
    var task by mutableStateOf("")
    private var displayedError by mutableStateOf<String?>(null)
    var error: String?
        get() = displayedError
        set(value) { displayedError = value?.let(io.astrbot.android.core.SecretRedactor::redact)?.take(240) }
    var notice by mutableStateOf<String?>(null)
    private var session by mutableStateOf("")
    private val drafts = SessionDrafts()
    var switchingChat by mutableStateOf(false)
        private set
    val chatTitle: String get() = messages.firstOrNull { it.mine && !it.text.startsWith("/") }
        ?.text?.lineSequence()?.firstOrNull()?.take(32)?.ifBlank { null } ?: if (session.isBlank()) "新会话" else "本机对话"
    private var identity = ""
    private var chatEpoch = 0L
    private var recent = emptyList<Pair<String,String>>()
    private var recentUntil = 0L
    private val chatPrefs by lazy { context.getSharedPreferences("studio-chat-v2", android.content.Context.MODE_PRIVATE) }
    private val chatScope get() = InstalledVersions.digest(listOf(context.filesDir.absolutePath, identity))
    private val position get() = "session-$chatScope"
    private val trialKey get() = "trial-$chatScope"
    var chatDraft by mutableStateOf("")
    val messages = mutableStateListOf<StudioMessage>()
    var chatting by mutableStateOf(false)
    var receivedChatReply by mutableStateOf(false)
        private set
    var stoppingChat by mutableStateOf(false)
    private var chatJob: Job? = null
    private var work: Job? = null
    private val context get() = getApplication<Application>()
    init {
        viewModelScope.launch {
            try {
                val (snapshot, restore) = withContext(Dispatchers.IO) {
                    RuntimeStore.operationLock.withLock {
                        RuntimeStore.refreshReadiness(context)
                        val repository = BigFishSetupRepository(context)
                        // A half-written configuration must never populate the editor, even briefly.
                        if (repository.needsRecovery) null to true
                        else repository.studioSnapshot() to BackgroundRecovery.hasDesiredServices(context)
                    }
                }
                if (snapshot == null) {
                    val pending = RuntimeStore.state.value.pendingRequests
                    if (pending.isNotEmpty()) RuntimeStore.state.first { state -> pending.none { it in state.pendingRequests } }
                    if (withContext(Dispatchers.IO) { BigFishSetupRepository(context).needsRecovery }) {
                        val id = RuntimeService.command(context, "reconcile")
                        RuntimeStore.state.first { id !in it.pendingRequests }
                    }
                    reload()
                    return@launch
                }
                applySnapshot(snapshot)
                loaded = true
                if (!RuntimeStore.state.value.busy && restore && RuntimeStore.owner == null) {
                    RuntimeService.command(context, "reconcile")
                } else if (!RuntimeStore.state.value.busy) {
                    // A running command already refreshes backups, versions and extensions on completion.
                    withContext(Dispatchers.IO) {
                        RuntimeStore.operationLock.withLock {
                            if (!RuntimeStore.state.value.busy) RuntimeStore.refreshInstallation(context)
                        }
                    }
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { error = "暂时无法读取运行状态，可在运行日志中查看详情" }
            finally { loaded = true }
        }
    }
    private suspend fun reload() = applySnapshot(withContext(Dispatchers.IO) {
        RuntimeStore.operationLock.withLock { BigFishSetupRepository(context).studioSnapshot() }
    })
    private fun applySnapshot(snapshot: BigFishSetupRepository.StudioSnapshot) {
        val record = snapshot.summary
        val savedOptions = BigFishConfig.readOptions(record?.optJSONObject("options"))
        applyChatIdentity(snapshot.chat)
        configured = record != null
        ownerSaved = !record?.optString("owner").isNullOrBlank()
        pendingConfig = snapshot.pending
        customHeaders = BigFishInput.formatHeaders(snapshot.headers)
        owner = record?.optString("owner").orEmpty()
        val preset = BigFishModelPresets.all.first()
        endpoint = record?.optString("endpoint", preset.endpoint) ?: preset.endpoint
        model = record?.optString("model", preset.model) ?: preset.model
        savedModel = record?.optString("model").orEmpty()
        friends = record?.optString("friends").orEmpty()
        groups = record?.optString("groups").orEmpty()
        options = savedOptions
        wakeWord = options.wakeWord
    }
    fun go(value: StudioPage, root: Boolean = false) {
        if (value == page) return
        if (root) history.clear() else history.add(page)
        showOwnerField = false
        page = value; error = null; notice = null
    }
    fun back(): Boolean {
        if (history.isEmpty()) return false
        showOwnerField = false
        page = history.removeAt(history.lastIndex); error = null; notice = null; return true
    }
    fun run(label: String, block: suspend () -> Unit) {
        if (busy) return
        busy = true; task = label; error = null; notice = null
        work = viewModelScope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (e: Exception) { error = e.message?.let(io.astrbot.android.core.SecretRedactor::redact)?.take(240) ?: "操作未完成，请稍后重试" }
            finally { busy = false; task = ""; work = null }
        }
    }
    fun cancel() { work?.cancel() }
    fun saveConfig() = run("检查配置改动") {
        check(!RuntimeStore.state.value.busy) { "请等待当前任务完成" }
        val repository = BigFishSetupRepository(context)
        val preferencesOnly = page == StudioPage.ACCESS
        val draftOptions = options
        val draftWakeWord = wakeWord
        val preview = withContext(Dispatchers.IO) {
            val saved = repository.summary()
            val revision = repository.revision(preferencesOnly)
            if (!preferencesOnly && !saved?.optString("endpoint").isNullOrBlank() &&
                BigFishInput.normalizeEndpoint(endpoint) != saved?.optString("endpoint")) {
                val prior = repository.savedHeadersFor(saved!!.getString("endpoint"))
                require(BigFishInput.parseHeaders(customHeaders).none { entry -> prior.any { it.key.equals(entry.key, true) && it.value == entry.value } }) {
                    "更换接口地址时，请先清除旧地址的自定义请求头"
                }
            }
            val pageOptions = BigFishConfig.optionsForSave(
                BigFishConfig.readOptions(saved?.optJSONObject("options")), draftOptions, draftWakeWord, preferencesOnly)
            val input = if (preferencesOnly) {
                check(saved != null) { "请先在云端模型页面保存主人和模型配置" }
                val savedEndpoint = saved.getString("endpoint")
                BigFishInput(saved.getString("owner"), savedEndpoint, saved.getString("model"), repository.savedKeyFor(savedEndpoint),
                    friends, groups, pageOptions, repository.savedHeadersFor(savedEndpoint))
            } else BigFishInput(owner, endpoint, model, key.ifBlank { repository.savedKeyFor(endpoint) },
                BigFishInput.parseIds(saved?.optString("friends").orEmpty()).filterNot { it == saved?.optString("owner") }.joinToString(","),
                saved?.optString("groups").orEmpty(),
                pageOptions,
                BigFishInput.parseHeaders(customHeaders))
            StudioConfigPreview(input, preferencesOnly, saved == null, repository.changedFields(input), revision)
        }
        if (preview.changes.isEmpty()) {
            if (!preferencesOnly) key = ""
            notice = "设置没有改动"
        } else configPreview = preview
    }

    fun closeConfigPreview() { configPreview = null }
    fun closeVerificationFailure() { verificationFailure = null }

    fun confirmConfig(deferred: Boolean, skipVerification: Boolean = false) = run(if (deferred) "保存待应用设置" else "应用设置") {
        val preview = configPreview ?: verificationFailure?.preview ?: return@run
        configPreview = null
        verificationFailure = null
        val input = preview.input
        val verifyModel = preview.firstSetup || preview.changes.any { it in setOf("API 地址", "模型", "API 密钥", "自定义请求头") }
        if (verifyModel && !skipVerification) {
            try {
                BigFishModelVerifier().verify(input)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                val reason = e.message?.let(io.astrbot.android.core.SecretRedactor::redact)?.take(240) ?: "直连测试未通过"
                verificationFailure = StudioVerificationFailure(preview, deferred, reason)
                return@run
            }
        }
        val verifiedAt = if (verifyModel && skipVerification) 0L else System.currentTimeMillis()
        val id = withContext(Dispatchers.IO) {
            RuntimeStore.operationLock.withLock {
                check(!RuntimeStore.state.value.busy) { "当前服务正在处理任务，请稍后重试" }
                BigFishSetupRepository(context).request(input, verifiedAt, preview.preferencesOnly, deferred, preview.revision)
            }
        }
        if (verifyModel) ModelRecents(context).remember(input.endpoint, input.model)
        if (verifyModel) receivedChatReply = false
        key = ""
        pendingConfig = true
        if (deferred) {
            notice = if (verifyModel && skipVerification) "已跳过直连测试并保存，下次启动 AstrBot 时应用" else "已保存，下次启动 AstrBot 时应用"
        } else {
            returnToSetupAfterConfig = preview.firstSetup
            configRequest = RuntimeService.command(context, "bigfish-configure", updateId = id)
        }
    }

    fun applyPendingConfig() = run("应用待生效设置") {
        check(!RuntimeStore.state.value.busy) { "请等待当前任务完成" }
        val id = withContext(Dispatchers.IO) { BigFishSetupRepository(context).pendingId() } ?: return@run
        returnToSetupAfterConfig = !configured
        configRequest = RuntimeService.command(context, "bigfish-configure", updateId = id)
    }

    fun discardPendingConfig() = run("丢弃待应用设置") {
        withContext(Dispatchers.IO) {
            RuntimeStore.operationLock.withLock { BigFishSetupRepository(context).discardPending() }
        }
        reload()
        notice = "已丢弃待应用设置"
    }

    suspend fun onConfigOperationCompleted(id: String?, succeeded: Boolean) {
        try { refreshCompletedConfig(id, succeeded) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { error = "暂时无法读取配置，请检查运行日志" }
    }

    private suspend fun refreshCompletedConfig(id: String?, succeeded: Boolean) {
        if (id != null && id == configRequest) {
            configRequest = null
            if (succeeded) {
                reload()
                if (returnToSetupAfterConfig) {
                    go(StudioPage.HOME, true)
                    go(StudioPage.SETUP)
                    notice = "模型已保存，可以试用本机对话"
                } else {
                    notice = "设置已应用"
                }
            }
            returnToSetupAfterConfig = false
        } else if (pendingConfig && withContext(Dispatchers.IO) { !BigFishSetupRepository(context).pending }) {
            reload()
        }
    }
    fun testModel() = run("测试当前模型连接") {
        val base = endpoint; val selectedModel = model; val suppliedKey = key
        val headers = BigFishInput.parseHeaders(customHeaders)
        val credentials = withContext(Dispatchers.IO) {
            val repository = BigFishSetupRepository(context)
            val previous = repository.summary()?.optString("endpoint").orEmpty()
            if (previous.isNotBlank() && BigFishInput.normalizeEndpoint(previous) != BigFishInput.normalizeEndpoint(base)) {
                val old = repository.savedHeadersFor(previous)
                require(headers.none { entry -> old.any { it.key.equals(entry.key, true) && it.value == entry.value } }) {
                    "更换接口地址时，请先清除旧地址的自定义请求头"
                }
            }
            suppliedKey.ifBlank { repository.savedKeyFor(base) }
        }
        val input = BigFishInput("", base, selectedModel, credentials, customHeaders = headers)
        val begin = android.os.SystemClock.elapsedRealtime()
        BigFishModelVerifier().verify(input)
        val elapsed = android.os.SystemClock.elapsedRealtime() - begin
        ModelRecents(context).remember(input.endpoint, input.model)
        notice = "连接测试通过 · ${elapsed} 毫秒 · 配置未保存"
    }
    private suspend fun readChatIdentity() {
        applyChatIdentity(withContext(Dispatchers.IO) { BigFishSetupRepository(context).chatIdentity() })
    }
    private fun applyChatIdentity(chat: BigFishSetupRepository.ChatIdentity) {
        val user = chat.username
        val revision = chat.revision
        if (user != identity) {
            drafts.clear()
            if (identity.isNotBlank()) chatDraft = ""
            chatEpoch++; session = ""; recent = emptyList(); messages.clear(); identity = user
        }
        receivedChatReply = revision.isNotBlank() && identity.isNotBlank() && chatPrefs.getString(trialKey, null) == revision
    }

    private fun switchDraft(target: String) {
        chatDraft = drafts.switch(session, target, chatDraft)
    }

    suspend fun recentChats(): List<Pair<String, String>> {
        readChatIdentity()
        check(identity.isNotBlank()) { "请先登录本机管理账号" }
        val epoch = chatEpoch
        val rows = api.bot("/api/chat/sessions") as JSONArray
        return if (epoch == chatEpoch) StudioChatState.recent(rows, identity) else emptyList()
    }

    fun isCurrentChat(id: String) = id == session

    fun selectChat(id: String) {
        if (chatting || stoppingChat || switchingChat || id == session) return
        switchingChat = true
        error = null
        viewModelScope.launch {
            try {
                readChatIdentity()
                check(identity.isNotBlank())
                openHistory(id, ++chatEpoch)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                error = "无法打开这段对话，请检查引擎状态或重新选择。"
            } finally {
                switchingChat = false
            }
        }
    }

    fun newChat() {
        if (chatting || stoppingChat || switchingChat) return
        if (session.isBlank()) chatDraft = "" else switchDraft("")
        chatEpoch++; session = ""; messages.clear(); error = null
        chatPrefs.edit().remove(position).apply()
    }

    private suspend fun openHistory(id: String, epoch: Long) {
        val encoded = java.net.URLEncoder.encode(id, "UTF-8")
        val value = api.bot("/api/chat/get_session?session_id=$encoded&page_size=200") as JSONObject
        val history = StudioChatState.history(value, id, identity)
        if (epoch != chatEpoch) return
        switchDraft(id)
        session = id; messages.clear(); messages.addAll(history)
        chatPrefs.edit().putString(position, id).apply()
    }

    suspend fun restoreChat() {
        if (chatting || stoppingChat || switchingChat) return
        readChatIdentity()
        if (chatting || switchingChat || identity.isBlank() || session.isNotEmpty()) return
        val id = chatPrefs.getString(position, null)?.takeIf(String::isNotBlank) ?: return
        val epoch = ++chatEpoch
        switchingChat = true
        try { openHistory(id, epoch) }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { if (epoch == chatEpoch) error = "暂时无法恢复上次对话，可用 /鲸语 最近对话 重新选择" }
        finally { switchingChat = false }
    }

    private suspend fun historyCommand(text: String, epoch: Long): Boolean {
        if (text == "/鲸语 最近对话") {
            val items = api.bot("/api/chat/sessions") as JSONArray
            if (epoch != chatEpoch) return true
            recent = StudioChatState.recent(items, identity)
            recentUntil = android.os.SystemClock.elapsedRealtime() + 300_000
            val result = if (recent.isEmpty()) "还没有可打开的本机对话。" else recent.mapIndexed { i, pair ->
                "${i+1}. ${pair.second}"
            }.joinToString("\n", postfix = "\n5 分钟内发送 /鲸语 打开 1 可切换到第 1 项。")
            messages.add(StudioMessage(false, result)); return true
        }
        if (!text.startsWith("/鲸语 打开")) return false
        val index = text.removePrefix("/鲸语 打开").trim().toIntOrNull() ?: 0
        require(index in 1..recent.size && android.os.SystemClock.elapsedRealtime() < recentUntil) {
            "编号无效或已过期，请先发送 /鲸语 最近对话"
        }
        openHistory(recent[index - 1].first, epoch); return true
    }

    fun send() {
        if (chatting || stoppingChat || switchingChat || chatDraft.isBlank()) return
        val text = chatDraft.trim(); chatDraft = ""; chatting = true; error = null
        chatJob = viewModelScope.launch {
            var started = false
            try {
                readChatIdentity()
                check(identity.isNotBlank()) { "请先确认本机管理账号和思考引擎已就绪" }
                val epoch = ++chatEpoch
                if (historyCommand(text, epoch)) return@launch
                if (session.isBlank()) {
                    val last = chatPrefs.getString(position, null)
                    if (!last.isNullOrEmpty()) openHistory(last, epoch)
                    else {
                        val created = (api.bot("/api/chat/new_session") as JSONObject).getString("session_id")
                        if (epoch != chatEpoch) return@launch
                        session = created; chatPrefs.edit().putString(position, created).apply()
                    }
                }
                val revision = withContext(Dispatchers.IO) { BigFishSetupRepository(context).modelRevision() }
                if (epoch != chatEpoch) return@launch
                val id = session; val turn = StudioChatTurn(id)
                messages.add(StudioMessage(true, text)); messages.add(StudioMessage(false, "")); val index = messages.lastIndex
                started = true
                api.sendChat(id, text) { event ->
                    withContext(Dispatchers.Main) {
                        if (epoch == chatEpoch && session == id) {
                            turn.receive(event)
                            if (messages[index].text != turn.text) messages[index] = StudioMessage(false, turn.text)
                        }
                    }
                }
                if (epoch != chatEpoch || session != id) return@launch
                check(turn.ended) { "回复中断，已保留收到的内容，请先核对聊天记录" }
                if (turn.text.isBlank()) messages[index] = StudioMessage(false, "这次没有收到文字回复，请检查模型或插件设置。")
                if (turn.verified && !text.startsWith("/") && revision.isNotEmpty() && !pendingConfig &&
                    withContext(Dispatchers.IO) { BigFishSetupRepository(context).modelRevision() } == revision && epoch == chatEpoch) {
                    chatPrefs.edit().putString(trialKey, revision).apply(); receivedChatReply = true
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (e: Exception) {
                if (!started && chatDraft.isEmpty()) chatDraft = text
                error = e.message?.let(SecretRedactor::redact)?.take(220) ?: "没有收到回复，请稍后重试"
            } finally { chatting = false; chatJob = null }
        }
    }
    fun stopChat() {
        if (stoppingChat) return
        chatEpoch++
        val current = session; val pending = chatJob
        stoppingChat = true
        viewModelScope.launch {
            try {
                pending?.cancelAndJoin()
                if (current.isNotBlank()) {
                    val result = api.bot("/api/chat/stop", "POST", JSONObject().put("session_id", current)) as JSONObject
                    check(result.optInt("stopped_count") > 0)
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) {
                session = ""; chatPrefs.edit().remove(position).apply()
                error = "未确认远端已停止，下次发送会建立新对话"
            } finally { stoppingChat = false }
        }
    }
    override fun onCleared() { key = ""; customHeaders = ""; api.close(); super.onCleared() }
}
