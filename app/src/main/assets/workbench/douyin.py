"""Read the public Douyin hot-topic list (not its personalized video feed)."""
from dataclasses import dataclass
from hashlib import sha256
from urllib.parse import quote_plus

import aiohttp

UNAVAILABLE = (aiohttp.ClientError, OSError, ValueError, KeyError, TypeError, TimeoutError)
HOT_LIST = "https://www.douyin.com/aweme/v1/web/hot/search/list/"


@dataclass(frozen=True)
class HotTopic:
    topic_id: str
    title: str
    rank: int
    hot_value: int

    @property
    def author(self):
        return "抖音热榜"

    @property
    def content_id(self):
        return self.topic_id

    @property
    def content_type(self):
        return "hot_topic"

    @property
    def platform(self):
        return "douyin"

    @property
    def url(self):
        return "https://www.douyin.com/search?keyword=" + quote_plus(self.title)


class Douyin:
    def __init__(self, session):
        self.session = session

    @staticmethod
    def connect():
        return aiohttp.ClientSession(
            timeout=aiohttp.ClientTimeout(total=15),
            headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
                                    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                     "Referer": "https://www.douyin.com/"},
            trust_env=True,
        )

    async def popular(self):
        params = {
            "aid": "6383", "device_platform": "webapp", "channel": "channel_pc_web",
            "detail_list": "1",
        }
        async with self.session.get(HOT_LIST, params=params) as response:
            response.raise_for_status()
            payload = await response.json(content_type=None)
        if not isinstance(payload, dict) or payload.get("status_code", 0) not in (0, None):
            raise ValueError("抖音暂时未返回热榜")
        data = payload.get("data")
        items = data.get("word_list") if isinstance(data, dict) else None
        if not isinstance(items, list):
            raise ValueError("抖音热榜格式暂不可用")
        topics = {}
        for item in items[:100]:
            if not isinstance(item, dict):
                continue
            title = " ".join(str(item.get("word") or "").split())[:160]
            if not title:
                continue
            rank = item.get("position") or item.get("max_rank") or len(topics) + 1
            hot = item.get("hot_value") or 0
            topic_id = item.get("group_id") or item.get("sentence_id")
            if not isinstance(topic_id, (str, int)) or not str(topic_id).strip():
                topic_id = sha256(title.encode("utf-8")).hexdigest()[:32]
            topic_id = str(topic_id)
            if not topic_id.isascii() or not all(c.isalnum() or c in "_-" for c in topic_id):
                topic_id = sha256(topic_id.encode("utf-8")).hexdigest()[:32]
            try:
                rank = int(rank)
                hot = int(hot)
            except (ValueError, TypeError):
                continue
            if rank < 1 or rank > 1000 or hot < 0:
                continue
            topics.setdefault(topic_id, HotTopic(topic_id, title, rank, hot))
        if not topics:
            raise ValueError("抖音暂时没有可用热榜话题")
        return sorted(topics.values(), key=lambda item: (item.rank, item.title))


async def pick_topic(seen):
    from mcp.types import CallToolResult, TextContent

    async with Douyin.connect() as session:
        topics = await Douyin(session).popular()
    topic = next((item for item in topics if item.topic_id not in seen), None)
    if topic is None:
        return None, CallToolResult(content=[TextContent(
            type="text", text="当前这批抖音热榜话题都看过了，等榜单更新后再来逛吧。")])
    text = (f"抖音热榜第 {topic.rank} 位 · {topic.title}"
            + (f" · 热度 {topic.hot_value:,}" if topic.hot_value else "")
            + f"\n{topic.url}\n这是热榜话题搜索入口，不是具体视频；我没有播放或观看抖音作品。")
    return topic.topic_id, CallToolResult(content=[TextContent(type="text", text=text)])
