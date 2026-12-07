#!/usr/bin/env python3
"""Linux host fault injection for the native runners; stdlib + gcc only."""
import argparse
import contextlib
import ctypes
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[3]


def children(parent):
    result = []
    for entry in Path('/proc').iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            fields = (entry / 'stat').read_text().rsplit(')', 1)[1].split()
            if int(fields[1]) == parent:
                result.append(int(entry.name))
        except (OSError, ValueError, IndexError):
            pass
    return result


def cleanup_children():
    # This dedicated test process is a subreaper too: even an assertion against
    # a broken runner must not leave detached fixtures with the host's PID 1.
    deadline = time.monotonic() + 3
    while True:
        owned = children(os.getpid())
        for pid in owned:
            with contextlib.suppress(ProcessLookupError):
                os.kill(pid, signal.SIGKILL)
        while True:
            try:
                if os.waitpid(-1, os.WNOHANG)[0] == 0:
                    break
            except ChildProcessError:
                break
        if not children(os.getpid()):
            return
        if time.monotonic() >= deadline:
            raise AssertionError(f'Fixture cleanup left children: {owned}')
        time.sleep(0.02)


@contextlib.contextmanager
def run_fixture(binary, code, *arguments):
    process = subprocess.Popen(
        [str(binary), *arguments, sys.executable, '-B', '-c', code],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        bufsize=0,
    )
    os.set_blocking(process.stdin.fileno(), False)
    os.set_blocking(process.stdout.fileno(), False)
    try:
        yield process
    finally:
        try:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=2)
        finally:
            process.stdin.close()
            process.stdout.close()
            cleanup_children()


def frame(kind, payload=b''):
    return bytes([kind]) + len(payload).to_bytes(4, 'big') + payload


def exchange(process, data=b'', marker=b'\n', timeout=4, read_delay=0, require_sent=True):
    output = bytearray()
    sent = 0
    started = time.monotonic()
    while marker not in output:
        now = time.monotonic()
        if now - started >= timeout:
            raise AssertionError(f'Relay stalled: sent={sent}/{len(data)}, output={len(output)}, marker={marker!r}')
        readers = [process.stdout] if now - started >= read_delay else []
        writers = [process.stdin] if sent < len(data) else []
        readable, writable, _ = select.select(readers, writers, [], 0.02)
        if writable:
            try:
                sent += os.write(process.stdin.fileno(), data[sent:sent + 8192])
            except BlockingIOError:
                pass
        if readable:
            try:
                chunk = os.read(process.stdout.fileno(), 8192)
            except BlockingIOError:
                continue
            if not chunk:
                raise AssertionError(f'Runner closed before {marker!r}: {bytes(output[-512:])!r}')
            output.extend(chunk)
    if require_sent:
        assert sent == len(data), f'Unsent frame bytes: {len(data) - sent}'
    return bytes(output)


def wait_for(predicate, description, timeout=2):
    deadline = time.monotonic() + timeout
    while not predicate():
        if time.monotonic() >= deadline:
            raise AssertionError(description)
        time.sleep(0.02)


def terminal_duplex(binary, folder):
    del folder
    code = '''import os, tty
tty.setraw(0)
os.write(1, b'READY\\n')
for _ in range(128):
    block = b'O' * 8192
    while block:
        block = block[os.write(1, block):]
os.write(1, b'OUTPUT_DONE\\n')
received = bytearray()
while len(received) < 65536:
    received.extend(os.read(0, 65536 - len(received)))
assert received == b'I' * 65536
os.write(1, b'INPUT_DONE\\n')
raise SystemExit(23)
'''
    with run_fixture(binary, code, '80', '24') as process:
        exchange(process, marker=b'READY\n')
        # Fill both directions first, then drain stdout while finishing the
        # equivalent of a 64 KiB paste. The old blocking PTY write deadlocks.
        result = exchange(process, frame(0, b'I' * 8192) * 8,
                          marker=b'INPUT_DONE\n', read_delay=0.15)
        assert b'OUTPUT_DONE\n' in result
        assert process.wait(timeout=2) == 23
    # Slave shutdown can reject queued input before the last output has been
    # read. Drain through the PTY read-side EOF rather than dropping that tail.
    code = '''import os, tty
tty.setraw(0)
os.write(1, b'READY\\n')
for _ in range(128):
    block = b'O' * 8192
    while block:
        block = block[os.write(1, block):]
os.write(1, b'FINAL_OUTPUT\\n')
raise SystemExit(47)
'''
    with run_fixture(binary, code, '80', '24') as process:
        exchange(process, marker=b'READY\n')
        exchange(process, frame(0, b'I' * 8192) * 8,
                 marker=b'FINAL_OUTPUT\n', read_delay=0.15, require_sent=False)
        assert process.wait(timeout=2) == 47


def terminal_output_backpressure(binary, folder):
    resized = folder / 'resized'
    code = f'''import os, signal, tty
tty.setraw(0)
def resize(*_):
    size = os.get_terminal_size(0)
    with open({str(resized)!r}, 'w') as stream:
        stream.write(f'{{size.columns}}x{{size.lines}}')
signal.signal(signal.SIGWINCH, resize)
os.write(1, b'READY\\n')
while True:
    os.write(1, b'O' * 8192)
'''
    with run_fixture(binary, code, '80', '24') as process:
        exchange(process, marker=b'READY\n')
        time.sleep(0.2)
        # Leave stdout unread: a blocked UI reader cannot prevent control
        # frames or a stop signal from reaching the terminal runner.
        packet = frame(1, bytes([0, 111, 0, 37]))
        assert os.write(process.stdin.fileno(), packet) == len(packet)
        wait_for(lambda: resized.is_file() and resized.read_text() == '111x37',
                 'Resize stalled behind stdout backpressure')
        assert resized.read_text() == '111x37'
        started = time.monotonic()
        process.terminate()
        assert process.wait(timeout=1) == 128 + signal.SIGTERM
        assert time.monotonic() - started < 1


def terminal_protocol(binary, folder):
    del folder
    code = '''import os
os.write(1, b'READY\\n')
data = os.read(0, 1024)
size = os.get_terminal_size(0)
print(f'EOF={not data};SIZE={size.columns}x{size.lines}', flush=True)
raise SystemExit(29)
'''
    with run_fixture(binary, code, '80', '24') as process:
        exchange(process, marker=b'READY')
        packet = frame(0) + frame(1, bytes([0, 91, 0, 33])) + frame(2)
        result = exchange(process, packet, marker=b'EOF=True;SIZE=91x33')
        assert result
        assert process.wait(timeout=2) == 29
    with run_fixture(binary, code, '80', '24') as process:
        exchange(process, marker=b'READY')
        process.stdin.close()
        exchange(process, marker=b'EOF=True;SIZE=80x24')
        assert process.wait(timeout=2) == 29
    malformed = [frame(3), b'\0' + (8193).to_bytes(4, 'big'),
                 frame(1, bytes([0, 0, 0, 24])), b'\0\0']
    for packet in malformed:
        with run_fixture(binary, 'import time; time.sleep(30)', '80', '24') as process:
            assert os.write(process.stdin.fileno(), packet) == len(packet)
            process.stdin.close()
            assert process.wait(timeout=2) == 74


def adopted_zombies(binary, folder):
    del folder
    code = '''import os, sys
for batch in range(4):
    grandchildren = []
    for _ in range(8):
        reader, writer = os.pipe()
        intermediate = os.fork()
        if intermediate == 0:
            os.close(reader)
            grandchild = os.fork()
            if grandchild == 0:
                os._exit(0)
            os.write(writer, str(grandchild).encode())
            os._exit(0)
        os.close(writer)
        grandchildren.append(int(os.read(reader, 32)))
        os.close(reader)
        os.waitpid(intermediate, 0)
    print('BATCH ' + ','.join(map(str, grandchildren)), flush=True)
    assert sys.stdin.buffer.read(1) == b'x'
raise SystemExit(37)
'''
    with run_fixture(binary, code) as process:
        for _ in range(4):
            line = exchange(process)
            assert line.startswith(b'BATCH '), line
            pids = [int(pid) for pid in line.strip().removeprefix(b'BATCH ').split(b',')]
            wait_for(lambda: all(not Path(f'/proc/{pid}').exists() for pid in pids),
                     f'Exited adopted children were not reaped while root stayed alive: {pids}')
            assert process.poll() is None
            assert os.write(process.stdin.fileno(), b'x') == 1
        assert process.wait(timeout=3) == 37


def detached_cleanup(binary, folder):
    manifest = folder / 'detached-pids'
    code = f'''import os, signal, sys, time
manifest = {str(manifest)!r}
if os.fork() == 0:
    os.setsid()
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    with open(manifest, 'a') as stream:
        stream.write(str(os.getpid()) + '\\n')
    if os.fork() == 0:
        os.setsid()
        with open(manifest, 'a') as stream:
            stream.write(str(os.getpid()) + '\\n')
    while True:
        time.sleep(1)
deadline = time.monotonic() + 3
while not os.path.isfile(manifest) or len(open(manifest).readlines()) < 2:
    assert time.monotonic() < deadline
    time.sleep(0.01)
print('READY', flush=True)
assert sys.stdin.buffer.read(1) == b'x'
raise SystemExit(41)
'''
    with run_fixture(binary, code) as process:
        exchange(process, marker=b'READY')
        pids = [int(pid) for pid in manifest.read_text().splitlines()]
        assert os.write(process.stdin.fileno(), b'x') == 1
        assert process.wait(timeout=3) == 41
        wait_for(lambda: all(not Path(f'/proc/{pid}').exists() for pid in pids),
                 f'Detached generations survived runner cleanup: {pids}')


def stop_grace_and_status(binary, folder):
    flushed = folder / 'flushed'
    code = f'''import signal, time
def stop(*_):
    time.sleep(0.5)
    with open({str(flushed)!r}, 'w') as stream:
        stream.write('flushed')
    raise SystemExit(0)
signal.signal(signal.SIGTERM, stop)
print('READY', flush=True)
while True:
    time.sleep(1)
'''
    with run_fixture(binary, code) as process:
        exchange(process, marker=b'READY')
        started = time.monotonic()
        process.terminate()
        assert process.wait(timeout=3) == 128 + signal.SIGTERM
        assert flushed.read_text() == 'flushed'
        assert time.monotonic() - started >= 0.5
    for code, expected in [('raise SystemExit(53)', 53),
                           ('import os, signal; os.kill(os.getpid(), signal.SIGTERM)', 143)]:
        with run_fixture(binary, code) as process:
            assert process.wait(timeout=3) == expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--native-dir', type=Path, default=ROOT / 'native',
                        help='C source directory (also permits testing an earlier implementation)')
    args = parser.parse_args()
    if ctypes.CDLL(None, use_errno=True).prctl(36, 1, 0, 0, 0) != 0:  # PR_SET_CHILD_SUBREAPER
        raise OSError(ctypes.get_errno(), 'Could not isolate orphaned test fixtures')
    failures = []
    with tempfile.TemporaryDirectory(prefix='whaletalk-process-runners-') as temporary:
        folder = Path(temporary)
        binaries = {}
        for name in ('terminal_runner', 'process_runner'):
            binary = folder / name
            subprocess.run(['gcc', '-std=gnu11', '-Wall', '-Wextra', '-Werror',
                            str(args.native_dir / (name + '.c')), '-o', str(binary)], check=True)
            binaries[name] = binary
        tests = [('terminal_runner', terminal_duplex),
                 ('terminal_runner', terminal_output_backpressure),
                 ('terminal_runner', terminal_protocol),
                 ('process_runner', adopted_zombies),
                 ('process_runner', detached_cleanup),
                 ('process_runner', stop_grace_and_status)]
        for name, test in tests:
            try:
                test(binaries[name], folder)
                print(f'PASS {test.__name__}', flush=True)
            except (AssertionError, OSError, subprocess.TimeoutExpired) as error:
                failures.append(test.__name__)
                print(f'FAIL {test.__name__}: {error}', file=sys.stderr, flush=True)
            finally:
                cleanup_children()
    if failures:
        raise SystemExit(f'Runner fault injection failed: {", ".join(failures)}')
    print('Native runner fault injection: 6 checks passed; no fixture descendants left')


if __name__ == '__main__':
    main()
