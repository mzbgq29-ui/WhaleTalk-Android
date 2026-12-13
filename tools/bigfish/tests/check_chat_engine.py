"""Run a real pinned WebChat event through the manager guards, with no network or QQ login."""
import asyncio
import json
import os
import socket
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import AsyncMock, patch

ROOT = Path(__file__).resolve().parents[3]


async def verify():
    import runtime_bootstrap
    runtime_bootstrap.initialize_runtime_bootstrap()
    from astrbot import __version__
    from astrbot.core import core_lifecycle  # match the two launchers' import order
    import whaletalk_runtime_patches
    import whaletalk_chat as guard

    assert __version__ == "4.29.3"
    status = whaletalk_runtime_patches.install(__version__)
    assert status["chatGuard"] == "installed", status
    assert guard.install(__version__) == "installed"
    from astrbot.core.message.message_event_result import MessageChain
    from astrbot.core.pipeline.scheduler import PipelineScheduler
    from astrbot.core.platform.sources.webchat.webchat_adapter import WebChatAdapter, webchat_queue_mgr
    from astrbot.core.star.session_llm_manager import SessionServiceManager
    from astrbot.dashboard.services.chat_service import ChatService
    from astrbot.core.agent.runners.tool_loop_agent_runner import ToolLoopAgentRunner
    from astrbot.core.pipeline.process_stage.method.agent_sub_stages.internal import InternalAgentSubStage
    from astrbot.core.provider.entities import LLMResponse
    from astrbot.core.platform.sources.aiocqhttp.aiocqhttp_message_event import AiocqhttpMessageEvent
    from astrbot.core.platform import AstrBotMessage, MessageMember, MessageType, PlatformMetadata

    owner = "1234567"
    storage = Path(os.environ["ASTRBOT_ROOT"]).parent / "manager"
    storage.mkdir(exist_ok=True)
    (storage / "bigfish-setup.json").write_text(json.dumps({"owner": owner}))
    cfg = {"dashboard": {"username": "test"}, "admins_id": [owner],
           "platform": [{"id": "qq", "type": "aiocqhttp", "enable": True}],
           "agent_runner": {"runner_type": "local", "config": {"model": {"provider_id": "bigfish-chat"}}}}
    context = NS(astrbot_config_mgr=NS(default_conf=cfg, confs={"default": cfg},
                                      ucr=NS(get_conf_id_for_umop=lambda umo: None)),
                 conversation_manager=NS(get_curr_conversation_id=AsyncMock(return_value=None)),
                 persona_manager=NS(resolve_selected_persona=AsyncMock(return_value=("default", {}, None, False))),
                 platform_manager=NS(get_insts=lambda: []))
    scheduler = object.__new__(PipelineScheduler)
    scheduler.ctx = NS(plugin_manager=NS(context=context), astrbot_config=cfg, astrbot_config_id="default")
    SessionServiceManager.is_session_enabled = AsyncMock(return_value=True)
    SessionServiceManager.is_llm_enabled_for_session = AsyncMock(return_value=True)
    calls = []

    async def run_model(event):
        calls.append(event.message_str)
        reply = LLMResponse(role="assistant", completion_text="测试模型正文")
        runner = NS(provider=NS(text_chat=AsyncMock(return_value=reply), provider_config={"id": "bigfish-chat"}),
                    run_context=NS(context=NS(event=event), messages=[]), streaming=False,
                    _sanitize_contexts_for_provider=lambda messages: messages, _func_tool_for_provider=lambda: None,
                    req=NS(session_id=event.session_id, conversation=None, extra_user_content_parts=[], model="model"),
                    request_max_retries=0, _abort_signal=None, _await_or_stop=lambda coro: coro)
        responses = [r async for r in ToolLoopAgentRunner._iter_llm_responses(runner)]
        assert responses == [reply]
        await event.send(MessageChain().message(reply.completion_text))
        await InternalAgentSubStage._save_to_history(NS(), event, runner.req, reply, [], None)
        runner.provider.text_chat.assert_awaited_once()

    scheduler._process_stages = run_model
    hist = NS(insert=AsyncMock(return_value=None))
    service = ChatService(NS(get_platform_session_by_id=AsyncMock(return_value=NS(creator="test")),
                             get_attachment_by_id=AsyncMock()),
                          NS(conversation_manager=context.conversation_manager,
                             platform_message_history_manager=hist, umop_config_router=None))
    web = WebChatAdapter({"id": "webchat"}, {}, asyncio.Queue())

    async def request(message, **extra):
        stream = await service.build_chat_stream("test", dict(message=message, session_id="book", **extra))
        data = await webchat_queue_mgr.get_or_create_queue("book").get()
        event = web.create_event(await web.convert_message(data))
        await scheduler.execute(event)
        # Slow readers must also see the terminal frame exactly once after cleanup.
        tasks = [run.task for run in service.chat_runs.values()]
        if tasks:
            await asyncio.gather(*tasks)
        frames = [json.loads(line[6:]) async for line in stream if line.startswith("data: ")]
        assert [r["type"] for r in frames].count("end") == 1, frames
        return [r["data"] for r in frames if r["type"] == "plain"], frames[-1]["modelReply"]

    assert "已记下" in (await request("/鲸语 记下 灯塔｜钥匙"))[0][0]
    assert await request([{"type": "plain", "text": "/鲸语 查看 1"}]) == (["灯塔｜钥匙"], False)
    assert "未观察" in (await request("/鲸语 为什么没回"))[0][0]
    assert await request("/鲸语 查看 1", _api_key_allow_admin_role=True) == ([], False)
    hist.insert.assert_not_awaited()
    assert calls == []
    assert await request("/鲸语 接着 1") == (["测试模型正文"], True)
    assert len(calls) == 1 and "灯塔｜钥匙" in calls[0]
    assert await request("继续") == (["测试模型正文"], True)
    assert calls[1] == "继续"
    assert await request("试聊", selected_model="other") == (["测试模型正文"], False)
    assert len(calls) == 3

    bot = NS(send_private_msg=AsyncMock(return_value={"message_id": 987}))
    meta = PlatformMetadata(id="qq", name="aiocqhttp", description="test")
    from astrbot.core.message.components import Plain

    async def qq(text, mid):
        message = AstrBotMessage()
        message.message_str, message.message = text, [Plain(text)]
        message.type, message.self_id, message.session_id = MessageType.FRIEND_MESSAGE, "8765432", owner
        message.sender, message.message_id = MessageMember(owner, "owner"), str(mid)
        message.raw_message = {"post_type": "message", "message_type": "private", "user_id": int(owner),
                               "self_id": 8765432, "message_id": mid}
        await scheduler.execute(AiocqhttpMessageEvent(text, message, meta, owner, bot))

    await asyncio.gather(*(qq("/鲸语 记下 另一条", 31) for _ in range(100)))
    assert len(calls) == 3 and bot.send_private_msg.await_count == 1
    await qq("/鲸语 查看 1", 32)
    assert "另一条" in str(bot.send_private_msg.await_args) and "灯塔" not in str(bot.send_private_msg.await_args)
    await qq("/鲸语 接着 1", 33)
    assert len(calls) == 4 and "另一条" in calls[-1] and bot.send_private_msg.await_count == 3
    assert guard.CURRENT.get() is None
    print("Pinned engine and synthetic QQ + WebChat streams verified")


if __name__ == "__main__":
    patches = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else ROOT / "app/src/main/assets/runtime"
    sys.path[:0] = [str(Path(sys.argv[1]).resolve()), str(patches)]
    with tempfile.TemporaryDirectory() as folder, patch.object(socket.socket, "connect", side_effect=AssertionError("outbound connection")):
        os.environ["ASTRBOT_ROOT"] = str(Path(folder) / "astrbot")
        asyncio.run(asyncio.wait_for(verify(), timeout=60))
