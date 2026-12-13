// SPDX-License-Identifier: MIT
package io.astrbot.android.runtime

import io.astrbot.android.core.BigFishInput
import io.astrbot.android.core.BigFishOptions
import io.astrbot.android.core.BigFishResourceMode
import io.astrbot.android.core.BigFishModelPresets
import io.astrbot.android.core.ReplyRulePreview
import org.json.JSONArray
import org.json.JSONObject

/** AstrBot 4.29.3 public configuration contract; preserves unrelated providers and settings. */
internal object BigFishConfig {
    const val SOURCE = "bigfish-source"
    const val MODEL = "bigfish-chat"
    // The model and rules forms share a draft. Only the model form can opt in to sending images.
    fun optionsForSave(saved: BigFishOptions, draft: BigFishOptions, wakeWord: String, preferencesOnly: Boolean) =
        if (preferencesOnly) draft.copy(wakeWord = wakeWord.trim(), vision = saved.vision)
        else saved.copy(vision = draft.vision)

    fun owner(document: JSONObject): String = document.optJSONArray("admins_id")?.optString(0)
        ?.takeIf { it.matches(Regex("[1-9][0-9]{4,19}")) }.orEmpty()

    fun astrbot(original: JSONObject, input: BigFishInput, token: String,
                preferencesOnly: Boolean = false, firstSetup: Boolean = true): JSONObject {
        require(token.matches(Regex("[a-f0-9]{64}")))
        val document = JSONObject(original.toString())
        val oldOwner = owner(original)
        require(oldOwner.isEmpty() || input.owner.isNotEmpty()) { "不能通过清空主人 QQ 解除原绑定" }
        val bind = input.owner.isNotEmpty() && oldOwner != input.owner
        if (!document.has("config_version")) document.put("config_version", 5)
        if (!preferencesOnly) {
            val source = find(document, "provider_sources", SOURCE) ?: JSONObject().put("id", SOURCE).put("provider", "openai")
                .put("type", "openai_chat_completion").put("provider_type", "chat_completion").put("enable", true)
                .put("timeout", 90).put("proxy", "").put("custom_headers", JSONObject())
                .also { upsert(document, "provider_sources", SOURCE, it) }
            source.put("provider", "openai").put("type", "openai_chat_completion")
                .put("provider_type", "chat_completion").put("enable", true)
            if (source.optJSONArray("key")?.optString(0) != input.key) source.put("key", JSONArray().put(input.key))
            source.put("api_base", input.endpoint)
            val customHeaders = JSONObject()
            input.customHeaders.forEach { (name, value) -> customHeaders.put(name, value) }
            source.put("custom_headers", customHeaders)
            if (bind) {
                val admins = document.optJSONArray("admins_id") ?: JSONArray()
                val retained = (0 until admins.length()).map(admins::get)
                    .filterNot { it.toString() == oldOwner || it.toString() == input.owner }
                document.put("admins_id", JSONArray(listOf(input.owner) + retained))
            }
        }
        val provider = find(document, "provider", MODEL) ?: JSONObject().put("id", MODEL).put("provider_source_id", SOURCE)
            .put("type", "openai_chat_completion").put("provider_type", "chat_completion").put("enable", true)
            .put("model", input.model).also { upsert(document, "provider", MODEL, it) }
        if (!preferencesOnly) {
            listOf("api_base", "key", "custom_headers").forEach(provider::remove)
            provider.put("provider_source_id", SOURCE).put("type", "openai_chat_completion")
                .put("provider_type", "chat_completion").put("enable", true).put("model", input.model)
        }
        val extra = provider.optJSONObject("custom_extra_body") ?: JSONObject().also { provider.put("custom_extra_body", it) }
        val options = input.options
        val modern = BigFishModelPresets.completionTokenLimit(provider.optString("model", input.model))
        extra.remove(if (modern) "max_tokens" else "max_completion_tokens")
        extra.put(if (modern) "max_completion_tokens" else "max_tokens", options.mode.replyTokens)
        if (!preferencesOnly) {
            if (java.net.URI(input.endpoint).host in setOf("dashscope.aliyuncs.com", "dashscope-intl.aliyuncs.com", "dashscope-us.aliyuncs.com")) {
                extra.put("enable_thinking", false)
            } else if (extra.opt("enable_thinking") == false) {
                extra.remove("enable_thinking")
            }
        }
        if (!preferencesOnly) {
            provider.put("modalities", JSONArray().put("text").also { if (options.vision) it.put("image") })
        }
        val bridge = QqPlatform.configuration(document)
        if (input.owner.isNotEmpty() && bridge == null && (firstSetup || bind)) {
            require(find(document, "platform", QqPlatform.CURRENT) == null) { "QQ 平台标识已被其他类型占用" }
            upsert(document, "platform", QqPlatform.CURRENT, JSONObject().put("id", QqPlatform.CURRENT).put("type", "aiocqhttp").put("enable", true)
                .put("ws_reverse_host", "127.0.0.1").put("ws_reverse_port", 6199).put("ws_reverse_token", token))
        } else if (input.owner.isNotEmpty() && bridge != null && firstSetup) {
            if (!bridge.has("enable")) bridge.put("enable", true)
            if (!bridge.has("ws_reverse_host")) bridge.put("ws_reverse_host", "127.0.0.1")
            if (!bridge.has("ws_reverse_port")) bridge.put("ws_reverse_port", 6199)
            if (bridge.optString("ws_reverse_token").isBlank() || bridge.isNull("ws_reverse_token")) bridge.put("ws_reverse_token", token)
        }
        // Saving the model must not reset live rules, independent profiles or manual adapters.
        val updateRules = preferencesOnly || firstSetup || (bind && oldOwner.isEmpty())
        if (updateRules) document.put("wake_prefix", JSONArray(ReplyRulePreview.wakePrefixes(options)))
        val settings = document.optJSONObject("platform_settings") ?: JSONObject().also { document.put("platform_settings", it) }
        val prefix = "${QqPlatform.id(original)}:FriendMessage:"
        val previous = settings.optJSONArray("id_whitelist") ?: JSONArray()
        val retained = (0 until previous.length()).map(previous::get).filterNot {
            val id = it.toString()
            (bind && id == prefix + oldOwner) || (preferencesOnly &&
                (id.startsWith(prefix) || id.matches(Regex("[1-9][0-9]{4,19}"))))
        }
        if (input.owner.isNotEmpty() && (updateRules || bind)) {
            val allowed = input.friends.filterNot { bind && it == oldOwner }.map { prefix + it } + input.groups
            settings.put("enable_id_white_list", true).put("id_whitelist", JSONArray((allowed + retained).distinct()))
        }
        if (updateRules && input.owner.isNotEmpty()) settings
            .put("wl_ignore_admin_on_friend", true).put("wl_ignore_admin_on_group", false)
            .put("ignore_bot_self_message", true).put("friend_message_needs_wake_prefix", options.friendNeedsWake)
            .put("ignore_at_all", true).put("reply_with_quote", options.replyWithQuote).put("reply_with_mention", options.replyWithMention)
            .put("rate_limit", JSONObject().put("time", 60).put("count", options.mode.repliesPerMinute).put("strategy", "discard"))
        val providers = document.optJSONObject("provider_settings") ?: JSONObject().also { document.put("provider_settings", it) }
        if (!preferencesOnly) providers.put("enable", true)
        if (!providers.has("identifier")) providers.put("identifier", true)
        if (!providers.has("group_name_display")) providers.put("group_name_display", true)
        if (!preferencesOnly) {
            providers.put("max_quoted_fallback_images", if (options.vision) 2 else 0)
            providers.put("image_compress_options", JSONObject().put("max_size", 1024))
        }
        // This mobile edition intentionally has no audio pipeline.
        listOf("provider_stt_settings", "provider_tts_settings").forEach { field ->
            val audio = document.optJSONObject(field) ?: JSONObject().also { document.put(field, it) }
            audio.put("enable", false)
        }
        if (!providers.has("computer_use_runtime")) providers.put("computer_use_runtime", "none")
        val runner = document.optJSONObject("agent_runner") ?: JSONObject().also { document.put("agent_runner", it) }
        if (!preferencesOnly) runner.put("runner_type", "local")
        val config = runner.optJSONObject("config") ?: JSONObject().also { runner.put("config", it) }
        val model = config.optJSONObject("model") ?: JSONObject().also { config.put("model", it) }
        if (!preferencesOnly || !model.has("provider_id")) {
            model.put("provider_id", MODEL).put("request_max_retries", 1).put("fallback_provider_ids", JSONArray())
        }
        if (!firstSetup && !preferencesOnly) return document
        val compression = config.optJSONObject("compression") ?: JSONObject().also { config.put("compression", it) }
        compression.put("max_turns", options.mode.turns).put("overflow_strategy", "truncate_by_turns").put("trim_turns", 2)
        val misc = config.optJSONObject("misc") ?: JSONObject().also { config.put("misc", it) }
        misc.put("max_steps", options.mode.toolSteps)
        return document
    }
    fun optionsJson(options: BigFishOptions) = JSONObject().put("mode", options.mode.name).put("wakeWord", options.wakeWord)
        .put("friendNeedsWake", options.friendNeedsWake).put("groupMentionOnly", options.groupMentionOnly)
        .put("replyWithQuote", options.replyWithQuote).put("replyWithMention", options.replyWithMention).put("vision", options.vision)
    fun readOptions(value: JSONObject?): BigFishOptions {
        if (value == null) return BigFishOptions()
        return BigFishOptions(BigFishResourceMode.valueOf(value.optString("mode", "BALANCED")), value.optString("wakeWord", "鲸语"),
            value.optBoolean("friendNeedsWake"), value.optBoolean("groupMentionOnly"), value.optBoolean("replyWithQuote"),
            value.optBoolean("replyWithMention"), value.optBoolean("vision"))
    }
    private fun upsert(document: JSONObject, field: String, id: String, replacement: JSONObject) {
        val current = document.optJSONArray(field) ?: JSONArray()
        val result = JSONArray()
        for (i in 0 until current.length()) if (current.getJSONObject(i).optString("id") != id) result.put(current.get(i))
        result.put(replacement); document.put(field, result)
    }
    private fun find(document: JSONObject, field: String, id: String): JSONObject? {
        val entries = document.optJSONArray(field) ?: return null
        return (0 until entries.length()).firstNotNullOfOrNull { index ->
            entries.optJSONObject(index)?.takeIf { it.optString("id") == id }
        }
    }
}
