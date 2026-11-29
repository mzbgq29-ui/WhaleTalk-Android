"""Exercise the workbench's message handler with fake AstrBot, Bilibili and QQ."""
import asyncio
import importlib
import json
import logging
from pathlib import Path
import re
import sys
import tempfile
from types import ModuleType, SimpleNamespace
from unittest.mock import patch

import aiohttp


class OneBotError(Exception):
    pass


class ActionFailed(OneBotError):
    pass


class BotEvent:
    def __init__(self, id, owner="123456", private=True, admin=True, platform="qq", receipt=None):
        self.message_obj = SimpleNamespace(message_id=id)
        self.unified_msg_origin = f"{platform}:FriendMessage:{owner}"
        self.owner, self.private, self.admin, self.platform = owner, private, admin, platform
        self.bot = SimpleNamespace(call_action=self.call_action)
        self.receipt = receipt
        self.sent = []
        self.notices = []
        self.stopped = False

    def get_message_str(self): return "鱼鱼，去 B 站逛逛，挑一条我会喜欢的"
    def get_sender_id(self): return self.owner
    def get_self_id(self): return "654321"
    def get_session_id(self): return self.owner
    def get_platform_id(self): return self.platform
    def get_platform_name(self): return "aiocqhttp"
    def is_private_chat(self): return self.private
    def is_admin(self): return self.admin
    def is_stopped(self): return self.stopped
    def stop_event(self): self.stopped = True
    async def send(self, text): self.notices.append(text)

    async def call_action(self, name, self_id, user_id, message):
        assert (name, self_id, user_id) == ("send_private_msg", 654321, 123456)
        self.sent.append(message[0]["data"]["text"])
        if isinstance(self.receipt, Exception):
            raise self.receipt
        return self.receipt


def decorator(*args, **kwargs):
    return lambda handler: handler


async def recalled_memory(event, hook, request):
    request.extra_user_content_parts = ["主人喜欢海洋题材"]
    return False


def import_workbench():
    directory = Path(__file__).resolve().parents[3] / "app/src/main/assets/workbench"
    package = ModuleType("fixture_workbench")
    package.__path__ = [str(directory)]
    modules = {package.__name__: package}
    for name, fields in {
        "aiocqhttp.exceptions": dict(ActionFailed=ActionFailed, ApiNotAvailable=OneBotError, Error=OneBotError),
        "astrbot.api": dict(logger=logging.getLogger(__name__)),
        "astrbot.api.event": dict(AstrMessageEvent=BotEvent, MessageChain=lambda: SimpleNamespace(message=str),
                                  filter=SimpleNamespace(regex=decorator, event_message_type=decorator,
                                                         llm_tool=decorator, command=decorator,
                                                         EventMessageType=SimpleNamespace(PRIVATE_MESSAGE=1))),
        "astrbot.api.star": dict(Star=object),
        "astrbot.core.platform.sources.aiocqhttp.aiocqhttp_message_event": dict(AiocqhttpMessageEvent=BotEvent),
        "astrbot.core.platform.sources.webchat.webchat_event": dict(WebChatMessageEvent=type("WebChat", (), {})),
        "astrbot.core.pipeline.context_utils": dict(call_event_hook=recalled_memory),
        "astrbot.core.provider.entities": dict(ProviderRequest=lambda **kwargs: SimpleNamespace(
            extra_user_content_parts=[], **kwargs)),
        "astrbot.core.star.star_handler": dict(EventType=SimpleNamespace(OnLLMRequestEvent=1)),
    }.items():
        module = ModuleType(name)
        module.__dict__.update(fields)
        modules[name] = module
    with patch.dict(sys.modules, modules):
        main = importlib.import_module("fixture_workbench.main")
        return main, sys.modules["fixture_workbench.bili"]


class Model:
    modalities = ["text", "image"]

    async def get_using_provider_async(self, umo):
        return SimpleNamespace(meta=lambda: SimpleNamespace(id="model"), provider_config={"modalities": self.modalities})

    async def get_curr_conversation_id(self, umo):
        return "session"

    async def get_conversation(self, umo, current):
        return SimpleNamespace(user_id=umo, persona_id="fish", history='[{"role":"user","content":"我喜欢海洋"}]')

    async def resolve_selected_persona(self, **kwargs):
        assert kwargs["conversation_persona_id"] == "fish"
        return None, {"prompt": "轻快的语气"}, None, False

    @property
    def conversation_manager(self): return self

    @property
    def persona_manager(self): return self

    def get_config(self, umo): return {"provider_settings": {"enable": True}}

    async def llm_generate(self, **kwargs):
        assert "轻快的语气" in kwargs["system_prompt"] and "func_tool" not in kwargs and "tools" not in kwargs
        assert kwargs["extra_user_content_parts"] == ["主人喜欢海洋题材"]
        assert kwargs["contexts"][0]["content"] == "我喜欢海洋"
        prompt = kwargs["prompt"]
        if "只回复候选编号" in prompt:
            assert "旧视频" not in prompt and 1 <= len(json.loads(prompt.partition("\n")[2])["候选"]) <= 5
            return SimpleNamespace(completion_text="2")
        if kwargs["image_urls"]:
            assert kwargs["image_urls"][0].startswith("data:image/jpeg;base64,")
            return SimpleNamespace(completion_text="快照里有一大片蓝色，想起你喜欢海洋。")
        assert "不要描述或推测画面" in prompt
        return SimpleNamespace(completion_text="这个标题让我想到你喜欢的海洋题材。")


async def check(root):
    main, bili = import_workbench()
    main.MANAGER = root
    (root / "bigfish-setup.json").write_text('{"owner":"123456"}')
    videos = [bili.Video(f"BV123456789{i}", title, author, i + 100)
              for i, (title, author) in enumerate([("旧视频", "旧作者"), ("海岸散步", "阿浪"),
                                                    ("海洋摄影", "拍鱼"), ("潮汐", "鱼好"),
                                                    ("一片海", "鱼鱼"), ("海风", "鱼友")])]
    old, first, chosen, *_ = videos

    class FakeBilibili:
        picture = b"snapshot"
        limited = False
        pause = False
        requests = []
        entered = asyncio.Event()

        def __init__(self, session=None): pass
        @classmethod
        def connect(cls): return cls()
        async def __aenter__(self): return self
        async def __aexit__(self, *details): pass

        async def popular(self):
            if self.limited:
                raise aiohttp.ClientResponseError(None, (), status=429)
            if self.pause:
                self.entered.set()
                await asyncio.Future()
            return videos

        async def snapshot(self, video, *, verified):
            assert verified
            self.requests.append(video.bvid)
            return self.picture

    model = Model()
    plugin = main.WhaleWorkbench()
    plugin.context = model
    with patch.object(main, "Bilibili", FakeBilibili):
        await plugin.initialize()
        plugin.inbox.history.write_text(json.dumps([old.bvid]))
        assert re.search(main.LETTER_REQUEST, BotEvent("a").get_message_str())
        assert re.search(main.LETTER_REQUEST, "/鱼鱼来信")
        assert plugin.inbox.seen("123456") == {old.bvid}
        assert not plugin.inbox.directory.exists()
        for event in (BotEvent("a", owner="111111"), BotEvent("a", private=False),
                      BotEvent("a", admin=False), BotEvent("a", platform="other")):
            await plugin.fish_letter(event)
            assert not event.sent and not event.notices
        assert not plugin.inbox.directory.exists()

        event = BotEvent("1", receipt={"message_id": 777})
        await asyncio.gather(plugin.fish_letter(event), plugin.fish_letter(BotEvent("1")))
        key = main.request_key("qq", "654321", "123456", "1")
        card = plugin.inbox.get(key)
        assert len(event.sent) == 1 and event.stopped
        assert card["videoId"] == chosen.bvid and card["thumbnail"] and card["visual"] == "analyzed"
        assert card["delivery"] == "sent"
        assert card["url"] in event.sent[0] and card["body"] in event.sent[0] and chosen.author in event.sent[0]
        assert FakeBilibili.requests == [chosen.bvid]
        assert {old.bvid, chosen.bvid} <= plugin.inbox.seen("123456")
        assert plugin.inbox.history.read_text() == json.dumps([old.bvid])
        assert plugin.inbox.seen("111111") == {old.bvid}

        def card_for(id):
            return plugin.inbox.get(main.request_key("qq", "654321", "123456", id))

        # Restart and replay: the same inbound QQ message never sends twice.
        await plugin.terminate()
        await plugin.initialize()
        retry = BotEvent("1", receipt={"message_id": 778})
        await plugin.fish_letter(retry)
        assert not retry.sent and not retry.notices and plugin.inbox.get(key) == card

        model.modalities = ["text"]
        offline = BotEvent("2", receipt=ActionFailed())
        await plugin.fish_letter(offline)
        assert card_for("2")["visual"] == "metadata_only" and card_for("2")["delivery"] == "failed"
        assert "短评依据标题" in offline.sent[0]
        FakeBilibili.picture = None
        unknown = BotEvent("3", receipt=TimeoutError())
        await plugin.fish_letter(unknown)
        assert not card_for("3")["thumbnail"] and card_for("3")["delivery"] == "uncertain"
        assert "未取得" in unknown.sent[0]
        replay = BotEvent("3")
        await plugin.fish_letter(replay)
        assert not replay.sent and not replay.notices

        FakeBilibili.limited = True
        limited = BotEvent("4")
        await plugin.fish_letter(limited)
        assert card_for("4") is None and not limited.sent and "限流" in limited.notices[0]
        FakeBilibili.limited = False
        FakeBilibili.pause = True
        stopped = BotEvent("5")
        handler = asyncio.create_task(plugin.fish_letter(stopped))
        await asyncio.wait_for(FakeBilibili.entered.wait(), 1)
        (plugin.jobs.root / "cancel").write_text(json.loads(plugin.jobs.status.read_text())["id"])
        await asyncio.wait_for(handler, 2)
        assert card_for("5") is None and not stopped.sent and stopped.notices == ["已停止"]
        await plugin.terminate()

    class Mismatch(bili.Bilibili):
        async def api(self, path, **params):
            assert params["bvid"] == first.bvid and params["cid"] == first.cid
            return {"image": ["//bimp.hdslb.com/videoshotpvhdboss/999_wrong-0001.jpg"]}
    assert await Mismatch(None).snapshot(first, verified=True) is None


async def check_fish_letters():
    with tempfile.TemporaryDirectory() as tmp:
        await check(Path(tmp))
