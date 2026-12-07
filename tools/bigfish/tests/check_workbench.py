"""Offline regression checks for a managed foreground Linux task."""
import asyncio
import contextlib
import json
import os
from pathlib import Path
import signal
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "app/src/main/assets/workbench"))
from tasks import Tasks


async def check(root):
    jobs = Tasks(root)
    result = await jobs.run("echo fish > note.txt && cat note.txt")
    assert "已退出 (0)" in result and (jobs.workspace / "note.txt").read_text() == "fish\n"
    assert "已退出 (7)" in await jobs.run("exit 7")
    result = await jobs.run("head -c 40000 /dev/zero | tr '\\0' x")
    assert result.count("x") == 12000
    jobs.propose("ls", "test")
    assert jobs.pending and "已有任务" in await jobs.run("pwd")
    jobs.stop()
    watching = asyncio.create_task(jobs.watch())
    running = asyncio.create_task(jobs.run("sleep 30 & wait"))
    await asyncio.sleep(0.1)
    job = json.loads(jobs.status.read_text())["id"]
    (root / "cancel").write_text("earlier")
    await asyncio.sleep(0.5)
    assert not running.done()
    (root / "cancel").write_text(job)
    assert "已停止" in await asyncio.wait_for(running, 3)
    # Corrupted status.json must not kill watch() or Tasks.__init__().
    jobs.status.write_text("{corrupt", encoding="utf-8")
    (root / "cancel").write_text("anything")
    await asyncio.sleep(0.55)
    assert not watching.done(), "watch() crashed on corrupt status.json"
    watching.cancel()
    with contextlib.suppress(asyncio.CancelledError):
        await watching
    restored_corrupt = Tasks(root)
    assert restored_corrupt._read_status() is None
    jobs.record(job, "运行中")
    restored = Tasks(root)
    assert json.loads(restored.status.read_text())["state"] == "已中断"

    # A detached grandchild keeping stdout open must not hang timeout/cancel cleanup.
    pid_file = jobs.workspace / "detached.pid"
    started = time.monotonic()
    try:
        timed_out = await asyncio.wait_for(
            jobs.run(f"setsid sleep 15 & echo $! > {pid_file}; sleep 15", timeout=0.3),
            timeout=3.0,
        )
        assert "已超时" in timed_out
        assert time.monotonic() - started < 2.5
    finally:
        if pid_file.exists():
            with contextlib.suppress(OSError, ValueError):
                os.kill(int(pid_file.read_text().strip()), signal.SIGKILL)
            pid_file.unlink(missing_ok=True)

    # Repeated cancellation while a detached grandchild holds stdout must still close the pipe.
    try:
        cancel_task = asyncio.create_task(
            jobs.run(f"setsid sleep 15 & echo $! > {pid_file}; sleep 15", timeout=10.0)
        )
        await asyncio.sleep(0.15)
        jobs.stop()
        await asyncio.sleep(0.02)
        jobs.stop()
        stopped = await asyncio.wait_for(cancel_task, timeout=3.0)
        assert "已停止" in stopped
    finally:
        if pid_file.exists():
            with contextlib.suppress(OSError, ValueError):
                os.kill(int(pid_file.read_text().strip()), signal.SIGKILL)
            pid_file.unlink(missing_ok=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        asyncio.run(check(Path(tmp)))
    if "--tasks-only" not in sys.argv:
        from check_fish_letters import check_fish_letters
        asyncio.run(check_fish_letters())
        print("Workbench task and fish letter checks passed")
    else:
        print("Workbench task checks passed")
