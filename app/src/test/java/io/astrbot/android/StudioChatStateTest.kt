package io.astrbot.android

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class StudioChatStateTest {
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
