// SPDX-License-Identifier: MIT
package io.astrbot.android

import org.json.JSONArray
import org.json.JSONObject

/** The authenticated server owns all history. The client only persists an opaque session id. */
internal object StudioChatState {
    fun owns(info: JSONObject, id: String, user: String) = id.isNotBlank() && user.isNotBlank() &&
        info.optString("session_id") == id && info.optString("creator") == user &&
        info.optString("platform_id") == "webchat" && (info.opt("is_group") == false || info.opt("is_group") == 0)

    fun history(value: JSONObject, id: String, user: String): List<StudioMessage> {
        require(owns(value.getJSONObject("session"), id, user)) { "无法确认会话归属，请重新选择" }
        val rows = value.getJSONArray("history")
        return buildList {
            for (i in 0 until rows.length()) {
                val content = rows.optJSONObject(i)?.optJSONObject("content") ?: continue
                val role = content.optString("type")
                if (role !in setOf("user", "bot")) continue
                val parts = content.optJSONArray("message") ?: continue
                val text = buildString {
                    for (j in 0 until parts.length()) {
                        val part = parts.optJSONObject(j) ?: continue
                        if (part.optString("type") in setOf("plain", "text")) append(part.optString("text"))
                    }
                }
                if (text.isNotBlank()) add(StudioMessage(role == "user", text))
            }
        }
    }

    fun recent(items: JSONArray, user: String): List<Pair<String, String>> = buildList {
        for (i in 0 until items.length()) {
            val item = items.optJSONObject(i) ?: continue
            val id = item.optString("session_id")
            if (!owns(item, id, user)) continue
            val name = (item.opt("display_name") as? String).orEmpty().replace(Regex("\\s+"), " ").trim().take(36)
            add(id to (name.ifBlank { "未命名对话" } + " · " + item.optString("updated_at").take(16).replace('T', ' ')))
        }
    }
}

internal class StudioChatTurn(private val session: String) {
    var ended = false
        private set
    private var model = false
    var text = ""
        private set
    val verified get() = ended && model && text.isNotBlank()
    fun receive(event: JSONObject) {
        val type = event.optString("type")
        if (type == "error") error(event.optString("data", "对话未完成"))
        if (ended) return
        when (type) {
            "session_id" -> check(event.optString("session_id") == session) { "会话发生变化，已停止接收" }
            "end" -> { ended = true; model = event.optBoolean("modelReply") }
            "plain" -> if (event.optString("chain_type") !in setOf("reasoning", "think", "tool_call", "tool_call_result", "agent_stats")) {
                val chunk = event.opt("data") as? String ?: return
                if (chunk.isNotEmpty()) text = if (event.optBoolean("streaming")) text + chunk else chunk
            }
        }
    }
}

/** Unsent text stays in the current account's memory. The empty id is the new chat. */
internal class SessionDrafts {
    private val saved = mutableMapOf<String, String>()

    fun switch(from: String, to: String, draft: String): String {
        if (from == to) return draft
        if (draft.isNotBlank()) saved[from] = draft else saved.remove(from)
        return saved.remove(to).orEmpty()
    }

    fun clear() = saved.clear()
}
