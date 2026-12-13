"""Observe the pinned upstream migration boundary without changing its return/exception behavior."""
import functools
import inspect
import json
import os
from pathlib import Path
import runpy
import tempfile
import sys
import uuid

from astrbot_instance import AstrBotInstance, InstanceBlocked, configured_endpoint

nonce = os.environ["ASTRBOT_MANAGER_OBSERVATION_NONCE"]
try:
    instance_lock = AstrBotInstance().acquire(configured_endpoint())
except (InstanceBlocked, OSError, ValueError, TypeError) as error:
    # Leave the active owner's migration record intact, even when two launches overlap.
    try:
        with tempfile.NamedTemporaryFile(mode="w", dir="/manager", delete=False) as report:
            json.dump({"nonce": nonce, "status": getattr(error, "status", "inspection-failed")}, report)
        os.replace(report.name, "/manager/astrbot-blocked.json")
    except OSError:
        pass
    print("AstrBot instance guard: startup blocked; check the existing instance and dashboard port.", flush=True)
    sys.exit(73)

# The launcher's argv is visible to guest processes. Keep credentials out of it.
password_file = Path("/persistent/manager/astrbot-initial-password")
if password_file.is_file():
    os.environ["ASTRBOT_DASHBOARD_INITIAL_PASSWORD"] = password_file.read_text(encoding="utf-8").rstrip("\r\n")

sys.path.insert(0, "/opt/astrbot")
target = Path("/manager/astrbot-startup.json")
log_policy = "pending"
restart_policy = "pending"
runtime_patches = {}
launch_id = uuid.uuid4().hex


def record(phase, version=""):
    temporary = target.with_suffix(".tmp")
    with temporary.open("w", encoding="utf-8") as stream:
        json.dump({"schema": 1, "nonce": nonce, "migration": phase, "version": version,
                   "logPolicy": log_policy, "restartPolicy": restart_policy,
                   "runtimePatches": runtime_patches,
                   "launchId": launch_id}, stream)
        stream.flush()
        os.fsync(stream.fileno())
    temporary.replace(target)


record("pending")
import runtime_bootstrap
runtime_bootstrap.initialize_runtime_bootstrap()
from astrbot import __version__
from mobile_imports import install as optimize_imports
mobile_imports = optimize_imports(__version__)
from astrbot.core import core_lifecycle
from log_limits import install as install_log_limits
from managed_restart import install as install_restart
from whaletalk_runtime_patches import install as install_runtime_patches

log_policy = install_log_limits()
restart_policy = install_restart(__version__, lambda: record("restart-requested", __version__))
runtime_patches = install_runtime_patches(__version__)
runtime_patches["deferredImports"] = mobile_imports.applied if mobile_imports else []
record("pending", __version__)

original = getattr(core_lifecycle, "migra", None)
if (__version__ in ("4.29.1", "4.29.3") and inspect.iscoroutinefunction(original)
        and original.__module__ == "astrbot.core.utils.migra_helper"):
    migration_active = False
    migration_failed = False
    upstream_logger = original.__globals__["logger"]

    class MigrationLogger:
        def __getattr__(self, name):
            function = getattr(upstream_logger, name)
            if name not in ("error", "exception", "critical"):
                return function

            def observe_error(*args, **kwargs):
                global migration_failed
                if migration_active:
                    migration_failed = True
                    record("failed", __version__)
                return function(*args, **kwargs)

            return observe_error

    # The pinned helper catches several migration errors itself. Observe its structured
    # error calls before log-level filtering; do not infer migration success from stdout.
    original.__globals__["logger"] = MigrationLogger()

    @functools.wraps(original)
    async def observed_migration(*args, **kwargs):
        global migration_active, migration_failed
        migration_active = True
        try:
            result = await original(*args, **kwargs)
        except BaseException:
            migration_failed = True
            record("failed", __version__)
            raise
        finally:
            migration_active = False
        if not migration_failed and os.environ.get("WHALETALK_FIRST_PERSONA") == nonce:
            try:
                from initial_persona import install as install_first_persona
                await install_first_persona(args[0], args[1], nonce)
            except Exception:
                record("failed", __version__)
                raise
        record("failed" if migration_failed else "passed", __version__)
        return result

    core_lifecycle.migra = observed_migration
else:
    record("unsupported", __version__)

sys.argv[0] = "/opt/astrbot/main.py"
runpy.run_path(sys.argv[0], run_name="__main__")
