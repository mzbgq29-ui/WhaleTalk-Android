package io.astrbot.android

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class StudioChatStateTest {
    @Test fun draftsFollowTheirSessionAndClearWithIdentity() {
        val drafts = SessionDrafts()
        assertEquals("", drafts.switch("a", "b", "only a"))
        assertEquals("only a", drafts.switch("b", "a", "only b"))
        assertEquals("", drafts.switch("a", "", ""))
        assertEquals("only b", drafts.switch("", "b", "new draft"))
        assertEquals("", drafts.switch("b", "a", "updated"))
        assertEquals("new draft", drafts.switch("a", "", ""))
        drafts.clear()
        assertEquals("", drafts.switch("", "b", ""))
    }

    @Test fun recentOnlyContainsOwnedLocalConversations() {
        val rows = org.json.JSONArray()
        for ((owner, platform) in listOf("me" to "webchat", "other" to "webchat", "me" to "qq")) {
            rows.put(JSONObject().put("creator", owner).put("platform_id", platform)
                .put("session_id", owner + platform).put("is_group", false))
        }
        assertEquals(listOf("mewebchat"), StudioChatState.recent(rows, "me").map { it.first })
    }

    @Test fun restoreOnlyMyPlainHistory() {
        val value = JSONObject("""{"session":{"session_id":"s","creator":"me","platform_id":"webchat","is_group":0},
            "history":[{"content":{"type":"user","message":[{"type":"plain","text":"hello"}]}},
            {"content":{"type":"bot","message":[{"type":"think","text":"private"},{"type":"plain","text":"ok"}]}}]}""")
        assertEquals(listOf(StudioMessage(true,"hello"),StudioMessage(false,"ok")),StudioChatState.history(value,"s","me"))
        assertThrows(IllegalArgumentException::class.java) { StudioChatState.history(value,"s","other") }
        assertThrows(IllegalArgumentException::class.java) { StudioChatState.history(value,"different","me") }
    }
    @Test fun transportCloseIsNotConfirmation() {
        val turn = StudioChatTurn("s")
        for (kind in listOf("reasoning", "think", "tool_call", "tool_call_result")) {
            turn.receive(JSONObject().put("type","plain").put("data","private").put("chain_type",kind))
        }
        assertEquals("", turn.text)
        turn.receive(JSONObject().put("type","plain").put("data","answer"))
        turn.receive(JSONObject().put("type","complete")); assertFalse(turn.verified)
        turn.receive(JSONObject().put("type","end").put("modelReply",true)); assertTrue(turn.verified)
        turn.receive(JSONObject().put("type","plain").put("data","late")); assertEquals("answer",turn.text)
        val command = StudioChatTurn("s")
        command.receive(JSONObject().put("type","plain").put("data","ok"))
        command.receive(JSONObject().put("type","end")); assertFalse(command.verified)
    }
}
