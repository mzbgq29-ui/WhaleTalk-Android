"""Run a real pinned WebChat event through the manager guards, with no network or QQ login."""
import asyncio
import json
import os
import socket
import subprocess
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import AsyncMock, patch

ROOT = Path(__file__).resolve().parents[3]


async def verify_material(context, cfg, request, qq, bot):
    from astrbot.core.knowledge_base.kb_mgr import KnowledgeBaseManager
    from astrbot import api

    vector = [1., 0., 0., 0.]

    async def vectors(contents, **kwargs):
        return [vector for _ in contents]

    embedding = NS(get_dim=lambda: len(vector), get_embedding=AsyncMock(return_value=vector),
                   get_embeddings_batch=vectors)
    manager = KnowledgeBaseManager(NS(get_provider_by_id=AsyncMock(return_value=embedding)))
    await manager.initialize()
    context.kb_manager = manager
    options = {}
    query = "/鲸语 查资料 灯塔开放时间"

    async def ask():
        lines, trial = await request(query)
        assert len(lines) == 1 and not trial
        return lines[0]

    try:
        with patch.object(api.sp, "session_get", AsyncMock(return_value=options)):
            assert "没有绑定" in await ask()
            day, night = [await manager.create_kb(name, embedding_provider_id="test-embedding")
                          for name in ["甲资料库", "乙资料库"]]
            cfg["kb_names"] = [day.kb.kb_name]
            assert "没有已索引" in await ask()
            day.kb.embedding_provider_id = None
            assert "缺少嵌入模型" in await ask()
            day.kb.embedding_provider_id = "test-embedding"
            day.init_error = "路由不可用"
            assert "尚未就绪" in await ask()
            day.init_error = None
            day_doc = await day.upload_document("白天.txt", None, "txt", pre_chunked_text=["灯塔开放时间仅限白天。"])
            await night.upload_document("夜间.txt", None, "txt", pre_chunked_text=["灯塔开放时间仅限夜间。"])
            embedding.get_embedding.assert_not_awaited()
            before = bot.send_private_msg.await_count
            await qq(query, 61)
            assert bot.send_private_msg.await_count == before
            assert await request(query, _api_key_allow_admin_role=True) == ([], False)
            embedding.get_embedding.assert_not_awaited()
            result = await ask()
            assert "仅限白天" in result and "白天.txt · 第 1 段" in result and "夜间" not in result, result
            options["kb_ids"] = [night.kb.kb_id]
            result = await ask()
            assert "仅限夜间" in result and "夜间.txt · 第 1 段" in result and "白天" not in result, result
            assert embedding.get_embedding.await_count == 2
            options["kb_ids"] = []
            assert "没有绑定" in await ask()
            options["kb_ids"] = ["removed"]
            assert "找不到绑定" in await ask()
            options.clear()
            with patch.object(manager, "retrieve", AsyncMock(return_value=None)):
                assert "没有检索到" in await ask()
            assert embedding.get_embedding.await_count == 2
            retrieve = manager.retrieve
            day_hit = await retrieve(query="灯塔开放时间", kb_names=[day.kb.kb_name])

            async def switched(**kwargs):
                options["kb_ids"] = [night.kb.kb_id]
                return day_hit

            with patch.object(manager, "retrieve", switched):
                assert "已切换" in await ask()
                assert "来源与当前绑定不一致" in await ask()
            options.clear()

            async def deleted(**kwargs):
                await day.delete_document(day_doc.doc_id)
                return day_hit

            with patch.object(manager, "retrieve", deleted):
                result = await ask()
                assert "已删除" in result and "白天" not in result, result
            assert "没有已索引" in await ask()
            print("Verified actual FAISS/SQLite sources with session override, stale, deleted and unbound cases")
    finally:
        cfg.pop("kb_names", None)
        await manager.terminate()


async def verify_qq_socket(owner):
    """Drive a real reverse OneBot socket and all nine pipeline stages in memory."""
    from copy import deepcopy
    from unittest.mock import Mock

    from astrbot.core import astrbot_config, db_helper, sp
    from astrbot.core.astrbot_config_mgr import AstrBotConfigManager
    from astrbot.core.conversation_mgr import ConversationManager
    from astrbot.core.persona_mgr import PersonaManager
    from astrbot.core.pipeline.context import PipelineContext
    from astrbot.core.pipeline.scheduler import PipelineScheduler
    from astrbot.core.platform.sources.aiocqhttp.aiocqhttp_platform_adapter import AiocqhttpAdapter
    from astrbot.core.provider.entities import LLMResponse, ProviderMeta
    from astrbot.core.provider.manager import ProviderManager
    from astrbot.core.provider.provider import Provider
    from astrbot.core.star.context import Context
    from astrbot.core.umop_config_router import UmopConfigRouter

    bot_id = '3000000123'
    cfg = deepcopy(dict(astrbot_config))
    platform = dict(id='qq', type='aiocqhttp', enable=True, ws_reverse_host='127.0.0.1', ws_reverse_port=6199)
    cfg.update(admins_id=[owner], platform=[platform], wake_prefix=['鲸语', '/'])
    cfg['platform_settings'].update(enable_id_white_list=True, id_whitelist=[f'qq:FriendMessage:{owner}'],
                                    wl_ignore_admin_on_friend=True, ignore_bot_self_message=True)
    cfg['platform_settings']['segmented_reply'].update(enable=True, interval='0,0', only_llm_result=True)
    cfg['agent_runner']['config']['model']['provider_id'] = 'bigfish-chat'
    await db_helper.initialize()
    await sp.initialize()
    router = UmopConfigRouter(sp)
    await router.initialize()
    acm = AstrBotConfigManager(cfg, router, sp)
    await acm.initialize()
    personas = PersonaManager(db_helper, acm)
    await personas.initialize()
    providers = ProviderManager(acm, db_helper, personas)
    provider = Mock(spec=Provider)
    provider.provider_config = dict(id='bigfish-chat', type='openai_chat_completion', modalities=['text'])
    provider.get_model.return_value = 'offline'
    provider.meta.return_value = ProviderMeta('bigfish-chat', 'offline', 'openai_chat_completion')
    provider.text_chat = AsyncMock(return_value=LLMResponse(role='assistant', completion_text='你好呀。'))
    providers.inst_map['bigfish-chat'] = provider
    providers.provider_insts.append(provider)
    queue = asyncio.Queue()
    adapter = AiocqhttpAdapter(platform, cfg['platform_settings'], queue)
    context = Context(queue, cfg, db_helper, providers, NS(get_insts=lambda: [adapter]),
                      ConversationManager(db_helper), None, personas, acm, None, None)
    scheduler = PipelineScheduler(PipelineContext(cfg, NS(context=context), 'default'))
    await scheduler.initialize()
    headers = {'X-Client-Role': 'Universal', 'X-Self-ID': bot_id}
    client = adapter.bot.server_app.test_client()
    async with client.websocket('/ws', headers=headers) as ws:
        async def inbound(mid, text, sender=owner, temp_group=None):
            peer = dict(user_id=int(sender), nickname='好友')
            if temp_group is not None:
                peer['group_id'] = temp_group
            await ws.send_json(dict(post_type='message', message_type='private', sub_type='group' if temp_group is not None else 'friend',
                                    self_id=int(bot_id), user_id=int(sender), message_id=mid,
                                    sender=peer, raw_message=text,
                                    message=[dict(type='text', data=dict(text=text))]))
            return await asyncio.wait_for(queue.get(), 4)

        async def reply(event, temp_group=None):
            task = asyncio.create_task(scheduler.execute(event))
            try:
                action = await asyncio.wait_for(ws.receive_json(), 6)
                await ws.send_json(dict(status='ok', retcode=0, echo=action['echo'], data={'message_id': 76}))
                await asyncio.wait_for(task, 5)
            finally:
                if not task.done():
                    task.cancel()
                await task
            params = action['params']
            assert action['action'] == 'send_private_msg' and str(params['self_id']) == bot_id, action
            assert str(params['user_id']) == owner, action
            assert params.get('group_id') == temp_group, action
            return ''.join(part['data']['text'] for part in params['message'] if part['type'] == 'text')

        assert '书签' in await reply(await inbound(-128, '/鲸语 帮助'))
        answer = await reply(await inbound(129, '你好'))
        assert answer == '你好呀。', answer
        await scheduler.execute(await inbound(129, '你好'))
        await scheduler.execute(await inbound(130, '你好', '100009'))
        provider.text_chat.assert_awaited_once()
        print('Verified private QQ round trip through aiocqhttp, AstrBot, SQLite, model and receipt.', flush=True)

        # A brief loss between model completion and dispatch must not consume the reply.
        def disconnect(**kwargs):
            clients = adapter.bot._wsr_api_clients
            previous = clients.pop(bot_id)
            asyncio.get_running_loop().call_later(0.2, clients.__setitem__, bot_id, previous)
            return LLMResponse(role='assistant', completion_text='重新连上了。')

        provider.text_chat.side_effect = disconnect
        assert await reply(await inbound(131, '再问一次')) == '重新连上了。'
        provider.text_chat.side_effect = None
        assert provider.text_chat.await_count == 2
        print('Same-account recovery before the first send verified.', flush=True)
        assert await reply(await inbound(132, '你好', temp_group=200005), 200005) == '你好呀。'
        assert await reply(await inbound(133, '你好')) == '你好呀。'
        assert provider.text_chat.await_count == 4
        print('Temporary chat reply returned only to the original QQ conversation.', flush=True)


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
    from astrbot.core.agent.message import UserMessageSegment
    from astrbot.core.pipeline.process_stage.method.agent_sub_stages.internal import InternalAgentSubStage
    from astrbot.core.provider.entities import LLMResponse
    from astrbot.core.platform.sources.aiocqhttp.aiocqhttp_message_event import AiocqhttpMessageEvent
    from astrbot.core.platform import AstrBotMessage, MessageMember, MessageType, PlatformMetadata

    owner = "1234567"
    storage = Path(os.environ["ASTRBOT_ROOT"]).parent / "manager"
    storage.mkdir(exist_ok=True)
    (storage / "bigfish-setup.json").write_text(json.dumps({"owner": owner}))
    await verify_qq_socket(owner)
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
        bookmark = guard.CURRENT.get().continuation
        reply = LLMResponse(role="assistant", completion_text="测试模型正文",
                            tools_call_name=["unexpected"] if bookmark else [])
        messages = [UserMessageSegment(content=event.message_str)]
        runner = NS(provider=NS(text_chat=AsyncMock(return_value=reply), provider_config={"id": "bigfish-chat"}),
                    run_context=NS(context=NS(event=event), messages=messages), streaming=False,
                    _sanitize_contexts_for_provider=lambda messages: messages,
                    req=NS(session_id=event.session_id, conversation=None, extra_user_content_parts=[],
                           model="model", func_tool=object()),
                    request_max_retries=0, _abort_signal=None, _await_or_stop=lambda coro: coro)
        runner._func_tool_for_provider = lambda: ToolLoopAgentRunner._func_tool_for_provider(runner)
        responses = [r async for r in ToolLoopAgentRunner._iter_llm_responses(runner)]
        runner.provider.text_chat.assert_awaited_once()
        payload = runner.provider.text_chat.await_args.kwargs
        assert len(responses) == 1 and not responses[0].tools_call_name
        if bookmark:
            assert payload["func_tool"] is None and runner.req.func_tool is None
            assert messages == runner.run_context.messages and bookmark not in str(messages)
            assert bookmark not in event.message_str and bookmark not in str(event.get_messages())
            part = payload["contexts"][-1].content[-1]
            assert part._no_save and bookmark in part.text
            calls.append(part.text)
        else:
            assert payload["func_tool"] is not None
            calls.append(payload["contexts"][-1].content)
        await event.send(MessageChain().message(responses[0].completion_text))
        await InternalAgentSubStage._save_to_history(NS(), event, runner.req, responses[0], [], None)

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
    assert await request("/鲸语 接着 1") == (["测试模型正文"], False)
    hist.insert.assert_not_awaited()
    assert len(calls) == 1 and "灯塔｜钥匙" in calls[0]
    assert await request("继续") == (["测试模型正文"], True)
    assert calls[1] == "继续"
    assert await request("试聊", selected_model="other") == (["测试模型正文"], False)
    assert len(calls) == 3

    ws = object()
    bot = NS(send_private_msg=AsyncMock(return_value={"message_id": 987}),
             send_group_msg=AsyncMock(return_value={"message_id": 988}),
             _wsr_api_clients={8765432: ws}, _wsr_event_clients={ws})
    context.platform_manager.get_insts = lambda: [NS(config=cfg["platform"][0], bot=bot)]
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
    await qq("/鲸语 接着 1", 33)
    assert len(calls) == 4 and bot.send_private_msg.await_count == 3
    await request("/鲸语 记下 测试｜/执行任务 11")
    assert await request("/鲸语 接着 2") == (["测试模型正文"], False)
    assert len(calls) == 5 and "/执行任务 11" in calls[-1]
    assert "找不到" in (await request("/鲸语 接着 999"))[0][0] and len(calls) == 5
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

    async def diagnosis():
        count = bot.send_private_msg.await_count
        result, trial = await request("/鲸语 为什么没回")
        assert len(result) == 1 and not trial and bot.send_private_msg.await_count == count
        assert "另一条" not in result[0] and "敏感标记" not in result[0] and owner not in result[0]
        return result[0]

    assert "发送回执" in await diagnosis()
    bot._wsr_api_clients = {7777777: ws}
    assert "未观察到当前主人" in await diagnosis()
    bot._wsr_api_clients = {8765432: ws}
    assert "未观察到当前主人" in await diagnosis()
    scheduler._process_stages = AsyncMock()
    await qq("敏感标记", 34)
    assert "未唤醒" in await diagnosis()
    assert "未唤醒" in await diagnosis()
    SessionServiceManager.is_llm_enabled_for_session.return_value = False
    await qq("敏感标记", 35)
    assert "关闭回应" in await diagnosis()
    SessionServiceManager.is_llm_enabled_for_session.return_value = True
    cfg["platform_settings"] = dict(enable_id_white_list=True, id_whitelist=[])
    await qq("敏感标记", 36)
    assert "允许名单" in await diagnosis()
    del cfg["platform_settings"]

    async def limited(event):
        runner = NS(provider=NS(text_chat=AsyncMock(side_effect=RuntimeError("429 敏感标记")),
                                provider_config={"id": "bigfish-chat"}),
                    run_context=NS(context=NS(event=event), messages=[]), streaming=False,
                    _sanitize_contexts_for_provider=lambda messages: messages, _func_tool_for_provider=lambda: None,
                    req=NS(session_id=event.session_id, conversation=None, extra_user_content_parts=[], model="model"),
                    request_max_retries=0, _abort_signal=None, _await_or_stop=lambda coro: coro)
        try:
            await anext(ToolLoopAgentRunner._iter_llm_responses(runner))
        except RuntimeError:
            pass
        runner.provider.text_chat.assert_awaited_once()

    scheduler._process_stages = limited
    await qq("敏感标记", 37)
    assert "限流" in await diagnosis()

    async def parts(event):
        for text in ("第一段", "第二段", "第三段"):
            await event.send(MessageChain().message(text))

    scheduler._process_stages = parts
    bot.send_private_msg.reset_mock()
    bot.send_private_msg.side_effect = [{"message_id": 1}, {}, {"message_id": 3}]
    await qq("敏感标记", 38)
    await qq("敏感标记", 38)
    assert bot.send_private_msg.await_count == 2 and "回执未知" in await diagnosis()

    for i, revoke in enumerate(["owner", "channel", "session", "whitelist", "persona"]):
        def revoke_after_first(**kwargs):
            if revoke == "owner":
                cfg["admins_id"] = ["999999"]
            elif revoke == "channel":
                bot._wsr_api_clients = {7777777: ws}
            elif revoke == "session":
                SessionServiceManager.is_llm_enabled_for_session.return_value = False
            elif revoke == "whitelist":
                cfg["platform_settings"] = dict(enable_id_white_list=True, id_whitelist=[])
            else:
                context.persona_manager.resolve_selected_persona.return_value = ("other", {"name": "other"}, None, False)
            return {"message_id": 11}

        bot.send_private_msg.reset_mock()
        bot.send_private_msg.side_effect = revoke_after_first
        await qq("敏感标记", 40 + i)
        assert bot.send_private_msg.await_count == 1, revoke
        cfg["admins_id"] = [owner]
        cfg.pop("platform_settings", None)
        bot._wsr_api_clients = {8765432: ws}
        SessionServiceManager.is_llm_enabled_for_session.return_value = True
        context.persona_manager.resolve_selected_persona.return_value = ("default", {}, None, False)
    bot.send_private_msg.side_effect = None
    assert len(calls) == 5

    # Load the same real engine request that feeds the model while changing the
    # selected role, model, robot and active conversation independently.
    from astrbot.core import astr_main_agent
    from astrbot.core.conversation_mgr import ConversationManager
    origin = f"qq:FriendMessage:{owner}"
    records = {}

    async def create(user_id, platform_id, content, title, persona_id):
        cid = str(len(records) + 1)
        records[cid] = NS(conversation_id=cid, platform_id=platform_id, user_id=user_id, content=content,
                          persona_id=persona_id, title=title, created_at=None, updated_at=None, token_usage=0)
        return records[cid]

    async def get_record(cid):
        return records.get(cid)

    cm = ConversationManager(NS(create_conversation=create, get_conversation_by_id=get_record))
    context.conversation_manager = cm
    captured = []

    async def capture(event):
        req, _ = await astr_main_agent.collect_initial_request(
            event, context, astr_main_agent.MainAgentBuildConfig(tool_call_timeout=30))
        captured.append((req.conversation.cid, req.contexts))

    scheduler._process_stages = capture
    with patch("astrbot.core.conversation_mgr.sp", NS(session_get=AsyncMock(return_value=None), session_put=AsyncMock())):
        await cm.new_conversation(origin, "qq", content=[{"role": "user", "content": "legacy"}])
        await qq("/鲸语 查看 1", 50)
        assert len(records) == 1 and await cm.get_curr_conversation_id(origin) == "1"
        await qq("现在", 51)
        assert captured[-1] == ("2", []) and records["1"].content[0]["content"] == "legacy"
        records["2"].content = [{"role": "user", "content": "only A"}]
        cfg["agent_runner"]["config"]["model"]["provider_id"] = "another-model"
        await qq("换模型", 52)
        assert captured[-1] == ("2", records["2"].content)
        context.persona_manager.resolve_selected_persona.return_value = ("B", {"name": "B"}, None, False)
        await qq("/鲸语 查看 1", 53)
        assert "找不到" in str(bot.send_private_msg.await_args) and len(records) == 2
        await qq("换角色", 54)
        assert captured[-1] == ("3", [])
        records["3"].content = [{"role": "user", "content": "only B"}]
        event = make_event("换机器人", 55, sender=owner, group="")
        event.message_obj.self_id = "7777777"
        event.message_obj.raw_message["self_id"] = 7777777
        bot._wsr_api_clients = {7777777: ws}
        await scheduler.execute(event)
        assert captured[-1] == ("4", []) and records["3"].content[0]["content"] == "only B"
        bot._wsr_api_clients = {8765432: ws}
        cfg["agent_runner"]["config"]["model"]["provider_id"] = "bigfish-chat"
        context.persona_manager.resolve_selected_persona.return_value = ("default", {}, None, False)
        await qq("/鲸语 查看 1", 56)
        assert "另一条" in str(bot.send_private_msg.await_args) and len(records) == 4
        await cm._trigger_session_deleted(origin)
        await qq("/鲸语 查看 1", 57)
        assert "找不到" in str(bot.send_private_msg.await_args)
    context.conversation_manager = NS(get_curr_conversation_id=AsyncMock(return_value=None))

    before = hist.insert.await_count
    await verify_material(context, cfg, request, qq, bot)
    assert hist.insert.await_count == before and len(calls) == 5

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
    from astrbot.core import db_helper, sp
    await sp.close()
    await db_helper.engine.dispose()
    print("Pinned engine and synthetic QQ + WebChat streams verified")


def run_engine_check(engine, patches, folder):
    sys.path[:0] = [str(Path(engine).resolve()), str(Path(patches).resolve())]
    os.environ["ASTRBOT_ROOT"] = str(Path(folder) / "astrbot")
    with asyncio.Runner() as runner:
        # Windows creates its internal socketpair via loopback when the loop starts.
        # Block connections for the entire engine import, setup and synthetic conversation.
        runner.get_loop()
        with patch.object(socket.socket, "connect", side_effect=AssertionError("outbound connection")):
            runner.run(asyncio.wait_for(verify(), timeout=60))


if __name__ == "__main__":
    if sys.argv[1] == "--worker":
        run_engine_check(*sys.argv[2:])
    else:
        # The engine keeps process-wide file handles, including SQLite and log files.
        # Let Windows release them on worker exit before deleting the test directory.
        patches = sys.argv[2] if len(sys.argv) > 2 else ROOT / "app/src/main/assets/runtime"
        with tempfile.TemporaryDirectory() as folder:
            result = subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", __file__,
                                     "--worker", sys.argv[1], str(patches), folder], timeout=150)
        sys.exit(result.returncode)
