#!/usr/bin/env python3
"""Check QQ/SnowLuma launch environments and existing account-home selection."""
from pathlib import Path
from unittest.mock import patch
from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
import json
import os
import stat
import tempfile
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location('snow_launch', ROOT / 'app/src/main/assets/runtime/bigfish_snowluma.py')
launcher = importlib.util.module_from_spec(spec)
spec.loader.exec_module(launcher)

with tempfile.TemporaryDirectory(prefix='bigfish-snow-launch-') as temporary:
    folder = Path(temporary)
    launcher.ROOT = folder / 'extensions/snowluma'
    launcher.DESKTOP = folder / 'extensions/desktop'
    launcher.STATE = folder / 'persistent/snowluma'
    launcher.RUNTIME = launcher.ROOT / 'runtime'
    launcher.ROOT.mkdir(parents=True)
    launcher.STATE.mkdir(parents=True)
    (launcher.STATE / 'manager.json').write_text(json.dumps({'port': 6099}))
    (launcher.STATE / 'bootstrap-password').write_text('fixture-password')
    qq = launcher.DESKTOP / 'qq/opt/QQ'
    (qq / 'resources/app').mkdir(parents=True)
    pinned_version = '3.2.35-54395'
    archive_sha = 'f' * 64
    (launcher.DESKTOP / 'sources.json').write_text(json.dumps({'qq': {'version': pinned_version, 'sha256': archive_sha}}))
    (launcher.DESKTOP / 'qq.json').write_text(json.dumps({'schemaVersion': 1, 'version': pinned_version, 'archiveSHA256': archive_sha}))
    (qq / 'resources/app/package.json').write_text(json.dumps({
        'version': pinned_version, 'main': './application.asar/app_launcher/index.js',
    }))
    (qq / 'qq').touch()
    (qq / 'resources/app/wrapper.node').touch()
    qq_config = folder / 'persistent/home/.config/QQ/versions/config.json'
    qq_config.parent.mkdir(parents=True)
    previous = {'curVersion': 'hot-updated', 'currentVersion': 'hot-updated', 'onErrorVersions': ['older']}
    qq_config.write_text(json.dumps(previous))
    backup_time = 2_000_000_000 * 10**9
    calls = []

    def launch(arguments, env=None, cwd=None):
        calls.append((arguments, env, cwd))
        directory = Path(env['SNOWLUMA_HOOK_RUNTIME_DIR'])
        assert directory == launcher.ROOT.parent.parent / 'sl-ipc'
        assert directory.is_dir() and stat.S_IMODE(directory.stat().st_mode) == 0o700
        assert env['XDG_RUNTIME_DIR'] == str(directory)
        if len(calls) == 3:
            launcher.stopping = True
        return SimpleNamespace(poll=lambda: None)

    with patch.object(launcher, 'launch', launch), \
            patch.object(launcher.signal, 'signal'), \
            patch.object(launcher.subprocess, 'run', return_value=SimpleNamespace(returncode=0)), \
            patch.object(launcher.time, 'time_ns', return_value=backup_time - 10**9), \
            patch.dict(os.environ, {'XDG_RUNTIME_DIR': '/unrelated-runtime', 'SNOWLUMA_HOOK_RUNTIME_DIR': '/unrelated-hook'}):
        assert launcher.main() == 0
    assert len(calls) == 3
    snow_env, qq_env = calls[1][1], calls[2][1]
    assert snow_env['SNOWLUMA_HOOK_AUTOLOAD'] == '0'
    assert snow_env['SNOWLUMA_WEBUI_HOST'] == '127.0.0.1'
    assert qq_env['HOME'] == str(folder / 'persistent/home')
    assert qq_env['ASTRBOT_COMPAT_SELF_MEMORY'] == '1'
    assert '--password-store=basic' in calls[2][0]
    assert calls[2][2] == qq
    assert json.loads(qq_config.read_text()) == {
        'curVersion': pinned_version, 'currentVersion': pinned_version, 'onErrorVersions': ['older', 'hot-updated'],
    }
    [original] = qq_config.parent.glob('config.json.whaletalk-backup-*')
    assert json.loads(original.read_text()) == previous
    profile = json.loads((launcher.ROOT / 'compat-profile.json').read_text())
    assert profile['symbol'] == 'snowluma_linux_hook_start_dynamic'
    assert profile['waitModule'] == 'wrapper.node' and profile['delayMs'] == 5000
    print('Pinned QQ package, hot-update recovery, basic password store, private IPC and existing account HOME: passed')

    # Verify soft SnowLuma bridge restart keeps QQ process alive and preserves shutdown order.
    launcher.stopping = False
    launcher.children.clear()
    bridge_calls = []

    class FakeProc:
        def __init__(self, name):
            self.name = name
            self.returncode = None
            self.pid = None
            self.stopped = False

        def poll(self):
            return self.returncode

    def fake_launch(arguments, env=None, cwd=None):
        proc = FakeProc(f'proc-{len(bridge_calls)}')
        bridge_calls.append((arguments, proc))
        launcher.children.append(proc)
        return proc

    def fake_stop_process(proc, timeout=5.0):
        proc.stopped = True
        proc.returncode = 0

    sleep_ticks = [0]
    clock = [1000.0]

    def fake_sleep(seconds):
        clock[0] += seconds
        sleep_ticks[0] += 1
        if sleep_ticks[0] == 1:
            (launcher.STATE / 'restart-bridge.req').write_text('1')
        elif sleep_ticks[0] == 2:
            # Simulate an unexpected SnowLuma bridge crash while QQ stays alive.
            bridge_calls[3][1].returncode = 137
        elif len(bridge_calls) >= 5 or sleep_ticks[0] >= 30:
            launcher.stopping = True

    with patch.object(launcher, 'launch', fake_launch), \
            patch.object(launcher, 'stop_process', fake_stop_process), \
            patch.object(launcher.signal, 'signal'), \
            patch.object(launcher.subprocess, 'run', return_value=SimpleNamespace(returncode=0)), \
            patch.object(launcher.time, 'monotonic', side_effect=lambda: clock[0]), \
            patch.object(launcher.time, 'sleep', fake_sleep):
        assert launcher.main() == 0
    assert len(bridge_calls) == 5, f'Expected desktop + snow + qq + 2 bridge restarts, got {len(bridge_calls)}'
    desktop_proc, snow_proc_1, qq_proc, snow_proc_2, snow_proc_3 = [p for _, p in bridge_calls]
    assert not qq_proc.stopped and qq_proc.returncode is None
    assert snow_proc_1.stopped and snow_proc_2.stopped
    assert launcher.children == [desktop_proc, snow_proc_3, qq_proc]
    assert not (launcher.STATE / 'restart-bridge.req').exists()
    print('Soft SnowLuma bridge restart and crash isolation keep QQ alive: passed')

    home = folder / 'persistent/home'
    qq_config.write_text('{broken')
    warnings = io.StringIO()
    with redirect_stderr(warnings):
        launcher.isolate_hot_update(home, pinned_version, enabled=True)
    [corrupt] = qq_config.parent.glob('config.json.corrupt-*')
    assert corrupt.read_text() == '{broken'
    assert corrupt.name in warnings.getvalue() and 'warning' in warnings.getvalue()
    assert json.loads(qq_config.read_text()) == {'curVersion': pinned_version, 'onErrorVersions': []}
    print('Corrupt QQ version config preserved and replaced with pinned defaults: passed')

    partially_pinned = {'curVersion': pinned_version, 'currentVersion': 'hot-updated', 'onErrorVersions': ['hot-updated']}
    qq_config.write_text(json.dumps(partially_pinned))
    with patch.object(launcher.time, 'time_ns', return_value=backup_time - 1):
        launcher.isolate_hot_update(home, pinned_version, enabled=True)
    assert json.loads(qq_config.read_text()) == dict(partially_pinned, currentVersion=pinned_version)

    old = qq_config.with_name('config.json.whaletalk-backup-1999999999')
    old.write_text('{}')
    newer = qq_config.with_name('config.json.whaletalk-backup-2000000001000')
    newer.write_text('{}')
    with redirect_stdout(io.StringIO()):
        for i in range(7):
            config = {'currentVersion': f'hot-update-{i}', 'onErrorVersions': []}
            qq_config.write_text(json.dumps(config))
            with patch.object(launcher.time, 'time_ns', return_value=backup_time + i):
                launcher.isolate_hot_update(home, pinned_version, enabled=True)
            assert json.loads(qq_config.read_text()) == {
                'curVersion': pinned_version, 'currentVersion': pinned_version,
                'onErrorVersions': [f'hot-update-{i}'],
            }
    backups = sorted(qq_config.parent.glob('config.json.whaletalk-backup-*'))
    assert len(backups) == 5 and newer in backups and old not in backups and original not in backups
    assert [json.loads(backup.read_text())['currentVersion'] for backup in backups if backup != newer] == [
        f'hot-update-{i}' for i in range(3, 7)
    ]
    assert corrupt.is_file()
    print('QQ currentVersion normalized and five newest hot-update backups retained: passed')
