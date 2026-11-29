import asyncio
import contextlib
import json
from pathlib import Path

import aiohttp
from astrbot.api.event import AstrMessageEvent, filter
from astrbot.api.star import Star
from astrbot.core.platform.sources.aiocqhttp.aiocqhttp_message_event import AiocqhttpMessageEvent
from astrbot.core.platform.sources.webchat.webchat_event import WebChatMessageEvent

from .bili import watch_video
from .tasks import Tasks

MANAGER = Path("/persistent/manager")
CONFIG = Path("/persistent/astrbot/data/cmd_config.json")
DIAGNOSTICS = {"pwd", "ls", "ls -la", "df -h", "uname -a", "date", "free -h"}


def authorized(event):
    if not event.is_private_chat():
        return False
    try:
        if isinstance(event, AiocqhttpMessageEvent) and event.get_platform_id() in {"qq", "napcat"}:
            owner = json.loads((MANAGER / "bigfish-setup.json").read_text())["owner"]
            return event.is_admin() and str(owner) == event.get_sender_id()
        if isinstance(event, WebChatMessageEvent):
            username = json.loads(CONFIG.read_text())["dashboard"]["username"]
            return bool(username and event.get_sender_id() == username
                        and event.get_extra("_api_key_allow_admin_role") is None)
    except (OSError, ValueError, KeyError):
        pass
    return False


class WhaleWorkbench(Star):
    async def initialize(self):
        self.jobs = Tasks(MANAGER / "workbench")
        self.monitor = asyncio.create_task(self.jobs.watch())
        self.video_lock = asyncio.Lock()

    async def terminate(self):
        self.monitor.cancel()
        active = self.jobs.active
        self.jobs.stop()
        with contextlib.suppress(asyncio.CancelledError):
            await self.monitor
        if active:
            with contextlib.suppress(asyncio.CancelledError):
                await active

    @filter.llm_tool(name="fish_linux")
    async def linux(self, event: AstrMessageEvent, command: str):
        """在鲸语手机的 PRoot 工作目录处理主人的 Linux 任务，输出会返回模型。避免读取凭据。

        Args:
            command(string): 单次 Bash 命令，可以运行 Python 或操作工作文件。
        """
        if not authorized(event):
            return "仅限主人私聊或本机管理对话。"
        if not command.strip() or len(command) > 3000:
            return "命令为空或太长。"
        if command in DIAGNOSTICS or event.get_message_str().strip() == "执行 Linux " + command:
            return await self.jobs.run(command)
        message = self.jobs.propose(command, event.unified_msg_origin)
        await event.send(event.plain_result(message))
        return "任务状态已发送给主人。"

    @filter.llm_tool(name="fish_workspace_note")
    async def note(self, event: AstrMessageEvent, filename: str, content: str):
        """在鱼鱼的 Linux 工作目录创建新的文本或脚本，已有文件会保留。

        Args:
            filename(string): 工作目录内的普通文件名。
            content(string): UTF-8 文本内容。
        """
        if not authorized(event):
            return "仅限主人使用。"
        if not filename or Path(filename).name != filename or filename.startswith(".") or len(filename) > 100:
            return "请使用普通文件名。"
        if len(content.encode()) > 65536:
            return "内容超过 64 KiB。"
        try:
            with (self.jobs.workspace / filename).open("x") as out:
                out.write(content)
            return f"已创建 {filename}"
        except FileExistsError:
            return "文件已经存在。"
        except OSError as error:
            return f"写入失败 ({error.errno})"

    @filter.command("执行任务")
    async def approve(self, event: AstrMessageEvent, number: str):
        if not authorized(event):
            return
        pending = self.jobs.pending
        if not pending or pending[:2] != (number, event.unified_msg_origin):
            yield event.plain_result("没有匹配此会话的待确认任务。")
            return
        self.jobs.pending = None
        result = await self.jobs.run(pending[3], number)
        yield event.plain_result(result[:4000])

    @filter.command("停止任务")
    async def stop(self, event: AstrMessageEvent):
        if authorized(event):
            self.jobs.stop()
            yield event.plain_result("已处理停止请求。")

    @filter.llm_tool(name="fish_watch_bilibili")
    async def bilibili(self, event: AstrMessageEvent):
        """主人要求逛 B 站时，从热门作品选一条，返回链接和可用的视频快照。用当前人设根据实际画面分享。"""
        if not authorized(event):
            return "仅限主人私聊或本机管理对话。"
        async with self.video_lock:
            history = self.jobs.root / "bilibili-history.json"
            try:
                seen = json.loads(history.read_text()) if history.is_file() else []
                bvid, result = await watch_video(seen)
                tmp = history.with_suffix(".tmp")
                tmp.write_text(json.dumps((seen + [bvid])[-120:]))
                tmp.replace(history)
                return result
            except (OSError, aiohttp.ClientError, ValueError, KeyError, TimeoutError):
                return "B 站暂时不可用，本轮没有观看结果。"
