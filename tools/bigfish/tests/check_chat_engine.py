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
    from astrbot.core.astrbot_config_mgr import AstrBotConfigManager
    from astrbot.core.event_bus import EventBus
    from astrbot.core.message.components import At, AtAll, Reply
    from astrbot.core.persona_mgr import PersonaManager
    from astrbot.core.pipeline.waking_check.stage import WakingCheckStage, star_handlers_registry, SessionPluginManager
    from astrbot.core.pipeline.whitelist_check.stage import WhitelistCheckStage
    from astrbot.core.provider.entities import ProviderType
    from astrbot.core.provider.manager import ProviderManager
    from astrbot.core.umop_config_router import UmopConfigRouter

    def make_event(text, mid, sender="100002", group="200001", prefix=()):
        msg = AstrBotMessage()
        msg.message_str, msg.message = text, [*prefix, Plain(text)]
        msg.type = MessageType.GROUP_MESSAGE if group else MessageType.FRIEND_MESSAGE
        msg.self_id, msg.session_id, msg.group_id = "8765432", group or sender, group
        msg.sender, msg.message_id = MessageMember(sender, "same-name"), str(mid)
        msg.raw_message = {"post_type": "message", "message_type": "group" if group else "private",
                           "user_id": int(sender), "self_id": 8765432, "message_id": mid}
        if group:
            msg.raw_message["group_id"] = int(group)
        return AiocqhttpMessageEvent(text, msg, meta, msg.session_id, bot)

    settings = dict(enable_id_white_list=True, id_whitelist=["qq:FriendMessage:100002", "200001"],
                    wl_ignore_admin_on_friend=True, wl_ignore_admin_on_group=False, id_whitelist_log=False,
                    ignore_bot_self_message=True, ignore_at_all=True)
    examples = (ROOT / "core/src/test/resources/reply-rules.txt").read_text(encoding="utf8").splitlines()[1:]
    assert examples
    with (patch.object(star_handlers_registry, "get_handlers_by_event_type", return_value=[]),
          patch.object(SessionPluginManager, "filter_handlers_by_session", new=AsyncMock(return_value=[]))):
        for row in examples:
            recipient, group, mention, needs_wake, only_at, text, expected = row.split("\t")
            rules = dict(platform_settings=dict(settings, friend_message_needs_wake_prefix=needs_wake == "1"),
                         admins_id=["100001"], wake_prefix=["/"] if only_at == "1" else ["鲸语", "/"])
            ctx = NS(astrbot_config=rules, db_helper=None, astrbot_config_id="default")
            wake, whitelist = WakingCheckStage(), WhitelistCheckStage()
            await wake.initialize(ctx)
            await whitelist.initialize(ctx)
            example = make_event(text, 900, "100002" if group == "1" else recipient,
                                 recipient if group == "1" else "", [At(qq="8765432")] if mention == "1" else [])
            with patch.object(type(wake._umo_auto_name_recorder), "schedule"):
                await wake.process(example)
            example.continue_event()
            await whitelist.process(example)
            assert guard.allowed(example, rules) == (not example.is_stopped()), row
            result = "NOT_ALLOWED" if example.is_stopped() else "ALLOWED" if example.is_wake else "NOT_AWAKENED"
            assert result == expected, (row, result)
        quoted = make_event("你好", 901, prefix=[Reply(id=10, sender_id="8765432")])
        with patch.object(type(wake._umo_auto_name_recorder), "schedule"):
            await wake.process(quoted)
        assert quoted.is_wake

    # EventBus selects a profile by group and only then isolates the history by member.
    group_umo, member_umo = "qq:GroupMessage:200001", "qq:GroupMessage:100002_200001"
    router = UmopConfigRouter(None)
    router.umop_to_conf_id[group_umo] = "lighthouse"
    acm = AstrBotConfigManager(dict(cfg, platform_settings=settings), router, None)
    acm.abconf_data = {"lighthouse": {"name": "Group", "path": "group.json"}}
    profile = dict(cfg, platform_settings=dict(settings, unique_session=True), kb_names=["group-only"],
                   agent_runner={"runner_type": "local", "config": {"model": {"provider_id": "group-model"},
                                                                    "persona": {"persona_id": "Keeper"}}})
    acm.confs["lighthouse"] = profile
    context.astrbot_config_mgr = acm
    context.persona_manager = PersonaManager(None, acm)
    context.persona_manager.personas_v3 = [{"name": "Keeper"}]
    scheduler.ctx.astrbot_config, scheduler.ctx.astrbot_config_id = profile, "lighthouse"
    bus = EventBus(asyncio.Queue(), {"lighthouse": scheduler}, acm)
    group_calls = []
    providers = NS(inst_map={"group-model": object()}, acm=acm, provider_insts=[object()])

    async def check_effective_profile(event):
        await asyncio.sleep(0)
        umo = event.unified_msg_origin
        assert acm.get_conf(umo)["kb_names"] == ["group-only"]
        assert event.private_companion_persona_id == "Keeper"
        provider = ProviderManager._resolve_using_provider(providers, ProviderType.CHAT_COMPLETION, umo, None)
        assert provider is providers.inst_map["group-model"]
        group_calls.append(umo)

    scheduler._process_stages = check_effective_profile

    async def group_chat(mid, **kwargs):
        event = make_event("鲸语你好", mid, **kwargs)
        before = guard.event_key(event)
        bus._apply_session_isolation(event, profile)
        assert guard.event_key(event) == before
        await scheduler.execute(event)
        assert guard.CURRENT.get() is None

    with patch("astrbot.core.persona_mgr.sp", NS(get_async=AsyncMock(return_value={}))):
        await asyncio.gather(*(group_chat(105) for _ in range(100)), group_chat(105, sender="100003"))
        assert sorted(group_calls) == [member_umo, "qq:GroupMessage:100003_200001"]
        assert router.get_conf_id_for_umop(member_umo) is None
        assert router.umop_to_conf_id == {group_umo: "lighthouse"}
        await group_chat(106)
        assert len(group_calls) == 3
        for index, check in enumerate([SessionServiceManager.is_session_enabled, SessionServiceManager.is_llm_enabled_for_session]):
            for offset, disabled in enumerate([member_umo, group_umo]):
                check.side_effect = lambda umo: umo != disabled
                await group_chat(110 + 2 * index + offset)
            check.side_effect = None
        await group_chat(120, prefix=[At(qq="all")])
        await group_chat(121, prefix=[AtAll()])
        await group_chat(122, sender="8765432")
        settings["id_whitelist"] = ["qq:FriendMessage:100002"]
        await group_chat(123)
        settings["id_whitelist"] = ["200001"]
        router.umop_to_conf_id[member_umo] = "another"
        await group_chat(124)
        del router.umop_to_conf_id[member_umo]
        del acm.confs["lighthouse"]
        await group_chat(125)
        acm.confs["lighthouse"] = profile
        context.persona_manager.personas_v3.clear()
        await group_chat(126)
        assert len(group_calls) == 3, group_calls
    print(f"Verified {len(examples)} shared reply rules, isolated group profiles and session gates")
    print("Pinned engine and synthetic QQ + WebChat streams verified")


if __name__ == "__main__":
    patches = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else ROOT / "app/src/main/assets/runtime"
    sys.path[:0] = [str(Path(sys.argv[1]).resolve()), str(patches)]
    with tempfile.TemporaryDirectory() as folder, asyncio.Runner() as runner:
        os.environ["ASTRBOT_ROOT"] = str(Path(folder) / "astrbot")
        # Windows creates its internal socketpair via loopback when the loop starts.
        # Block connections for the entire engine import, setup and synthetic conversation.
        runner.get_loop()
        with patch.object(socket.socket, "connect", side_effect=AssertionError("outbound connection")):
            runner.run(asyncio.wait_for(verify(), timeout=60))
