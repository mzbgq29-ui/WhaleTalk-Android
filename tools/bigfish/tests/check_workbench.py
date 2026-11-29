"""Offline regression checks for a managed foreground Linux task."""
import asyncio
import contextlib
import json
from pathlib import Path
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "app/src/main/assets/workbench"))
from tasks import Tasks
from check_fish_letters import check_fish_letters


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
    watching.cancel()
    with contextlib.suppress(asyncio.CancelledError):
        await watching
    jobs.record(job, "运行中")
    restored = Tasks(root)
    assert json.loads(restored.status.read_text())["state"] == "已中断"


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        asyncio.run(check(Path(tmp)))
    asyncio.run(check_fish_letters())
    print("Workbench task and fish letter checks passed")
