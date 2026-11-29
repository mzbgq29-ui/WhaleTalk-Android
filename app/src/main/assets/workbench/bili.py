"""Read public Bilibili candidates and a bounded visual preview."""
import base64
import io
import re
from urllib.parse import urlsplit

import aiohttp
from PIL import Image
from mcp.types import CallToolResult, ImageContent, TextContent


async def watch_video(seen):
    timeout = aiohttp.ClientTimeout(total=15)
    headers = {"User-Agent": "Mozilla/5.0", "Referer": "https://www.bilibili.com/"}
    async with aiohttp.ClientSession(timeout=timeout, headers=headers, trust_env=True) as session:
        async def api(path, **params):
            async with session.get("https://api.bilibili.com/x/" + path, params=params) as response:
                response.raise_for_status()
                data = await response.json(content_type=None)
                if data.get("code") != 0:
                    raise ValueError("B 站暂时未返回数据")
                return data["data"]

        popular = await api("web-interface/popular", pn=1, ps=30)
        candidates = [item for item in popular["list"] if re.fullmatch(r"BV[0-9A-Za-z]{10}", item.get("bvid", ""))]
        if not candidates:
            raise ValueError("暂时没有候选视频")
        video = next((item for item in candidates if item["bvid"] not in seen), candidates[0])
        bvid = video["bvid"]
        info = f"{video['title']} · {video['owner']['name']}\nhttps://www.bilibili.com/video/{bvid}"
        content = [TextContent(type="text", text=info)]
        try:
            preview = await api("player/videoshot", bvid=bvid, index=1)
            url = preview["image"][0]
            parsed = urlsplit(url)
            if not (parsed.hostname or "").endswith(".hdslb.com"):
                raise ValueError("无可用快照")
            url = "https://" + parsed.hostname + parsed.path
            async with session.get(url, allow_redirects=False) as response:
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
                    sheet.paste(image.crop((x, y, x+w, y+h)), (i*w, 0))
                sheet.thumbnail((1280, 480))
                encoded = io.BytesIO()
                sheet.save(encoded, "JPEG", quality=80)
            content.append(ImageContent(type="image", mimeType="image/jpeg",
                                        data=base64.b64encode(encoded.getvalue()).decode()))
        except (KeyError, IndexError, ValueError, OSError, aiohttp.ClientError, TimeoutError, TypeError):
            content.append(TextContent(type="text", text="仅有标题与链接，未取得视频画面。"))
        return bvid, CallToolResult(content=content)
