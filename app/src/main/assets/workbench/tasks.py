"""A single foreground job per workbench, with bounded output and cancellation."""
import asyncio
import contextlib
import json
import os
import signal
import time
import uuid


class Tasks:
    def __init__(self, root):
        self.root = root
        self.workspace = root / "workspace"
        self.workspace.mkdir(parents=True, exist_ok=True)
        self.status = root / "status.json"
        self.active = None
        self.pending = None
        if self.status.exists():
            previous = json.loads(self.status.read_text())
            if previous.get("state") in ("运行中", "待确认"):
                self.record(previous["id"], "已中断")

    def record(self, job, state, letter_owner=None):
        record = {"id": job, "state": state, "updatedAtMs": int(time.time() * 1000)}
        if letter_owner:
            record["letterOwner"] = letter_owner
        tmp = self.status.with_suffix(".tmp")
        tmp.write_text(json.dumps(record, ensure_ascii=False))
        tmp.replace(self.status)

    def is_writing_letter(self, owner):
        if self.active is None or self.active.done():
            return False
        try:
            record = json.loads(self.status.read_text())
            return (isinstance(record, dict) and record.get("state") == "运行中"
                    and record.get("letterOwner") == owner)
        except (OSError, ValueError):
            return False

    def stop(self):
        if self.active:
            self.active.cancel()
        elif self.pending:
            self.record(self.pending[0], "已取消")
            self.pending = None

    def propose(self, command, origin):
        if self.active or self.pending:
            return "已有任务。请先完成或停止它。"
        job = uuid.uuid4().hex[:12]
        self.pending = (job, origin, time.monotonic(), command)
        self.record(job, "待确认")
        return f"待运行的 Bash 命令。回复 /执行任务 {job} 后运行。\n{command}"

    async def watch(self):
        while True:
            await asyncio.sleep(0.4)
            request = self.root / "cancel"
            if request.exists():
                job = request.read_text().strip()
                request.unlink(missing_ok=True)
                if self.status.exists() and json.loads(self.status.read_text()).get("id") == job:
                    self.stop()
            if self.pending and time.monotonic() - self.pending[2] > 300:
                self.stop()

    async def run(self, command, job=None):
        return await self.run_operation(lambda: self.execute(command), job)

    async def run_operation(self, operation, job=None, *, letter_owner=None):
        if self.active or self.pending:
            return "已有任务。请先完成或停止它。"
        job = job or uuid.uuid4().hex[:12]
        self.record(job, "运行中", letter_owner)
        self.active = asyncio.create_task(operation())
        try:
            result, state = await self.active
        except asyncio.CancelledError:
            result = state = "已停止"
        except TimeoutError:
            result = state = "已超时"
        except OSError as exc:
            state = "启动失败"
            result = f"{state} ({exc.errno})"
        except Exception:
            self.record(job, "任务失败")
            raise
        finally:
            self.active = None
        self.record(job, state)
        return result

    async def execute(self, command):
        proc = await asyncio.create_subprocess_exec(
            "/bin/bash", "-c", command, cwd=self.workspace, start_new_session=True,
            stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.STDOUT)
        output = bytearray()

        async def collect():
            while chunk := await proc.stdout.read(4096):
                output.extend(chunk)
                del output[:-12000]
            return await proc.wait()

        try:
            code = await asyncio.wait_for(collect(), 120)
            state = f"已退出 ({code})"
        except asyncio.TimeoutError:
            state = "已超时"
        finally:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGKILL)
            # Drain remaining pipe data before waiting for a killed writer.
            await proc.stdout.read()
            await proc.wait()
        return state + "\n" + output.decode(errors="replace"), state
