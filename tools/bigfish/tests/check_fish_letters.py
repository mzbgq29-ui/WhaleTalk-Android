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
    def __init__(self, id, owner="123456", private=True, admin=True, platform="qq", receipt=None, message=None):
        self.message_obj = SimpleNamespace(message_id=id)
        self.unified_msg_origin = f"{platform}:FriendMessage:{owner}"
        self.owner, self.private, self.admin, self.platform = owner, private, admin, platform
        self.bot = SimpleNamespace(call_action=self.call_action)
        self.receipt = receipt
        self.message = message or "鱼鱼，去 B 站逛逛，挑一条我会喜欢的"
        self.sent = []
        self.notices = []
        self.stopped = False

    def get_message_str(self): return self.message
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
            choices = json.loads(prompt.partition("\n")[2])["候选"]
            assert "旧视频" not in prompt and "旧话题" not in prompt and 1 <= len(choices) <= 5
            return SimpleNamespace(completion_text="2")
        if "抖音热榜话题" in prompt:
            assert not kwargs["image_urls"] and "不要声称看过" in prompt
            return SimpleNamespace(completion_text="这个热榜话题让我想到你提过的海洋。")
        if kwargs["image_urls"]:
            assert kwargs["image_urls"][0].startswith("data:image/jpeg;base64,")
            return SimpleNamespace(completion_text="快照里有一大片蓝色，想起你喜欢海洋。")
        assert "不要描述或推测画面" in prompt
        return SimpleNamespace(completion_text="这个标题让我想到你喜欢的海洋题材。")


async def check(root):
    main, bili = import_workbench()
    douyin_globals = main.Douyin.popular.__globals__
    douyin = SimpleNamespace(Douyin=main.Douyin, HotTopic=douyin_globals["HotTopic"], HOT_LIST=douyin_globals["HOT_LIST"])
    await check_douyin_adapter(douyin)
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

    class FakeDouyin:
        topics = [douyin.HotTopic(f"topic-{n}", title, n, 1000 - n)
                  for n, title in enumerate(["旧话题", "潮间海岸", "蓝鲸影像", "鱼缸", "海风"], 1)]
        limited = False

        def __init__(self, session=None): pass
        @classmethod
        def connect(cls): return cls()
        async def __aenter__(self): return self
        async def __aexit__(self, *details): pass

        async def popular(self):
            if self.limited:
                raise aiohttp.ClientResponseError(None, (), status=429)
            return self.topics

    model = Model()
    plugin = main.WhaleWorkbench()
    plugin.context = model
    legacy_history = root / "workbench" / "bilibili-history.json"
    legacy_history.parent.mkdir(parents=True)
    legacy_history.write_text(json.dumps([old.bvid]))
    with patch.object(main, "Bilibili", FakeBilibili), patch.object(main, "Douyin", FakeDouyin):
        await plugin.initialize()
        assert old.bvid in plugin.watch_history.seen("123456", "bilibili")
        assert (legacy_history.parent / "bilibili-history.json.migrated").is_file()
        plugin.watch_history.record("123456", "douyin", "topic-1")
        assert re.search(main.LETTER_REQUEST, BotEvent("a").get_message_str())
        assert re.search(main.LETTER_REQUEST, "/鱼鱼来信")
        assert re.search(main.LETTER_REQUEST, "鱼鱼，去抖音热榜逛逛")
        inbox_source = (Path(__file__).resolve().parents[3]
                        / "app/src/main/java/io/astrbot/android/StudioFishLetters.kt")
        examples = re.findall(r'Text\("(鱼鱼，去[^"]+)"\)', inbox_source.read_text(encoding="utf-8"))
        assert len(examples) == 2 and all(re.search(main.LETTER_REQUEST, text) for text in examples)
        assert re.search(main.FISH_ACTIVITY_REQUEST, "/鱼鱼日记")
        assert re.search(main.FISH_ACTIVITY_REQUEST, "鱼鱼，心情？")
        assert not re.search(main.FISH_ACTIVITY_REQUEST, "转述一下鱼鱼日记")
        empty_diary = BotEvent("empty-diary", message="/鱼鱼日记")
        await plugin.fish_activity(empty_diary)
        assert empty_diary.stopped and "还没有写过来信" in empty_diary.notices[0]
        assert plugin.inbox.seen("123456", "bilibili") == set()
        assert plugin.watch_history.seen("123456", "bilibili") == {old.bvid}
        assert plugin.watch_history.seen("123456", "douyin") == {"topic-1"}
        assert plugin.watch_history.seen("111111", "bilibili") == set()
        assert not plugin.inbox.directory.exists()
        for event in (BotEvent("a", owner="111111"), BotEvent("a", private=False),
                      BotEvent("a", admin=False), BotEvent("a", platform="other")):
            await plugin.fish_letter(event)
            await plugin.fish_activity(event)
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
        assert chosen.bvid in plugin.inbox.seen("123456", "bilibili")
        plugin.inbox.save("f" * 64, "113111", chosen, "别人的来信", None, "no_snapshot")
        diary = BotEvent("diary", message="/鱼鱼日记")
        await plugin.fish_activity(diary)
        assert "别人的来信" not in diary.notices[0]
        assert diary.stopped and chosen.title in diary.notices[0] and card["body"] in diary.notices[0]
        assert "【B 站视频】" in diary.notices[0]
        mood = BotEvent("mood", message="/鱼鱼心情")
        await plugin.fish_activity(mood)
        assert mood.stopped and "已经放到鲸语收件箱" in mood.notices[0]
        assert old.bvid in plugin.watch_history.seen("123456", "bilibili")
        assert plugin.inbox.seen("111111", "bilibili") == set()

        async def direct_bili(seen):
            assert seen == {old.bvid, chosen.bvid}
            return first, "B 站工具结果"
        with patch.object(main, "watch_video", direct_bili):
            assert await plugin.bilibili(BotEvent("watch-tool")) == "B 站工具结果"
        assert first.bvid in plugin.watch_history.seen("123456", "bilibili")
        assert await plugin.bilibili(BotEvent("watch-denied", admin=False)) == "仅限主人私聊或本机管理对话。"

        async def direct_douyin(seen):
            assert seen == {"topic-1"}
            return "topic-2", "抖音工具结果"
        with patch.object(main, "pick_topic", direct_douyin):
            assert await plugin.douyin(BotEvent("douyin-tool")) == "抖音工具结果"
        assert "topic-2" in plugin.watch_history.seen("123456", "douyin")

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
        mood = BotEvent("browsing", message="/鱼鱼心情")
        await plugin.fish_activity(mood)
        assert mood.stopped and "正在给主人挑内容" in mood.notices[0]
        active = json.loads(plugin.jobs.status.read_text())
        assert active["letterOwner"] == "123456" and active["updatedAtMs"] > 0
        (plugin.jobs.root / "cancel").write_text(json.loads(plugin.jobs.status.read_text())["id"])
        await asyncio.wait_for(handler, 2)
        assert card_for("5") is None and not stopped.sent and stopped.notices == ["已停止"]
        FakeBilibili.pause = False
        for video in videos:
            plugin.watch_history.record("123456", "bilibili", video.bvid)
        exhausted_bili = BotEvent("bili-all", message="鱼鱼，去 B 站逛逛")
        await plugin.fish_letter(exhausted_bili)
        assert card_for("bili-all") is None and "都看过了" in exhausted_bili.notices[0]

        douyin_event = BotEvent("dy1", receipt={"message_id": 779}, message="鱼鱼，去抖音热榜逛逛，挑个话题")
        await plugin.fish_letter(douyin_event)
        topic_card = card_for("dy1")
        selected_topic = FakeDouyin.topics[3]
        assert topic_card["schema"] == 2 and topic_card["platform"] == "douyin"
        assert topic_card["contentType"] == "hot_topic" and topic_card["topicId"] == selected_topic.topic_id
        assert topic_card["contentId"] == selected_topic.topic_id and topic_card["visual"] == "trend_only"
        assert not topic_card["thumbnail"] and topic_card["url"] == selected_topic.url
        assert topic_card["delivery"] == "sent" and "不是具体视频" in douyin_event.sent[0], (
            topic_card, douyin_event.sent, douyin_event.notices)
        assert "没有观看抖音作品" in douyin_event.sent[0]
        assert selected_topic.topic_id in plugin.inbox.seen("123456", "douyin")
        assert selected_topic.topic_id not in plugin.inbox.seen("123456", "bilibili")
        assert plugin.inbox.seen("111111", "douyin") == set()

        for topic in FakeDouyin.topics:
            plugin.watch_history.record("123456", "douyin", topic.topic_id)
        exhausted = BotEvent("dy-all", message="鱼鱼，去抖音逛逛")
        await plugin.fish_letter(exhausted)
        assert card_for("dy-all") is None and "都看过了" in exhausted.notices[0]

        FakeDouyin.limited = True
        unavailable = BotEvent("dy-limit", message="鱼鱼，去抖音热榜逛逛")
        await plugin.fish_letter(unavailable)
        assert card_for("dy-limit") is None and "限流" in unavailable.notices[0]
        FakeDouyin.limited = False
        await plugin.terminate()

    class Mismatch(bili.Bilibili):
        async def api(self, path, **params):
            assert params["bvid"] == first.bvid and params["cid"] == first.cid
            return {"image": ["//bimp.hdslb.com/videoshotpvhdboss/999_wrong-0001.jpg"]}
    assert await Mismatch(None).snapshot(first, verified=True) is None


async def check_douyin_adapter(douyin):
    class Response:
        def __init__(self, payload): self.payload = payload
        async def __aenter__(self): return self
        async def __aexit__(self, *details): pass
        def raise_for_status(self): pass
        async def json(self, content_type=None): return self.payload

    class Session:
        def __init__(self, payload): self.payload = payload; self.request = None
        def get(self, url, params):
            self.request = (url, params)
            return Response(self.payload)

    payload = {"status_code": 0, "data": {"word_list": [
        {"word": "春日   养鱼", "group_id": "topic_01", "position": 1, "hot_value": 9876},
        {"word": "duplicate ignored", "group_id": "topic_01", "position": 2, "hot_value": 5},
        {"word": "无 ID 话题", "position": 3, "hot_value": 0},
        {"word": "bad rank", "group_id": "topic-bad", "position": "oops", "hot_value": 1},
        None,
    ]}}
    session = Session(payload)
    topics = await douyin.Douyin(session).popular()
    assert session.request[0] == douyin.HOT_LIST
    assert session.request[1]["device_platform"] == "webapp"
    assert [topic.title for topic in topics] == ["春日 养鱼", "无 ID 话题"]
    assert topics[0].topic_id == "topic_01" and topics[0].hot_value == 9876
    assert topics[0].url == "https://www.douyin.com/search?keyword=%E6%98%A5%E6%97%A5+%E5%85%BB%E9%B1%BC"
    assert len(topics[1].topic_id) == 32 and topics[1].topic_id.isalnum()

    try:
        await douyin.Douyin(Session({"status_code": 0, "data": {}})).popular()
    except ValueError:
        pass
    else:
        raise AssertionError("missing Douyin word_list must be rejected")


async def check_fish_letters():
    with tempfile.TemporaryDirectory() as tmp:
        await check(Path(tmp))
