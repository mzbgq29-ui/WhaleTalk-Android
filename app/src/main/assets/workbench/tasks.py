"""A single foreground job per workbench, with bounded output and cancellation."""
import asyncio
import contextlib
import json
import os
import signal
import tempfile
import time
import uuid


def _atomic_write_text(path, text):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False, mode="wb") as target:
        tmp = path.parent / target.name
        try:
            target.write(text.encode("utf-8"))
            target.flush()
            os.fsync(target.fileno())
            target.close()
            tmp.replace(path)
            fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
        finally:
            tmp.unlink(missing_ok=True)


class Tasks:
    def __init__(self, root):
        self.root = root
        self.workspace = root / "workspace"
        self.workspace.mkdir(parents=True, exist_ok=True)
        self.status = root / "status.json"
        self.active = None
        self.pending = None
        previous = self._read_status()
        if previous and previous.get("state") in ("运行中", "待确认"):
            job = previous.get("id")
            if isinstance(job, str) and job:
                self.record(job, "已中断")

    def _read_status(self):
        try:
            if not self.status.is_file() or self.status.is_symlink():
                return None
            data = json.loads(self.status.read_text(encoding="utf-8"))
            return data if isinstance(data, dict) else None
        except (OSError, ValueError):
            return None

    def record(self, job, state, letter_owner=None):
        record = {"id": job, "state": state, "updatedAtMs": int(time.time() * 1000)}
        if letter_owner:
            record["letterOwner"] = letter_owner
        _atomic_write_text(self.status, json.dumps(record, ensure_ascii=False))

    def is_writing_letter(self, owner):
        if self.active is None or self.active.done():
            return False
        record = self._read_status()
        return (record is not None and record.get("state") == "运行中"
                and record.get("letterOwner") == owner)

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
                job = ""
                if request.is_file() and not request.is_symlink():
                    with contextlib.suppress(OSError):
                        job = request.read_text(encoding="utf-8").strip()
                with contextlib.suppress(OSError):
                    request.unlink(missing_ok=True)
                status = self._read_status()
                if job and status and status.get("id") == job:
                    self.stop()
            if self.pending and time.monotonic() - self.pending[2] > 300:
                self.stop()

    async def run(self, command, job=None, *, timeout=120):
        return await self.run_operation(lambda: self.execute(command, timeout=timeout), job)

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

    async def execute(self, command, *, timeout=120):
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
            code = await asyncio.wait_for(collect(), timeout)
            state = f"已退出 ({code})"
        except asyncio.TimeoutError:
            state = "已超时"
        finally:
            try:
                with contextlib.suppress(ProcessLookupError, OSError):
                    os.killpg(proc.pid, signal.SIGKILL)
                if proc.returncode is None:
                    with contextlib.suppress(ProcessLookupError, OSError):
                        proc.kill()
                with contextlib.suppress(asyncio.TimeoutError, OSError):
                    await asyncio.wait_for(proc.wait(), timeout=2.0)
                # Bounded drain so a detached grandchild holding stdout cannot hang or OOM.
                if proc.stdout is not None:
                    with contextlib.suppress(asyncio.TimeoutError, OSError):
                        tail = await asyncio.wait_for(proc.stdout.read(12000), timeout=0.2)
                        if tail:
                            output.extend(tail)
                            del output[:-12000]
            finally:
                # Always close the pipe synchronously, even on repeated cancellation.
                transport = getattr(proc, "_transport", None)
                pipe = transport.get_pipe_transport(1) if transport is not None else None
                if pipe is not None:
                    pipe.close()
        return state + "\n" + output.decode(errors="replace"), state
