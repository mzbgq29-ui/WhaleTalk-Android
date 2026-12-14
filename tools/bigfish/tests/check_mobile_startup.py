"""Use the pinned SQL and personality managers, without a provider or a QQ account."""
import asyncio
from importlib.machinery import SourceFileLoader
import json
import os
from pathlib import Path
import socket
import sys
import tempfile
import typing
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]


def verify_fallback(folder, engine, imports):
    assert imports.install('4.29.4', engine) is None
    name = imports._ENTITIES
    location = folder.joinpath(*name.split('.')).with_suffix('.py')
    location.parent.mkdir(parents=True)
    location.write_text('edited = True')
    for root in (engine, folder):  # wrong origin, then right origin but edited file
        finder = imports._MobileImports(root)
        spec = finder.find_spec(name, [str(location.parent)])
        assert type(spec.loader) is SourceFileLoader and not finder.applied
        assert spec.loader.get_source(name) == 'edited = True'


def verify_late_imports(finder):
    from astrbot.core.provider import entities
    from astrbot.core.pipeline.process_stage.method.agent_sub_stages import third_party

    assert set(finder.applied) == {entities.__name__, third_party.__name__}
    assert finder not in sys.meta_path
    for package in ('anthropic', 'google.genai', 'dashscope'):
        assert package not in sys.modules, package
    assert {'GenerateContentResponse', 'AnthropicMessage'} <= set(entities.__all__)
    assert 'DashscopeAgentRunner' in dir(third_party)
    raw = typing.get_type_hints(entities.LLMResponse)['raw_completion']
    assert typing.get_type_hints(entities.LLMResponse.__init__)['raw_completion'] == raw
    from anthropic.types import Message
    from google.genai.types import GenerateContentResponse
    assert {Message, GenerateContentResponse} <= set(typing.get_args(raw))
    assert entities.AnthropicMessage is Message and entities.GenerateContentResponse is GenerateContentResponse
    from astrbot.core.pipeline.process_stage.method.agent_sub_stages.third_party import DashscopeAgentRunner
    from astrbot.core.agent.runners.dashscope import dashscope_agent_runner
    assert DashscopeAgentRunner is dashscope_agent_runner.DashscopeAgentRunner
    print('Verified lazy SDK imports, type annotations and unmodified fallback loader.')


async def verify(folder):
    import runtime_bootstrap
    runtime_bootstrap.initialize_runtime_bootstrap()
    from astrbot import __version__
    import mobile_imports
    engine = Path(sys.argv[1]).resolve()
    verify_fallback(folder, engine, mobile_imports)
    finder = mobile_imports.install(__version__, engine)
    from astrbot.core import core_lifecycle
    from astrbot.core.db.sqlite import SQLiteDatabase
    from astrbot.core.persona_mgr import PersonaManager
    from astrbot.core.config.astrbot_config import AstrBotConfig
    from initial_persona import install

    assert core_lifecycle.migra.__module__ == "astrbot.core.utils.migra_helper"
    verify_late_imports(finder)
    catalog = json.loads((ROOT / 'app/src/main/assets/personas/catalog.json').read_text())
    preset = next(p for p in catalog['items'] if p['id'] == 'blue-whale')
    target = '安卓预设·' + preset['name']
    request = folder / 'initial-persona.json'
    record = dict(nonce='first-launch', id=target, prompt=preset['prompt'])
    request.write_text(json.dumps(record, ensure_ascii=False))
    path = folder / 'cmd_config.json'
    path.write_text(json.dumps(dict(config_version=5, agent_runner=dict(runner_type='local',
        config=dict(persona=dict(persona_id=target), model=dict(provider_id='bigfish-chat'))))))
    config = SimpleNamespace(default_conf=AstrBotConfig(config_path=str(path)))
    db = SQLiteDatabase(str(folder / 'data_v4.db'))
    try:
        await db.initialize()
        try:
            await install(db, config, 'other', request)
        except ValueError:
            pass
        else:
            raise AssertionError('stale first-run record accepted')
        assert await db.get_persona_by_id(target) is None
        await install(db, config, 'first-launch', request)
        request.write_text(json.dumps(dict(record, prompt='must not overwrite')))
        await install(db, config, 'first-launch', request)
        manager = PersonaManager(db, config)
        await manager.initialize()
        assert manager.default_persona == target
        assert (await manager.get_persona(target)).system_prompt == preset['prompt']
        assert len([p for p in manager.personas if p.persona_id == target]) == 1
        assert await manager.get_persona('default')
        print('First-run persona selected during first engine startup. Stale records refused. Existing persona retained.')
    finally:
        await db.engine.dispose()


if __name__ == '__main__':
    sys.path[:0] = [str(Path(sys.argv[1]).resolve()), str(ROOT / 'app/src/main/assets/runtime')]
    with tempfile.TemporaryDirectory() as directory, asyncio.Runner() as runner:
        os.environ['ASTRBOT_ROOT'] = str(Path(directory) / 'astrbot')
        runner.get_loop()
        with patch.object(socket.socket, 'connect', side_effect=AssertionError('outbound connection')):
            runner.run(asyncio.wait_for(verify(Path(directory)), timeout=60))
