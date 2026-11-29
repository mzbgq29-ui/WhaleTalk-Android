"""Read public Bilibili candidates and a bounded visual preview."""
import base64
import io
import re
from dataclasses import dataclass
from urllib.parse import urlsplit

import aiohttp
from PIL import Image

BV = re.compile(r"BV[0-9A-Za-z]{10}")
UNAVAILABLE = (aiohttp.ClientError, OSError, ValueError, KeyError, TypeError, TimeoutError)


@dataclass(frozen=True)
class Video:
    bvid: str
    title: str
    author: str
    cid: int | None

    @property
    def url(self):
        return f"https://www.bilibili.com/video/{self.bvid}"

    @property
    def content_id(self):
        return self.bvid

    @property
    def content_type(self):
        return "video"

    @property
    def platform(self):
        return "bilibili"


class Bilibili:
    def __init__(self, session):
        self.session = session

    @staticmethod
    def connect():
        return aiohttp.ClientSession(
            timeout=aiohttp.ClientTimeout(total=15),
            headers={"User-Agent": "Mozilla/5.0", "Referer": "https://www.bilibili.com/"},
            trust_env=True,
        )

    async def api(self, path, **params):
        async with self.session.get("https://api.bilibili.com/x/" + path, params=params) as response:
            response.raise_for_status()
            data = await response.json(content_type=None)
            if data.get("code") != 0:
                raise ValueError("B 站暂时未返回数据")
            return data["data"]

    async def popular(self):
        data = await self.api("web-interface/popular", pn=1, ps=30)
        videos = {}
        for item in data["list"]:
            if not isinstance(item, dict) or not isinstance(item.get("owner"), dict):
                continue
            bvid = item.get("bvid")
            title = " ".join(str(item.get("title") or "").split())[:240]
            author = " ".join(str(item["owner"].get("name") or "").split())[:120]
            cid = item.get("cid")
            if isinstance(bvid, str) and BV.fullmatch(bvid) and title and author:
                videos.setdefault(bvid, Video(bvid, title, author, cid if type(cid) is int and cid > 0 else None))
        if not videos:
            raise ValueError("暂时没有候选视频")
        return list(videos.values())

    async def snapshot(self, video, *, verified=False):
        # For letters, accept a sheet only when its CID is tied to this BV's
        # first page by the popular response and by the snapshot metadata/CDN path.
        if verified and video.cid is None:
            return None
        try:
            params = {"bvid": video.bvid, "index": 1}
            if verified:
                params["cid"] = video.cid
            preview = await self.api("player/videoshot", **params)
            parsed = urlsplit(preview["image"][0])
            if not (parsed.hostname or "").endswith(".hdslb.com"):
                raise ValueError("无可用快照")
            if verified:
                if preview.get("bvid", video.bvid) != video.bvid:
                    return None
                source_cid = preview.get("cid")
                file_cid = re.match(r"(\d+)[_.-]", parsed.path.rsplit("/", 1)[-1])
                if source_cid is not None and str(source_cid) != str(video.cid):
                    return None
                if file_cid and file_cid[1] != str(video.cid):
                    return None
                if source_cid is None and not file_cid:
                    return None
            url = "https://" + parsed.hostname + parsed.path
            async with self.session.get(url, allow_redirects=False) as response:
                response.raise_for_status()
                blob = bytearray()
                async for chunk in response.content.iter_chunked(65536):
                    blob.extend(chunk)
                    if len(blob) > 4000000:
                        raise ValueError("快照过大")
            with Image.open(io.BytesIO(blob)) as image:
                if image.width * image.height > 16000000:
                    raise ValueError("快照过大")
                w, h = int(preview["img_x_size"]), int(preview["img_y_size"])
                if not (0 < w <= image.width and 0 < h <= image.height):
                    raise ValueError("快照尺寸异常")
                columns = image.width // w
                count = min(columns * (image.height // h), len(preview.get("index") or [0]))
                tiles = min(4, count)
                if tiles < 1:
                    raise ValueError("快照为空")
                sheet = Image.new("RGB", (w * tiles, h))
                for i in range(tiles):
                    frame = i * (count - 1) // max(1, tiles - 1)
                    x, y = frame % columns * w, frame // columns * h
                    sheet.paste(image.crop((x, y, x + w, y + h)), (i * w, 0))
                sheet.thumbnail((1280, 480))
                encoded = io.BytesIO()
                sheet.save(encoded, "JPEG", quality=80)
                return encoded.getvalue()
        except (*UNAVAILABLE, IndexError, Image.DecompressionBombError):
            return None


async def watch_video(seen):
    from mcp.types import CallToolResult, ImageContent, TextContent

    async with Bilibili.connect() as session:
        bili = Bilibili(session)
        candidates = await bili.popular()
        video = next((item for item in candidates if item.bvid not in seen), None)
        if video is None:
            from mcp.types import CallToolResult, TextContent
            return None, CallToolResult(content=[TextContent(
                type="text", text="当前这批 B 站热门视频都看过了，等榜单更新后再来逛吧。")])
        jpeg = await bili.snapshot(video)
    content = [TextContent(type="text", text=f"{video.title} · {video.author}\n{video.url}")]
    if jpeg:
        content.append(ImageContent(type="image", mimeType="image/jpeg", data=base64.b64encode(jpeg).decode()))
    else:
        content.append(TextContent(type="text", text="仅有标题与链接，未取得视频画面。"))
    return video, CallToolResult(content=content)
