// SPDX-License-Identifier: MIT
package io.astrbot.android.runtime

import android.content.Context
import android.system.Os
import io.astrbot.android.core.BigFishInput
import io.astrbot.android.core.ServiceId
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.SecureRandom
import java.security.MessageDigest

/** Mutations run under RuntimeStore.operationLock with AstrBot stopped. */
internal class BigFishSetupRepository(private val context: Context) {
    private val root = File(context.filesDir, "persistent")
    private val request = File(root, "manager/bigfish-request.json")
    private val journal = File(context.filesDir, "operations/bigfish-setup.json")
    private val summary = File(root, "manager/bigfish-setup.json")
    private val configuration = File(root, "astrbot/data/cmd_config.json")
    val pending get() = DurableFiles.exists(request)
    val needsRecovery get() = DurableFiles.exists(journal)

    fun summary(): JSONObject? = safeRead(summary)
    fun pendingId(): String? = safeRead(request)?.optString("requestId")?.takeIf(String::isNotBlank)
    fun deferred(): Boolean = safeRead(request)?.optBoolean("deferred") == true
    fun discardPending() {
        check(!needsRecovery) { "请先恢复上次设置" }
        if (pending) DurableFiles.removeRecord(request)
    }
    fun beginDeferredAttempt() {
        val value = safeRead(request) ?: return
        if (value.optBoolean("deferred")) write(request, value.put("deferred", false))
    }

    fun qqConfigured(): Boolean = safeRead(configuration)?.let { document ->
        BigFishConfig.owner(document).isNotBlank() && QqPlatform.bridge(document)?.enabled == true
    } == true

    // Hash only the projection owned by the current form. No credentials in presentation state.
    fun revision(rules: Boolean): String {
        val doc = safeRead(configuration) ?: JSONObject()
        val values = JSONArray().put(BigFishConfig.owner(doc))
        if (rules) {
            val settings = doc.optJSONObject("platform_settings") ?: JSONObject()
            values.put(doc.optJSONArray("wake_prefix"))
            for (field in listOf("id_whitelist", "enable_id_white_list", "friend_message_needs_wake_prefix",
                "reply_with_quote", "reply_with_mention", "rate_limit")) values.put(settings.opt(field))
            values.put(doc.optJSONObject("agent_runner")?.optJSONObject("config")?.optJSONObject("compression")?.opt("max_turns"))
        } else {
            values.put(modelRevision(doc))
        }
        return digest(values.toString())
    }
    class ChatIdentity(val username: String, val revision: String)
    class StudioSnapshot(val summary: JSONObject?, val pending: Boolean, val headers: Map<String, String>,
                         val chat: ChatIdentity)

    // Read both files once. Never retain the provider document (which includes the API key).
    fun studioSnapshot(): StudioSnapshot {
        check(!needsRecovery) { "请先恢复上次设置" }
        val saved = summary()
        val document = safeRead(configuration)
        val endpoint = saved?.optString("endpoint").orEmpty()
        val headers = if (endpoint.isBlank()) emptyMap() else headersFor(endpoint, endpoint, document)
        return StudioSnapshot(saved, pending, headers, chatIdentity(document))
    }

    fun chatIdentity() = chatIdentity(safeRead(configuration))
    private fun chatIdentity(document: JSONObject?) = ChatIdentity(
        document?.optJSONObject("dashboard")?.optString("username").orEmpty(),
        document?.let(::modelRevision).orEmpty(),
    )
    fun modelRevision(): String = safeRead(configuration)?.let(::modelRevision).orEmpty()
    private fun modelRevision(doc: JSONObject): String {
        val selected = doc.optJSONObject("agent_runner")?.optJSONObject("config")?.optJSONObject("model")?.optString("provider_id").orEmpty()
        fun entry(key: String, id: String): JSONObject? {
            val items = doc.optJSONArray(key) ?: return null
            return (0 until items.length()).mapNotNull(items::optJSONObject).firstOrNull { it.optString("id") == id }
        }
        val model = entry("provider", selected) ?: return ""
        val source = entry("provider_sources", model.optString("provider_source_id"))
        val fields = JSONArray().put(selected).put(model.optString("model")).put(model.optString("provider_source_id"))
        for (item in listOf(source, model)) {
            for (key in listOf("enable", "api_base", "key", "custom_headers", "modalities")) fields.put(item?.opt(key))
        }
        return digest(fields.toString())
    }
    private fun digest(text: String) = MessageDigest.getInstance("SHA-256").digest(text.toByteArray())
        .joinToString("") { "%02x".format(it.toInt() and 255) }

    fun changedFields(input: BigFishInput): List<String> {
        val saved = summary() ?: return buildList {
            if (input.owner.isNotBlank()) add("主人 QQ")
            add("云端模型")
            if (input.owner.isNotBlank()) add("回复规则")
            if (input.options.vision) add("开启云端识图")
        }
        require(input.owner.isNotEmpty() || saved.optString("owner").isEmpty()) { "不能通过清空主人 QQ 解除原绑定" }
        return buildList {
            if (saved.optString("owner") != input.owner) add("主人 QQ")
            if (saved.optString("endpoint") != input.endpoint) add("API 地址")
            if (saved.optString("model") != input.model) add("模型")
            if (savedKeyFor(input.endpoint) != input.key) add("API 密钥")
            if (savedHeadersFor(input.endpoint) != input.customHeaders) add("自定义请求头")
            val oldOwner = saved.optString("owner")
            if (BigFishInput.parseIds(saved.optString("friends")).toSet() - oldOwner != input.friends.toSet() - input.owner) add("好友名单")
            if (BigFishInput.parseIds(saved.optString("groups")).toSet() != input.groups.toSet()) add("群名单")
            val previous = BigFishConfig.readOptions(saved.optJSONObject("options"))
            if (previous.vision != input.options.vision) add(if (input.options.vision) "开启云端识图" else "关闭云端识图")
            if (previous.copy(vision = input.options.vision) != input.options) add("唤醒与回复设置")
        }
    }
    fun savedKey(): String {
        val providers = safeRead(configuration)?.optJSONArray("provider_sources") ?: return ""
        for (i in 0 until providers.length()) {
            val provider = providers.optJSONObject(i) ?: continue
            if (provider.optString("id") == BigFishConfig.SOURCE) return provider.optJSONArray("key")?.optString(0).orEmpty()
        }
        return ""
    }
    fun savedKeyFor(endpoint: String): String {
        val saved = summary()?.optString("endpoint") ?: return ""
        val target = BigFishInput.normalizeEndpoint(endpoint)
        if (target != BigFishInput.normalizeEndpoint(saved)) return ""
        val providers = safeRead(configuration)?.optJSONArray("provider_sources") ?: return ""
        for (i in 0 until providers.length()) {
            val provider = providers.optJSONObject(i) ?: continue
            if (provider.optString("id") == BigFishConfig.SOURCE) {
                val actual = runCatching { BigFishInput.normalizeEndpoint(provider.optString("api_base")) }.getOrNull()
                return if (actual == target) provider.optJSONArray("key")?.optString(0).orEmpty() else ""
            }
        }
        return ""
    }
    fun savedHeadersFor(endpoint: String): Map<String, String> {
        val saved = summary()?.optString("endpoint") ?: return emptyMap()
        return headersFor(endpoint, saved, safeRead(configuration))
    }

    private fun headersFor(endpoint: String, saved: String, document: JSONObject?): Map<String, String> {
        val target = runCatching { BigFishInput.normalizeEndpoint(endpoint) }.getOrNull() ?: return emptyMap()
        if (target != runCatching { BigFishInput.normalizeEndpoint(saved) }.getOrNull()) return emptyMap()
        val providers = document?.optJSONArray("provider_sources") ?: return emptyMap()
        for (i in 0 until providers.length()) {
            val provider = providers.optJSONObject(i) ?: continue
            if (provider.optString("id") == BigFishConfig.SOURCE) {
                val actual = runCatching { BigFishInput.normalizeEndpoint(provider.optString("api_base")) }.getOrNull()
                return if (actual == target) readHeadersJson(provider.optJSONObject("custom_headers")) else emptyMap()
            }
        }
        return emptyMap()
    }
    fun request(input: BigFishInput, verifiedAt: Long, preferencesOnly: Boolean = false, deferred: Boolean = false,
                expectedRevision: String = revision(preferencesOnly)): String {
        check(!needsRecovery) { "上次配置需要先恢复，请点击重试" }
        require(!pending) { "请先应用或丢弃待生效设置" }
        check(expectedRevision == revision(preferencesOnly)) { "配置已变化，请重新预览" }
        require(input.owner.isNotBlank() || summary()?.optString("owner").isNullOrBlank()) { "不能通过清空主人 QQ 解除原绑定" }
        require(!preferencesOnly || input.owner.isNotBlank()) { "请先在云端模型中绑定主人 QQ" }
        val id = java.util.UUID.randomUUID().toString()
        val headersJson = JSONObject().apply { input.customHeaders.forEach { (k, v) -> put(k, v) } }
        write(request, JSONObject().put("schema", 1).put("owner", input.owner).put("endpoint", input.endpoint)
            .put("model", input.model).put("key", input.key).put("custom_headers", headersJson)
            .put("friends", input.friends.joinToString(","))
            .put("groups", input.groups.joinToString(",")).put("options", BigFishConfig.optionsJson(input.options))
            .put("baseRevision", expectedRevision).put("verifiedAt", verifiedAt).put("requestId", id).put("preferencesOnly", preferencesOnly).put("deferred", deferred))
        return id
    }
    fun configurationUpdate(): JSONObject {
        check(!needsRecovery) { "上次配置尚未恢复" }
        val values = requireNotNull(safeRead(request)) { "请先填写模型信息" }
        if (values.has("baseRevision")) check(values.getString("baseRevision") == revision(values.optBoolean("preferencesOnly"))) {
            "待应用设置与当前配置冲突，请丢弃后重新预览"
        }
        val input = BigFishInput(values.getString("owner"), values.getString("endpoint"), values.getString("model"),
            values.getString("key"), values.optString("friends"), values.optString("groups"),
            BigFishConfig.readOptions(values.optJSONObject("options")),
            readHeadersJson(values.optJSONObject("custom_headers")))
        val current = requireNotNull(safeRead(configuration)) { "运行环境尚未准备好" }
        val existingToken = QqPlatform.bridge(current)?.token.orEmpty()
        val token = existingToken.takeIf { it.matches(Regex("[a-f0-9]{64}")) } ?: ByteArray(32).also(SecureRandom()::nextBytes)
            .joinToString("") { "%02x".format(it.toInt() and 255) }
        return BigFishConfig.astrbot(current, input, token,
            preferencesOnly = values.optBoolean("preferencesOnly"), firstSetup = summary() == null)
    }
    fun bridgeChanged(updated: JSONObject): Boolean = QqPlatform.bridge(updated) != safeRead(configuration)?.let(QqPlatform::bridge)
    fun prepare(updated: JSONObject, wanted: Set<ServiceId>) {
        check(!needsRecovery) { "上次配置尚未恢复" }
        val previous = JSONArray()
        listOf(configuration, summary).forEach { file -> previous.put(JSONObject().put("path", relative(file))
            .put("existed", DurableFiles.exists(file)).put("value", safeRead(file) ?: JSONObject.NULL)) }
        write(journal, JSONObject().put("schema", 1).put("files", previous).put("wanted", JSONArray(wanted.map { it.name })))
        write(configuration, updated)
    }
    fun commit() {
        val values = requireNotNull(safeRead(request))
        // No key or bridge token is copied into the presentation record.
        val result = JSONObject(values.toString()).apply {
            remove("baseRevision")
            remove("key")
            remove("custom_headers")
            remove("preferencesOnly")
            remove("deferred")
            put("configuredAt", System.currentTimeMillis())
        }
        write(summary, result)
        DurableFiles.removeRecord(journal)
        DurableFiles.removeRecord(request)
    }
    fun recover(): Set<ServiceId> {
        val record = safeRead(journal) ?: return emptySet()
        check(record.getInt("schema") == 1)
        val files = record.getJSONArray("files")
        for (i in 0 until files.length()) {
            val item = files.getJSONObject(i)
            val file = resolve(item.getString("path"))
            if (item.getBoolean("existed")) write(file, item.getJSONObject("value"))
            else if (DurableFiles.exists(file)) DurableFiles.removeRecord(file)
        }
        DurableFiles.removeRecord(journal)
        val wanted = record.optJSONArray("wanted") ?: JSONArray()
        return (0 until wanted.length()).mapNotNull { i -> ServiceId.fromStored(wanted.optString(i)) }.toSet()
    }
    fun cleanCommittedRequest() {
        if (needsRecovery || !pending) return
        val completed = summary()?.optString("requestId").orEmpty()
        if (completed.isNotEmpty() && completed == safeRead(request)?.optString("requestId")) DurableFiles.removeRecord(request)
    }
    private fun relative(file: File): String {
        check(file.canonicalFile.toPath().startsWith(root.canonicalFile.toPath()))
        check(!java.nio.file.Files.isSymbolicLink(file.toPath()))
        return file.relativeTo(root).invariantSeparatorsPath
    }
    private fun resolve(path: String): File = File(root, path).also { file ->
        check(relative(file) == path && path in setOf("astrbot/data/cmd_config.json", "napcat/config/onebot11.json", "manager/bigfish-setup.json") ||
            relative(file) == path && path.matches(Regex("napcat/config/onebot11_[0-9]{5,20}\\.json")))
    }
    private fun safeRead(file: File): JSONObject? {
        if (!DurableFiles.exists(file)) return null
        check(!java.nio.file.Files.isSymbolicLink(file.toPath()) && file.length() <= 8 * 1024 * 1024) { "配置文件不符合预期，原文件已保留" }
        return try { DurableFiles.read(file) } catch (_: Exception) { error("无法读取配置，原文件已保留，请打开高级管理检查") }
    }
    private fun readHeadersJson(raw: JSONObject?): Map<String, String> {
        if (raw == null) return emptyMap()
        val entries = LinkedHashMap<String, String>()
        val keys = raw.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            val value = raw.opt(key) as? String ?: continue
            entries[key] = value
        }
        return runCatching { BigFishInput.normalizeHeaders(entries) }.getOrDefault(emptyMap())
    }
    private fun write(file: File, value: JSONObject) {
        DurableFiles.write(file, value)
        Os.chmod(file.path, 384)
    }
}
