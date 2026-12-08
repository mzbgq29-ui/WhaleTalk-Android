#!/usr/bin/env python3
"""Offline regression tests for WhaleTalk's AstrBot / aiocqhttp runtime patches."""
import asyncio
import importlib.metadata
import importlib.util
import json
import sys
import types
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PATCH_MODULE_PATH = ROOT / "app/src/main/assets/runtime/whaletalk_runtime_patches.py"

spec = importlib.util.spec_from_file_location("whaletalk_runtime_patches", PATCH_MODULE_PATH)
assert spec and spec.loader
patches = importlib.util.module_from_spec(spec)
sys.modules["whaletalk_runtime_patches"] = patches
spec.loader.exec_module(patches)


def test_segmented_reply_preserves_paired_punctuation():
    cases = [
        (
            "（轻轻叹了口气。）没关系的，别太担心了。",
            ["（轻轻叹了口气。）", "没关系的，别太担心了。"],
        ),
        (
            "他笑着说：“别担心！”然后挥了挥手。",
            ["他笑着说：“别担心！”", "然后挥了挥手。"],
        ),
        (
            "「你好呀。」她小声说，「今天天气真好！」",
            ["「你好呀。」", "她小声说，「今天天气真好！」"],
        ),
        (
            "（他心里想着：嗯……算了。）好的！",
            ["（他心里想着：嗯……算了。）", "好的！"],
        ),
        (
            "“喂……你还好吗？”她担心地问。",
            ["“喂……你还好吗？”", "她担心地问。"],
        ),
        (
            "*抬头看了你一眼。* 你回来啦？",
            ["*抬头看了你一眼。*", "你回来啦？"],
        ),
        (
            "真的吗！？（瞪大眼睛。）",
            ["真的吗！？", "（瞪大眼睛。）"],
        ),
        (
            "嗯...好吧，那明天见！",
            ["嗯...", "好吧，那明天见！"],
        ),
        (
            "请看 https://github.com/a?x=1&y=2 吧！版本是 v1.9.7 哦~",
            ["请看 https://github.com/a?x=1&y=2 吧！", "版本是 v1.9.7 哦~"],
        ),
        (
            "你好呀！\n我是鲸语。\n很高兴认识你",
            ["你好呀！", "我是鲸语。", "很高兴认识你"],
        ),
        (
            "（笑）没问题！“那我们走吧。”",
            ["（笑）没问题！", "“那我们走吧。”"],
        ),
        (
            "“你好？”“嗯！”",
            ["“你好？”", "“嗯！”"],
        ),
        (
            "（未闭合括号。没事啦！",
            ["（未闭合括号。", "没事啦！"],
        ),
        (
            "好的。！？",
            ["好的。！？"],
        ),
        (
            "```python\nprint('hi!')\n```\n执行完成！",
            ["```python\nprint('hi!')\n```", "执行完成！"],
        ),
        (
            "“他说：‘你好呀！’说完就走了。”真的吗？",
            ["“他说：‘你好呀！’说完就走了。”", "真的吗？"],
        ),
        (
            "（笑“你好）！”好的。",
            ["（笑“你好）！”", "好的。"],
        ),
        (
            "这是 **重点！** 记住哦。",
            ["这是 **重点！**", "记住哦。"],
        ),
        (
            "**注意**：请看这里！",
            ["**注意**：请看这里！"],
        ),
    ]
    for raw, expected in cases:
        actual = patches.split_segmented_reply_text(raw)
        assert actual == expected, f"Mismatch for {raw!r}:\n  got:      {actual!r}\n  expected: {expected!r}"
        # Never emit a segment that starts with a closing quote/bracket or consists only of punctuation.
        for seg in actual:
            assert seg[0] not in "”’」』）)】]》〉", f"Leading closing punct in {seg!r} from {raw!r}"
            assert not patches._PURE_PUNCT_RE.match(seg), f"Pure punct segment {seg!r} from {raw!r}"


def test_should_respect_custom_regex_and_words_mode():
    assert patches._should_use_smart_segmentation("regex", ".*?[。？！~…]+|.+$") is True
    assert patches._should_use_smart_segmentation("regex", "") is True
    assert patches._should_use_smart_segmentation("regex", r"[^|]+") is False
    assert patches._should_use_smart_segmentation("words", ".*?[。？！~…]+|.+$") is False


def test_aiocqhttp_ws_api_cleanup_race_guard():
    # Simulate exact aiocqhttp 1.4.4 CQHttp._add_wsr_api_client / _remove_wsr_api_client race.
    class FakeWebSocketProxy:
        def __init__(self):
            self.current = None
            self.headers = {}

        def _get_current_object(self):
            return self.current

    ws_proxy = FakeWebSocketProxy()

    class FakeCQHttp:
        def __init__(self):
            self._wsr_api_clients = {}
            self._wsr_event_clients = set()

        def _add_wsr_api_client(self):
            ws = ws_proxy._get_current_object()
            self._wsr_api_clients[ws_proxy.headers["X-Self-ID"]] = ws

        def _remove_wsr_api_client(self):
            self_id = ws_proxy.headers["X-Self-ID"]
            if self_id in self._wsr_api_clients:
                del self._wsr_api_clients[self_id]

    fake_mod = types.ModuleType("aiocqhttp")
    fake_mod.CQHttp = FakeCQHttp
    fake_mod.websocket = ws_proxy
    old_mod = sys.modules.get("aiocqhttp")
    old_version = importlib.metadata.version

    try:
        sys.modules["aiocqhttp"] = fake_mod
        importlib.metadata.version = lambda name: "1.4.4" if name == "aiocqhttp" else old_version(name)

        # First prove the unpatched race wipes the new socket:
        bot_unpatched = FakeCQHttp()
        sock_a = object()
        sock_b = object()
        ws_proxy.current, ws_proxy.headers = sock_a, {"X-Self-ID": "10001"}
        bot_unpatched._add_wsr_api_client()
        ws_proxy.current, ws_proxy.headers = sock_b, {"X-Self-ID": "10001"}
        bot_unpatched._add_wsr_api_client()
        ws_proxy.current, ws_proxy.headers = sock_a, {"X-Self-ID": "10001"}
        bot_unpatched._remove_wsr_api_client()
        assert "10001" not in bot_unpatched._wsr_api_clients

        # Install guard and verify stale socket A cannot delete live socket B:
        assert patches.install_aiocqhttp_ws_guard() == "installed"
        assert patches.install_aiocqhttp_ws_guard() == "installed"  # idempotent

        bot = FakeCQHttp()
        ws_proxy.current, ws_proxy.headers = sock_a, {"X-Self-ID": "10001"}
        bot._add_wsr_api_client()
        ws_proxy.current, ws_proxy.headers = sock_b, {"X-Self-ID": "10001"}
        bot._add_wsr_api_client()
        ws_proxy.current, ws_proxy.headers = sock_a, {"X-Self-ID": "10001"}
        bot._remove_wsr_api_client()
        assert bot._wsr_api_clients.get("10001") is sock_b, "Stale socket A must not remove socket B"

        # When active socket B closes, it IS cleanly removed:
        ws_proxy.current, ws_proxy.headers = sock_b, {"X-Self-ID": "10001"}
        bot._remove_wsr_api_client()
        assert "10001" not in bot._wsr_api_clients
    finally:
        importlib.metadata.version = old_version
        if old_mod is None:
            sys.modules.pop("aiocqhttp", None)
        else:
            sys.modules["aiocqhttp"] = old_mod


def test_group_identity_and_group_chat_plus_sender_preservation():
    # 1. Verify extraction from AstrBot <system_reminder> blocks
    content_blocks = [
        {"type": "text", "text": "今天吃什么"},
        {"type": "text", "text": "<system_reminder>User ID: 100001, Nickname: 小林\nCurrent datetime: 2026-12-08</system_reminder>"},
    ]
    assert patches.extract_sender_from_content(content_blocks) == ("100001", "小林")

    # 2. Verify group_chat_plus official save + concurrent refresh preserves distinct senders
    class FakeEvent:
        def __init__(self, uid, nick, gid="200001"):
            self._uid = uid
            self._nick = nick
            self.unified_msg_origin = f"qq:GroupMessage:{gid}"
            self.message_obj = types.SimpleNamespace(
                group_id=gid,
                sender=types.SimpleNamespace(user_id=uid, nickname=nick),
                raw_message={"sender": {"user_id": uid, "card": nick, "nickname": nick}},
            )

        def get_sender_id(self):
            return self._uid

        def get_sender_name(self):
            return self._nick

    class FakeConversation:
        """Models AstrBot 4.29.3 Conversation (JSON-serialized `history: str`)."""
        def __init__(self, history):
            self.history = json.dumps(history, ensure_ascii=False)

    class FakeConversationManager:
        def __init__(self):
            self.saved_history = []

        async def get_conversation(self, *args, **kwargs):
            return FakeConversation(self.saved_history)

        async def update_conversation(self, umo, cid, history=None, **kwargs):
            self.saved_history = list(history or [])

    class FakeContextManager:
        @staticmethod
        async def save_to_official_conversation_with_cache(event, cached_messages, user_message, bot_message, context, save_kind="normal"):
            history = []
            for item in cached_messages:
                history.append({"role": "user", "content": item["content"]})
            history.append({"role": "user", "content": user_message})
            history.append({"role": "assistant", "content": bot_message})
            await context.conversation_manager.update_conversation(event.unified_msg_origin, "cid-1", history=history)
            return True

    class FakePluginMain:
        def __init__(self, context):
            self.context = context

        async def _refresh_history_after_wait(self, event, chat_id, current_history, max_context):
            conv = await self.context.conversation_manager.get_conversation(event.unified_msg_origin, "cid-1")
            return json.loads(conv.history)

    fake_gcp_mod = types.ModuleType("astrbot_plugin_group_chat_plus.utils.context_manager")
    fake_gcp_mod.ContextManager = FakeContextManager
    fake_gcp_main = types.ModuleType("astrbot_plugin_group_chat_plus.main")
    fake_gcp_main.GroupChatPlus = FakePluginMain

    patches._patch_group_chat_plus_module(fake_gcp_mod)
    patches._patch_group_chat_plus_module(fake_gcp_main)

    async def run_scenario():
        cm = FakeConversationManager()
        ctx = types.SimpleNamespace(conversation_manager=cm)
        ev_red = FakeEvent("100002", "小红")
        cached = [
            {"role": "user", "content": "我喜欢蓝莓", "sender_id": "100001", "sender_name": "小蓝"},
        ]
        await FakeContextManager.save_to_official_conversation_with_cache(
            ev_red, cached, "那我喜欢草莓", "记住啦，小蓝喜欢蓝莓，小红喜欢草莓！", ctx
        )
        assert cm.saved_history[0]["sender"] == {"user_id": "100001", "nickname": "小蓝"}
        assert cm.saved_history[1]["sender"] == {"user_id": "100002", "nickname": "小红"}
        assert "sender" not in cm.saved_history[2]

        # Now simulate official AstrBot history without top-level sender dict, refreshed by group_chat_plus:
        cm.saved_history = [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "早上好"},
                    {"type": "text", "text": "<system_reminder>User ID: 100003, Nickname: 阿明</system_reminder>"},
                ],
            },
            {"role": "assistant", "content": "阿明早安！"},
        ]
        plugin = FakePluginMain(ctx)
        refreshed = await plugin._refresh_history_after_wait(ev_red, "200001", [], 20)
        assert refreshed[0]["sender"] == {"user_id": "100003", "nickname": "阿明"}

        # ConversationV2-style `.content` list fallback also backfills senders cleanly:
        v2_conv = types.SimpleNamespace(
            content=[
                {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": "晚上好"},
                        {"type": "text", "text": "<system_reminder>User ID: 100004, Nickname: 小周</system_reminder>"},
                    ],
                }
            ]
        )
        patches._backfill_conversation_senders(v2_conv)
        assert v2_conv.content[0]["sender"] == {"user_id": "100004", "nickname": "小周"}

        # Empty user_message save (e.g. poke) must NOT stamp current event sender onto unrelated legacy history:
        legacy_history = [{"role": "user", "content": "很久以前陌生人说的话"}]
        patches._enrich_history_list_with_senders(legacy_history, ev_red, [], user_message="")
        assert "sender" not in legacy_history[0]

    asyncio.run(run_scenario())


def main():
    tests = [
        test_segmented_reply_preserves_paired_punctuation,
        test_should_respect_custom_regex_and_words_mode,
        test_aiocqhttp_ws_api_cleanup_race_guard,
        test_group_identity_and_group_chat_plus_sender_preservation,
    ]
    for test in tests:
        test()
        print(f"PASS: {test.__name__}")
    print(f"All {len(tests)} runtime patch checks passed.")


if __name__ == "__main__":
    main()
