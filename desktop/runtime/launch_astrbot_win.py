"""Windows AstrBot launch adapter; imports the repository's shared guards unchanged.

All application paths are supplied by the desktop supervisor. Importing this module
has no side effects: the mutex, runtime imports and process launch live in main().
"""
from __future__ import annotations

import ctypes
from ctypes import wintypes
from dataclasses import dataclass
import functools
import hashlib
import importlib
import importlib.util
import inspect
import json
import os
from pathlib import Path
import runpy
import sys
import tempfile
import threading
import uuid


class InstanceBlocked(RuntimeError):
    """Another launch adapter owns the same AstrBot data directory."""


@dataclass(frozen=True)
class RuntimePaths:
    astrbot: Path
    manager: Path
    patches: Path
    nonce: str

    @classmethod
    def from_environment(cls, environment=None):
        env = os.environ if environment is None else environment
        values = {}
        for field, variable in (("astrbot", "WHALETALK_ASTRBOT_DIR"),
                                ("manager", "WHALETALK_MANAGER_DIR"),
                                ("patches", "WHALETALK_PATCHES_DIR")):
            raw = env.get(variable, "")
            if not raw.strip() or "\x00" in raw:
                raise ValueError(f"{variable} must contain an application directory")
            values[field] = Path(raw).expanduser().resolve()
        nonce = env.get("ASTRBOT_MANAGER_OBSERVATION_NONCE", "")
        if not nonce.strip() or "\x00" in nonce:
            raise ValueError("ASTRBOT_MANAGER_OBSERVATION_NONCE is required")
        if not (values["astrbot"] / "main.py").is_file():
            raise FileNotFoundError("AstrBot main.py is missing")
        for name in ("log_limits", "managed_restart", "whaletalk_chat", "whaletalk_runtime_patches"):
            if not (values["patches"] / f"{name}.py").is_file():
                raise FileNotFoundError(f"Shared runtime module is missing: {name}")
        values["manager"].mkdir(parents=True, exist_ok=True)
        return cls(**values, nonce=nonce)

    def inject(self):
        """Put the application first and shared helpers second, using resolved paths."""
        roots = [str(self.astrbot), str(self.patches)]
        sys.path[:] = roots + [entry for entry in sys.path if entry not in roots]
        os.environ.update({"WHALETALK_ASTRBOT_DIR": str(self.astrbot),
                           "WHALETALK_MANAGER_DIR": str(self.manager),
                           "WHALETALK_PATCHES_DIR": str(self.patches),
                           "ASTRBOT_MANAGER_OBSERVATION_NONCE": self.nonce})


class AstrBotInstance:
    """Owned Win32 named mutex; flock is used only by non-Windows test hosts.

    The POSIX lock file is never unlinked: unlinking an advisory lock file permits
    a third process to lock a different inode while another owner is still alive.
    """
    def __init__(self, directory, *, kernel32=None, platform=None):
        self.directory = Path(directory).resolve()
        canonical = os.path.normcase(str(self.directory))
        self.name = "Local\\WhaleTalk.AstrBot." + hashlib.sha256(canonical.encode("utf-8")).hexdigest()
        self.platform = os.name if platform is None else platform
        self.kernel32 = kernel32
        self.handle = None
        self.stream = None

    def acquire(self):
        if self.handle is not None or self.stream is not None:
            raise RuntimeError("Instance lock is already acquired")
        if self.platform == "nt":
            kernel = self.kernel32
            use_ctypes_last_error = kernel is None
            if kernel is None:
                kernel = ctypes.WinDLL("kernel32", use_last_error=True)
                kernel.CreateMutexW.argtypes = [ctypes.c_void_p, wintypes.BOOL, wintypes.LPCWSTR]
                kernel.CreateMutexW.restype = wintypes.HANDLE
                kernel.CloseHandle.argtypes = [wintypes.HANDLE]
                kernel.CloseHandle.restype = wintypes.BOOL
                ctypes.set_last_error(0)
            handle = kernel.CreateMutexW(None, False, self.name)
            error = ctypes.get_last_error() if use_ctypes_last_error else kernel.GetLastError()
            if not handle:
                raise OSError(error, "CreateMutexW failed")
            if error == 183:  # ERROR_ALREADY_EXISTS; close our reference, not the owner.
                kernel.CloseHandle(handle)
                raise InstanceBlocked("AstrBot is already running for this directory")
            self.kernel32, self.handle = kernel, handle
        else:
            import fcntl  # Deliberately never imported on Windows.
            self.directory.mkdir(parents=True, exist_ok=True)
            stream = (self.directory / ".astrbot-instance.lock").open("a+b")
            try:
                fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                stream.close()
                raise InstanceBlocked("AstrBot is already running for this directory") from error
            except BaseException:
                stream.close()
                raise
            self.stream = stream
        return self

    def close(self):
        if self.handle is not None:
            handle, self.handle = self.handle, None
            self.kernel32.CloseHandle(handle)
        if self.stream is not None:
            self.stream.close()
            self.stream = None

    def __enter__(self):
        return self.acquire()

    def __exit__(self, *_exc):
        self.close()


def atomic_json(path, value):
    """Durably write one complete UTF-8 JSON record beside its destination."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", newline="\n",
                                         dir=path.parent, prefix=f".{path.name}.",
                                         suffix=".tmp", delete=False) as stream:
            temporary = Path(stream.name)
            json.dump(value, stream, ensure_ascii=False, separators=(",", ":"))
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


class StartupRecord:
    def __init__(self, paths):
        self.path = paths.manager / "astrbot-startup.json"
        self.value = {"schema": 1, "nonce": paths.nonce, "migration": "pending",
                      "version": "", "logPolicy": "pending", "restartPolicy": "pending",
                      "runtimePatches": {}, "launchId": uuid.uuid4().hex}
        self.lock = threading.RLock()

    def write(self, phase, version=None):
        with self.lock:
            self.value["migration"] = phase
            if version is not None:
                self.value["version"] = version
            atomic_json(self.path, self.value)


def load_shared_modules(directory):
    """Load exactly the selected shared files, never a same-named ambient module."""
    modules = {}
    for name in ("log_limits", "managed_restart", "whaletalk_chat", "whaletalk_runtime_patches"):
        source = (Path(directory) / f"{name}.py").resolve(strict=True)
        existing = sys.modules.get(name)
        if existing is not None and Path(getattr(existing, "__file__", "")).resolve() == source:
            modules[name] = existing
            continue
        spec = importlib.util.spec_from_file_location(name, source)
        if spec is None or spec.loader is None:
            raise ImportError(f"Cannot load shared module: {name}")
        module = importlib.util.module_from_spec(spec)
        previous = sys.modules.get(name)
        sys.modules[name] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            if previous is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = previous
            raise
        modules[name] = module
    return modules


def adapt_windows_restart(process_restart, main_path, bridge_path):
    """Retain shared restart cleanup and adapt its Android-only argv path match."""
    original = getattr(process_restart, "_build_restart_argv", None)
    if not callable(original) or tuple(inspect.signature(original).parameters) != ("executable",):
        return "unsupported"
    if getattr(original, "_whaletalk_windows_entrypoint", False):
        return "managed"
    main_path, bridge_path = Path(main_path).resolve(), Path(bridge_path).resolve()

    @functools.wraps(original)
    def managed(executable):
        arguments = original(executable)
        if isinstance(arguments, list) and len(arguments) >= 2 and arguments[0] == executable:
            candidate = arguments[1]
            if isinstance(candidate, str) and Path(candidate).resolve() == main_path:
                return [executable, str(bridge_path), *arguments[2:]]
        return arguments

    managed._whaletalk_windows_entrypoint = True
    process_restart._build_restart_argv = managed
    return "managed"


def observe_migration(lifecycle, version, record):
    """Observe the pinned coroutine and its caught error logs without altering results."""
    original = getattr(lifecycle, "migra", None)
    if (version != "4.29.3" or not inspect.iscoroutinefunction(original)
            or original.__module__ != "astrbot.core.utils.migra_helper"
            or "logger" not in original.__globals__):
        record.write("unsupported", version)
        return False
    upstream_logger = original.__globals__["logger"]
    state = {"active": False, "failed": False}

    class MigrationLogger:
        def __getattr__(self, name):
            function = getattr(upstream_logger, name)
            if name not in ("error", "exception", "critical"):
                return function

            def observe_error(*args, **kwargs):
                if state["active"]:
                    state["failed"] = True
                    record.write("failed", version)
                return function(*args, **kwargs)
            return observe_error

    original.__globals__["logger"] = MigrationLogger()

    @functools.wraps(original)
    async def observed(*args, **kwargs):
        state.update(active=True, failed=False)
        try:
            result = await original(*args, **kwargs)
        except BaseException:
            state["failed"] = True
            record.write("failed", version)
            raise
        finally:
            state["active"] = False
        record.write("failed" if state["failed"] else "passed", version)
        return result

    lifecycle.migra = observed
    return True


def launch(paths):
    paths.inject()
    record = StartupRecord(paths)
    record.write("pending")
    previous_directory = Path.cwd()
    try:
        os.chdir(paths.astrbot)
        bootstrap = importlib.import_module("runtime_bootstrap")
        bootstrap.initialize_runtime_bootstrap()
        astrbot = importlib.import_module("astrbot")
        lifecycle = importlib.import_module("astrbot.core.core_lifecycle")
        process_restart = importlib.import_module("astrbot.core.process_restart")
        version = astrbot.__version__
        modules = load_shared_modules(paths.patches)
        record.value["logPolicy"] = modules["log_limits"].install()
        shared_restart = modules["managed_restart"].install(
            version, lambda: record.write("restart-requested", version))
        windows_restart = adapt_windows_restart(process_restart, paths.astrbot / "main.py", __file__)
        record.value["restartPolicy"] = (
            "managed" if shared_restart == windows_restart == "managed" else "unsupported")
        record.value["runtimePatches"] = modules["whaletalk_runtime_patches"].install(version)
        record.write("pending", version)
        observe_migration(lifecycle, version, record)
        sys.argv[0] = str(paths.astrbot / "main.py")
        runpy.run_path(sys.argv[0], run_name="__main__")
    except BaseException:
        if record.value["migration"] == "pending":
            record.write("failed")
        raise
    finally:
        os.chdir(previous_directory)


def main():
    paths = RuntimePaths.from_environment()
    try:
        with AstrBotInstance(paths.astrbot):
            launch(paths)
    except InstanceBlocked:
        print("AstrBot instance guard: startup blocked; an existing instance owns this directory.", flush=True)
        return 73
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
