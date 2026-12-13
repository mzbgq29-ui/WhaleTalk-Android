"""Deterministic receipt, privacy, bookmark and diagnosis checks for both clients."""
import asyncio
import json
import shutil
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import AsyncMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "app/src/main/assets/runtime"))
import whaletalk_chat as chat


def event(mid=87, sender="12345", bot="22222", group="", platform="qq"):
    raw = {"message_type": "group" if group else "private", "post_type": "message",
           "message_id": mid, "user_id": sender, "self_id": bot}
    return NS(message_obj=NS(raw_message=raw), get_self_id=lambda: bot, get_sender_id=lambda: sender,
              get_platform_id=lambda: platform, get_session_id=lambda: group or sender, get_group_id=lambda: group,
              get_extra=lambda k: None, is_private_chat=lambda: not group, message_str="相同的文字",
              unified_msg_origin=f"{platform}:GroupMessage:{group}" if group else f"{platform}:FriendMessage:{sender}")


class LocalState(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.data = Path(directory.name) / "astrbot" / "data"
        self.log = chat.Journal(self.data)
        self.key = chat.event_key(event())
        self.scope = chat.role_scope(event(), "A")

    def mark(self, cmd, now=0, scope=None):
        return self.log.bookmark("umo", scope or self.scope, cmd, now)

    def test_replays_after_restart_and_eviction(self):
        self.assertTrue(self.log.claim(self.key, 1))
        self.log.record(self.key, "sent", 1, True)
        for i in range(100):
            self.assertFalse(chat.Journal(self.data).claim(self.key, i + 2))
        self.assertTrue(self.log.claim(self.key, chat.DAY + 1))
        with patch.object(chat, "MAX_RECEIPTS", 2):
            self.assertTrue(self.log.claim("other", chat.DAY + 2))
            with self.assertRaises(RuntimeError):
                self.log.claim("third", chat.DAY + 3)
            self.log.record("other", "sent", 1, True)
            self.assertTrue(self.log.claim("third", chat.DAY + 4))
            self.assertFalse(self.log.claim(self.key, 10 * chat.DAY))

    def test_event_identity(self):
        for changed in (event(88), event(bot="99999"), event(sender="99999"), event(platform="napcat"),
                        event(group="99999"), event(group="99998")):
            self.assertNotEqual(self.key, chat.event_key(changed))
        for mid in (0, None, "", "broken", "0"):
            key = chat.event_key(event(mid))
            self.assertIsNone(key)
            self.assertTrue(self.log.claim(key, 1) and self.log.claim(key, 1))

    async def test_partial_send_does_not_retry(self):
        self.log.claim(self.key, 30)
        turn = chat.Turn(self.log, event(), self.key)
        call = AsyncMock(side_effect=[{"message_id": 31}, TimeoutError(), {"message_id": 33}])
        await turn.send(call)
        with self.assertRaises(TimeoutError):
            await turn.send(call)
        await turn.send(call)
        turn.stage("sent")
        self.log.record(turn.key, turn.status, turn.sent, True)
        self.assertEqual(call.await_count, 2)
        self.assertFalse(chat.Journal(self.data).claim(self.key, 31))
        with self.log.db(transient=True) as db:
            self.assertEqual(db.execute("SELECT state,sent FROM receipts").fetchone(), ("unknown", 1))
        self.assertNotIn(event().message_str.encode(), self.log.receipts.read_bytes())

    def test_portable_scope_preserves_marks_without_transient_state(self):
        self.assertTrue(self.log.claim(self.key, 1))
        self.log.record(self.key, "unknown", 0, True)
        self.mark("记下 灯塔｜钥匙")
        self.assertTrue(self.log.owns_history("umo", "cid", "A"))
        self.assertIn("灯塔", self.mark("删除 1")[0])
        target = self.log.manager.parent / "restore" / "astrbot"
        shutil.copytree(self.data.parent, target)
        self.log = chat.Journal(target / "data")
        self.assertEqual(self.mark("查看 1"), ("灯塔｜钥匙", None))
        self.assertTrue(self.log.owns_history("umo", "cid", "A", claim=False))
        self.assertFalse(self.log.owns_history("umo", "cid", "B"))
        self.assertFalse(self.log.owns_history("umo", "legacy", "B", claim=False))
        self.assertIn("重新", self.mark("确认删除 1", 1)[0])
        self.assertTrue(self.log.claim(self.key, 2))
        self.assertNotIn("钥匙".encode(), self.log.receipts.read_bytes())

    async def test_unknown_receipts_halt_later_segments(self):
        for value in [None, {}, {"message_id": 0}, {"message_id": "0"}, {"message_id": "bad"}]:
            turn = chat.Turn(self.log, event(), None)
            send = AsyncMock(return_value=value)
            await turn.send(send)
            await turn.send(send)
            send.assert_awaited_once()
            self.assertEqual(turn.status, "unknown")

    def test_storage_and_confirmation(self):
        self.assertIsNone(chat.command_of("继续"))
        self.assertIsNone(chat.command_of("/鲸语言 删"))
        self.assertEqual(chat.command_of([{"type": "plain", "text": " /鲸语 记"},
                                          {"type": "plain", "text": "下 一"}]), "记下 一")
        self.assertIn("500", self.mark("记下 " + "多" * 501)[0])
        self.assertIn("已记下书签 1「灯塔」", self.mark("记下 灯塔｜钥匙")[0])
        self.assertIn("已记下", self.mark("记下 灯塔｜第二把")[0])
        self.mark("删除 1")
        self.log = chat.Journal(self.data)
        self.assertIn("重新", self.mark("确认删除 1", 5)[0])
        self.assertEqual(self.mark("查看 1"), ("灯塔｜钥匙", None))
        self.assertIn("钥匙", self.mark("接着 1")[1])
        self.assertIsNone(self.mark("接着 3")[1])
        for i in range(48):
            self.assertIn("已记下", self.mark("记下 " + "句" * 500)[0])
        self.assertIn("已有 50", self.mark("记下 不应写入")[0])
        self.assertIn("1. 灯塔", self.mark("书签 10")[0])
        self.assertNotIn("钥匙", self.mark("书签 10")[0])
        self.mark("删除 1", 10)
        self.assertIn("重新", self.mark("确认删除 1", 70)[0])
        self.mark("删除 1", 100)
        self.assertIn("已删除", self.mark("确认删除 1", 159.99)[0])
        self.assertIn("找不到", self.mark("查看 1")[0])
        self.assertIn("51", self.mark("记下 新")[0])
        self.mark("删除 2", 300)
        self.log.forget("umo")
        self.assertFalse(self.log.pending)
        self.assertIn("找不到", self.mark("查看 2")[0])

    def test_roles_and_origins_isolated(self):
        self.mark("记下 不应泄露")
        for ev, name in [(event(), "B"), (event(sender="54321"), "A"), (event(bot="33333"), "A"),
                         (event(group="45678"), "A"), (event(platform="webchat"), "A")]:
            self.assertIn("找不到", self.mark("查看 1", scope=chat.role_scope(ev, name))[0])
        self.assertTrue(self.log.owns_history("umo", "cid", "A"))
        self.assertFalse(self.log.owns_history("umo", "cid", "B"))
        self.assertTrue(self.log.owns_history("umo", "other", "B"))
        self.log.forget("umo")
        self.assertTrue(self.log.owns_history("umo", "cid", "B"))

    def test_unknown_schema_preserved(self):
        with self.log.db() as db:
            db.execute("PRAGMA user_version=2")
        with self.assertRaises(ValueError):
            chat.Journal(self.data).bookmark("umo", "id", "记下 一", 0)
        with closing(sqlite3.connect(self.log.file)) as db:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone()[0], 2)

    def test_origin_checks(self):
        config = {"admins_id": ["12345", "44444"], "platform": [{"id": "qq", "type": "aiocqhttp", "enable": True}]}
        self.assertFalse(chat.private_scope(event(), config, False, self.log))
        self.log.manager.mkdir()
        (self.log.manager / "bigfish-setup.json").write_text(json.dumps({"owner": "12345"}))
        self.assertTrue(chat.private_scope(event(), config, False, self.log))
        for other in (event(sender="44444"), event(group="55555"), event(bot="12345"), event(platform="other")):
            self.assertFalse(chat.private_scope(other, config, False, self.log))
        forwarded = event()
        forwarded.message_obj.raw_message["post_type"] = "notice"
        self.assertFalse(chat.private_scope(forwarded, config, False, self.log))
        config["admins_id"].reverse()
        self.assertFalse(chat.private_scope(event(sender="44444"), config, False, self.log))

    def test_memory_scopes(self):
        mem = NS(scope="group", group_id="A", platform="qq", owner_bot_id="B", visibility="group_public",
                 metadata={"persona_id": "Cat"})
        ctx = NS(scope="group", group_id="A", platform="aiocqhttp", bot_id="B", persona_id="Cat")
        self.assertTrue(chat.visible(mem, ctx))
        for key, value in [("bot_id", "C"), ("persona_id", "Dog"), ("group_id", "Z"), ("scope", "private")]:
            self.assertFalse(chat.visible(mem, NS(**{**vars(ctx), key: value})))
        mem.visibility = "private_pair"
        self.assertFalse(chat.visible(mem, ctx))

    def test_short_lived_explanations(self):
        diag = chat.Diagnostics()
        for sec in range(51):
            row = diag.begin(chat.digest("22222"), sec, True)
        self.assertEqual(len(diag.rows), 50)
        self.assertEqual(diag.rows[0]["time"], 1)
        turn = chat.Turn(self.log, event(), self.key, row)
        turn.stage(chat.classify_failure(Exception("429")))
        turn.stage("sent")
        self.assertIn("限流", diag.explain(row["identity"], 52))
        self.assertNotIn("22222", str(diag.rows))
        self.assertIn("未观察", diag.explain(row["identity"], 650))
        self.assertFalse(diag.rows)
        row = diag.begin("A", 800, False)
        self.assertIn("保障有限", diag.explain("A", 801))
        self.assertIn("未观察", diag.explain("B", 801))
        self.assertIn("未观察", diag.explain("A", 802))
        diag.begin("C", 803, True)
        diag.begin("D", 804, True)
        self.assertEqual(len(diag.rows), 1)
        self.assertIn("未观察", diag.explain("C", 805))
        self.assertEqual(chat.classify_failure(TimeoutError()), "interrupted")
        self.assertEqual(chat.classify_failure(type("EmptyModelOutputError", (Exception,), {})()), "empty")

    async def test_queues_isolated(self):
        q = asyncio.Queue(maxsize=3)
        await q.put((1, {"type": "end"}))
        run = NS(subscribers={q})
        chat.finish_stream(run)
        self.assertEqual((await q.get())[1]["type"], "end")
        self.assertIsNone(await q.get())
        self.assertFalse(run.subscribers)


if __name__ == "__main__":
    unittest.main()
