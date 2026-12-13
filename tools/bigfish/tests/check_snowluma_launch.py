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
        if not calls:
            (launcher.DESKTOP / 'display-ready').write_text(env['WHALETALK_DISPLAY_TOKEN'])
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
        if not bridge_calls:
            assert (launcher.DESKTOP / 'display-ready').read_text() != env['WHALETALK_DISPLAY_TOKEN']
            (launcher.DESKTOP / 'display-ready').write_text(env['WHALETALK_DISPLAY_TOKEN'])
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
            patch.object(launcher, 'port_listening', side_effect=[False, True, False, True]), \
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
    bridge_status = json.loads((launcher.STATE / 'bridge-status.json').read_text())
    assert bridge_status['state'] == 'ready' and bridge_status['generation'] == 3
    print('Soft SnowLuma bridge restart, readiness ACK and crash isolation keep QQ alive: passed')

    # Real OS fault-injection 1 (H3): parent exits first while a child still holds a listening TCP socket.
    # stop_process() must still signal the entire process group and release the socket.
    import socket as _socket, subprocess as _subprocess, sys as _sys, time as _time
    port_file = folder / 'child_port.txt'
    holder_script = (
        "import os, socket, subprocess, sys, time\n"
        "s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\n"
        "s.bind(('127.0.0.1', 0)); s.listen(1)\n"
        f"open({str(port_file)!r}, 'w').write(str(s.getsockname()[1]))\n"
        "subprocess.Popen([sys.executable, '-c', 'import signal, time; signal.signal(signal.SIGTERM, lambda *_: None); time.sleep(30)'], pass_fds=(s.fileno(),))\n"
        "os._exit(0)\n"
    )
    holder = _subprocess.Popen([_sys.executable, '-c', holder_script], start_new_session=True)
    holder.wait(timeout=5)
    deadline = _time.monotonic() + 3
    while not port_file.is_file() and _time.monotonic() < deadline:
        _time.sleep(0.05)
    held_port = int(port_file.read_text().strip())
    assert launcher.port_listening(held_port), 'Expected surviving child to still hold listening port'
    launcher.stop_process(holder, timeout=0.4)
    assert not launcher.port_listening(held_port), 'stop_process leaked child listening socket after leader exited'
    print('Fault injection H3 (leader exits, child holds port -> group killed & port freed): passed')

    # Real OS fault-injection 2 (H4): wrapper (simulating dbus-run-session) exits immediately on SIGTERM,
    # while real grandchild (simulating QQ) flushes a file after 0.35s before exiting.
    flush_marker = folder / 'qq_flushed.txt'
    child_code = (
        "import signal, time\n"
        f"def flush(*_): time.sleep(0.35); open({str(flush_marker)!r}, 'w').write('flushed'); raise SystemExit(0)\n"
        "signal.signal(signal.SIGTERM, flush)\n"
        "time.sleep(30)\n"
    )
    wrapper_script = (
        "import os, signal, subprocess, sys, time\n"
        f"subprocess.Popen([sys.executable, '-c', {child_code!r}])\n"
        "signal.signal(signal.SIGTERM, lambda *_: os._exit(0))\n"
        "time.sleep(30)\n"
    )
    qq_sim = _subprocess.Popen([_sys.executable, '-c', wrapper_script], start_new_session=True)
    _time.sleep(0.25)
    launcher.active_qq = qq_sim
    launcher.active_snow = None
    launcher.active_desktop = None
    launcher.children.clear()
    launcher.children.append(qq_sim)
    launcher.shutdown_all()
    assert flush_marker.is_file() and flush_marker.read_text() == 'flushed', 'QQ grandchild was SIGKILLed before flushing!'
    print('Fault injection H4 (wrapper exits in 1ms, QQ grandchild still gets full flush window): passed')

    # Real OS fault-injection 3 (M2): desktop.sh bounded cleanup kills SIGTERM-ignoring helper instead of hanging.
    import re as _re
    desktop_src = (ROOT / 'app/src/main/assets/runtime/desktop/desktop.sh').read_text()
    fn_match = _re.search(r'(stop_pids_bounded\(\)\s*\{.*?\n\})', desktop_src, _re.S)
    assert fn_match, 'stop_pids_bounded not found in desktop.sh'
    stub_helper = _subprocess.Popen(
        ['/bin/bash', '-c',
         fn_match.group(1)
         + '\npython3 -c "import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(30)" &\n'
         + 'stub_pid=$!\n'
         + 'sleep 0.1\n'
         + 'stop_pids_bounded 5 "$stub_pid"\n'],
    )
    started_at = _time.monotonic()
    assert stub_helper.wait(timeout=5) == 0
    assert _time.monotonic() - started_at < 3.5
    print('Fault injection M2 (desktop.sh bounded cleanup kills SIGTERM-ignoring helper promptly): passed')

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
