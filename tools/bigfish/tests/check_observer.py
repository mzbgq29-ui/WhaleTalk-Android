#!/usr/bin/env python3
"""Small offline checks for the read-only Android connection observer."""
import ast
import asyncio
import importlib.util
import json
import sys
import tempfile
import types
from pathlib import Path
from unittest import mock


ROOT = Path(__file__).resolve().parents[3]
SOURCE = ROOT / "app/src/main/assets/observer/main.py"


def load_module():
    star = types.ModuleType("astrbot.api.star")
    star.Star = object
    api = types.ModuleType("astrbot.api")
    api.star = star
    astrbot = types.ModuleType("astrbot")
    astrbot.api = api
    sys.modules.update({"astrbot": astrbot, "astrbot.api": api, "astrbot.api.star": star})
    spec = importlib.util.spec_from_file_location("observer_under_test", SOURCE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_closed_flags_are_read_only_and_conservative():
    module = load_module()

    class Closed:
        closed = True

    class Open:
        closed = False

    class Unknown:
        @property
        def closed(self):
            raise RuntimeError("probe must not escape")

    assert module.websocket_closed(Closed()) is True
    assert module.websocket_closed(Open()) is False
    assert module.websocket_closed(Unknown()) is None


def test_observer_source_keeps_schema_and_no_socket_send_calls():
    tree = ast.parse(SOURCE.read_text(encoding="utf-8"))
    source = SOURCE.read_text(encoding="utf-8")
    assert '"schema": 1' in source
    assert not any(
        isinstance(node, ast.Call)
        and isinstance(node.func, ast.Attribute)
        and node.func.attr in {"send", "send_text", "send_bytes", "ping", "pong", "close"}
        for node in ast.walk(tree)
    )


def test_android_connection_observer_does_not_report_closed_sockets_as_live():
    module = load_module()

    class Socket:
        def __init__(self, closed):
            self.closed = closed

    class Platform:
        config = {
            "id": "qq", "type": "aiocqhttp", "enable": True,
            "ws_reverse_host": "127.0.0.1", "ws_reverse_port": 6199,
            "ws_reverse_token": "token",
        }

        def __init__(self, api, events):
            self.bot = types.SimpleNamespace(_wsr_api_clients=api, _wsr_event_clients=events)

    async def run_once():
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "onebot-observation.json"
            dead = Socket(True)
            uncertain_event = Socket(False)
            platform = Platform({"account": dead}, {dead, uncertain_event})
            observer = module.AndroidConnectionObserver()
            observer.nonce = "test-nonce"
            observer.context = types.SimpleNamespace(
                platform_manager=types.SimpleNamespace(get_insts=lambda: [platform])
            )

            async def stop_after_one_observation(_delay):
                raise asyncio.CancelledError()

            old_path = module.Path
            old_sleep = module.asyncio.sleep
            module.Path = lambda _path: target.parent
            module.asyncio.sleep = stop_after_one_observation
            try:
                try:
                    with mock.patch.object(module.importlib.metadata, "version", return_value="1.4.4"):
                        await observer.observe()
                except asyncio.CancelledError:
                    pass
            finally:
                module.Path = old_path
                module.asyncio.sleep = old_sleep

            value = json.loads(target.read_text(encoding="utf-8"))
            entry = value["adapters"][0]
            assert value["schema"] == 1
            assert entry["universal"] == []
            assert entry["partial"] is True

    asyncio.run(run_once())


def main():
    test_closed_flags_are_read_only_and_conservative()
    test_observer_source_keeps_schema_and_no_socket_send_calls()
    test_android_connection_observer_does_not_report_closed_sockets_as_live()
    print("observer checks: PASS")


if __name__ == "__main__":
    main()
