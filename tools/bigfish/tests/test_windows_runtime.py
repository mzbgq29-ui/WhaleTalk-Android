"""Offline Windows launch, migration observation and runtime assembly contracts."""
from __future__ import annotations

import asyncio
import copy
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import types
import unittest
from unittest import mock
import zipfile

ROOT = Path(__file__).resolve().parents[3]


def module_from_file(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


launch = module_from_file("whaletalk_windows_launch_test", ROOT / "desktop/runtime/launch_astrbot_win.py")
builder = module_from_file("whaletalk_windows_build_test", ROOT / "tools/build_support/build_windows_runtime.py")
with mock.patch.dict(sys.modules, {"build_windows_runtime": builder}):
    packager = module_from_file("whaletalk_windows_package_test", ROOT / "tools/build_support/package_windows_release.py")


class LaunchTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.app = self.root / "鲸语 AstrBot"
        self.app.mkdir()
        (self.app / "main.py").write_text("", encoding="utf-8")
        self.patches = (ROOT / "app/src/main/assets/runtime").resolve()
        self.environment = {"WHALETALK_ASTRBOT_DIR": str(self.app),
                            "WHALETALK_MANAGER_DIR": str(self.root / "管理器"),
                            "WHALETALK_PATCHES_DIR": str(self.patches),
                            "ASTRBOT_MANAGER_OBSERVATION_NONCE": "unit-test-nonce"}
        self.paths = launch.RuntimePaths.from_environment(self.environment)

    def test_environment_paths_resolve_unicode(self):
        self.assertEqual(self.paths.astrbot, self.app.resolve())
        self.assertTrue(self.paths.manager.is_dir())
        self.assertEqual(self.paths.nonce, "unit-test-nonce")

    def test_missing_or_empty_environment_rejected(self):
        for variable in self.environment:
            with self.subTest(variable=variable):
                env = dict(self.environment)
                env[variable] = " "
                with self.assertRaises(ValueError):
                    launch.RuntimePaths.from_environment(env)

    def test_missing_main_rejected(self):
        (self.app / "main.py").unlink()
        with self.assertRaises(FileNotFoundError):
            launch.RuntimePaths.from_environment(self.environment)

    def test_missing_shared_patch_rejected(self):
        self.environment["WHALETALK_PATCHES_DIR"] = str(self.root)
        with self.assertRaises(FileNotFoundError):
            launch.RuntimePaths.from_environment(self.environment)

    def test_inject_prioritizes_resolved_paths_without_duplicates(self):
        old_path = list(sys.path)
        self.addCleanup(lambda: sys.path.__setitem__(slice(None), old_path))
        with mock.patch.dict(os.environ, {}, clear=True):
            self.paths.inject()
            self.paths.inject()
            self.assertEqual(sys.path[:2], [str(self.app.resolve()), str(self.patches.resolve())])
            self.assertEqual(sys.path.count(str(self.app.resolve())), 1)
            self.assertEqual(os.environ["ASTRBOT_MANAGER_OBSERVATION_NONCE"], self.paths.nonce)

    def test_atomic_state_has_android_compatible_schema_and_utf8(self):
        record = launch.StartupRecord(self.paths)
        record.value["runtimePatches"] = {"中文": "installed"}
        record.write("passed", "4.29.3")
        state = json.loads(record.path.read_text(encoding="utf-8"))
        self.assertEqual(state["schema"], 1)
        self.assertEqual(state["migration"], "passed")
        self.assertEqual(state["nonce"], self.paths.nonce)
        self.assertEqual(len(state["launchId"]), 32)
        self.assertEqual(state["runtimePatches"], {"中文": "installed"})
        self.assertFalse(list(record.path.parent.glob("*.tmp")))

    def test_failed_atomic_replace_preserves_previous_record(self):
        target = self.root / "state.json"
        launch.atomic_json(target, {"old": True})
        with mock.patch.object(launch.os, "replace", side_effect=OSError("replace failed")):
            with self.assertRaises(OSError):
                launch.atomic_json(target, {"new": True})
        self.assertEqual(json.loads(target.read_text(encoding="utf-8")), {"old": True})
        self.assertFalse(list(self.root.glob("*.tmp")))

    def test_atomic_write_syncs_before_replace(self):
        calls = []
        replace = os.replace
        with mock.patch.object(launch.os, "fsync", side_effect=lambda _fd: calls.append("sync")), \
                mock.patch.object(launch.os, "replace", side_effect=lambda a, b: (calls.append("replace"), replace(a, b))):
            launch.atomic_json(self.root / "state.json", {"ok": True})
        self.assertEqual(calls, ["sync", "replace"])

    def test_shared_helpers_loaded_from_exact_repository_files(self):
        with mock.patch.dict(sys.modules):
            modules = launch.load_shared_modules(self.patches)
            self.assertEqual(set(modules), {"log_limits", "managed_restart", "whaletalk_chat", "whaletalk_runtime_patches"})
            self.assertTrue(all(callable(module.install) for module in modules.values()))
            for name, module in modules.items():
                self.assertEqual(Path(module.__file__).resolve(), self.patches / f"{name}.py")
            self.assertIs(launch.load_shared_modules(self.patches)["log_limits"], modules["log_limits"])

    def test_shadow_shared_module_is_replaced(self):
        shadow = types.ModuleType("managed_restart")
        shadow.__file__ = str(self.root / "shadow.py")
        with mock.patch.dict(sys.modules, {"managed_restart": shadow}):
            modules = launch.load_shared_modules(self.patches)
            self.assertIsNot(modules["managed_restart"], shadow)

    def test_failed_shared_import_restores_previous_module(self):
        for name in ("log_limits", "managed_restart", "whaletalk_chat", "whaletalk_runtime_patches"):
            (self.root / f"{name}.py").write_text("raise RuntimeError('broken')", encoding="utf-8")
        original = types.ModuleType("log_limits")
        original.__file__ = str(self.root / "previous.py")
        with mock.patch.dict(sys.modules, {"log_limits": original}):
            with self.assertRaises(RuntimeError):
                launch.load_shared_modules(self.root)
            self.assertIs(sys.modules["log_limits"], original)

    def test_separate_launch_process_respects_existing_owner(self):
        with launch.AstrBotInstance(self.app):
            result = subprocess.run([sys.executable, str(ROOT / "desktop/runtime/launch_astrbot_win.py")],
                                    env={**os.environ, **self.environment, "PYTHONUTF8": "1"}, text=True,
                                    encoding="utf-8", errors="replace", capture_output=True, check=False)
        self.assertEqual(result.returncode, 73, result.stderr)
        self.assertIn("startup blocked", result.stdout)
        self.assertFalse((self.paths.manager / "astrbot-startup.json").exists())

    def test_full_launch_process_observes_pinned_migration_and_reuses_real_guards(self):
        sources = {
            "runtime_bootstrap.py": "def initialize_runtime_bootstrap(): pass\n",
            "astrbot/__init__.py": "__version__ = '4.29.3'\n",
            "astrbot/core/__init__.py": "",
            "astrbot/core/log.py": "class LogManager:\n    @classmethod\n    def _add_file_sink(cls, *, max_mb=10, backup_count=9):\n        return (max_mb, backup_count)\n",
            "astrbot/core/process_restart.py": "import sys\ndef _build_restart_argv(executable):\n    return [executable, sys.argv[0], *sys.argv[1:]]\ndef _terminate_child_processes(): pass\n",
            "astrbot/core/utils/__init__.py": "",
            "astrbot/core/utils/migra_helper.py": "import logging\nlogger = logging.getLogger(__name__)\nasync def migra(): return 'migration-complete'\n",
            "astrbot/core/core_lifecycle.py": "from .utils.migra_helper import migra\n",
            "main.py": "import asyncio, json, os, sys\nfrom pathlib import Path\nfrom astrbot.core import core_lifecycle, process_restart\nfrom astrbot.core.log import LogManager\nassert asyncio.run(core_lifecycle.migra()) == 'migration-complete'\nassert LogManager._add_file_sink() == (8, 3)\nargv = process_restart._build_restart_argv(sys.executable)\nPath(os.environ['WHALETALK_MANAGER_DIR'], 'restart-argv.json').write_text(json.dumps(argv), encoding='utf-8')\n",
        }
        for name, content in sources.items():
            path = self.app / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")
        bridge = (ROOT / "desktop/runtime/launch_astrbot_win.py").resolve()
        # This fixture has no agent or dashboard. A missing guard must fail closed.
        missing = subprocess.run([sys.executable, str(bridge)], env={**os.environ, **self.environment, "PYTHONUTF8":"1"},
                                 encoding="utf-8", errors="replace", capture_output=True, check=False)
        self.assertNotEqual(missing.returncode, 0)
        patches = self.root / "fixture-patches"
        patches.mkdir()
        for name in ("managed_restart.py", "log_limits.py", "whaletalk_runtime_patches.py"):
            (patches / name).write_bytes((self.patches / name).read_bytes())
        (patches / "whaletalk_chat.py").write_text("def install(version): return 'installed'", encoding="utf-8")
        self.environment["WHALETALK_PATCHES_DIR"] = str(patches)
        result = subprocess.run([sys.executable, str(bridge), "--test-option", "鲸语"],
                                env={**os.environ, **self.environment, "PYTHONUTF8": "1"}, text=True,
                                encoding="utf-8", errors="replace", capture_output=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        state = json.loads((self.paths.manager / "astrbot-startup.json").read_text(encoding="utf-8"))
        self.assertEqual(state["migration"], "passed")
        self.assertEqual(state["version"], "4.29.3")
        self.assertEqual(state["logPolicy"], "bounded")
        self.assertEqual(state["restartPolicy"], "managed")
        self.assertEqual(set(state["runtimePatches"]), {"aiocqhttpWsGuard", "segmentedReplyGuard", "groupIdentityGuard", "chatGuard"})
        argv = json.loads((self.paths.manager / "restart-argv.json").read_text(encoding="utf-8"))
        self.assertEqual(argv[1:], [str(bridge), "--test-option", "鲸语"])

    def test_windows_mutex_closes_duplicate_handle(self):
        kernel = mock.Mock()
        kernel.CreateMutexW.return_value = 123
        kernel.GetLastError.return_value = 183
        lock = launch.AstrBotInstance(self.app, kernel32=kernel, platform="nt")
        with self.assertRaises(launch.InstanceBlocked):
            lock.acquire()
        kernel.CloseHandle.assert_called_once_with(123)
        self.assertIsNone(lock.handle)

    def test_windows_mutex_failure_does_not_close_invalid_handle(self):
        kernel = mock.Mock()
        kernel.CreateMutexW.return_value = None
        kernel.GetLastError.return_value = 5
        with self.assertRaises(OSError):
            launch.AstrBotInstance(self.app, kernel32=kernel, platform="nt").acquire()
        kernel.CloseHandle.assert_not_called()

    def test_windows_mutex_64_bit_handle_lifetime_and_idempotent_close(self):
        kernel = mock.Mock()
        kernel.CreateMutexW.return_value = 0x123456789ABC
        kernel.GetLastError.return_value = 0
        lock = launch.AstrBotInstance(self.app, kernel32=kernel, platform="nt")
        with lock:
            self.assertEqual(lock.handle, 0x123456789ABC)
            with self.assertRaises(RuntimeError):
                lock.acquire()
        lock.close()
        kernel.CloseHandle.assert_called_once_with(0x123456789ABC)
        kernel.CreateMutexW.assert_called_once_with(None, False, lock.name)

    def test_mutex_name_stable_for_equivalent_paths_and_scoped_to_directory(self):
        first = launch.AstrBotInstance(self.app)
        second = launch.AstrBotInstance(self.app / ".")
        third = launch.AstrBotInstance(self.root / "other")
        self.assertEqual(first.name, second.name)
        self.assertNotEqual(first.name, third.name)
        self.assertTrue(first.name.startswith("Local\\WhaleTalk.AstrBot."))

    @unittest.skipIf(os.name == "nt", "POSIX fallback is not used on Windows")
    def test_posix_lock_blocks_second_owner_and_can_reacquire(self):
        with launch.AstrBotInstance(self.app):
            with self.assertRaises(launch.InstanceBlocked):
                launch.AstrBotInstance(self.app).acquire()
            with launch.AstrBotInstance(self.root / "independent"):
                pass
        with launch.AstrBotInstance(self.app):
            pass
        self.assertTrue((self.app / ".astrbot-instance.lock").exists())

    @unittest.skipUnless(os.name == "nt", "Native mutex integration needs Windows")
    def test_real_windows_mutex_excludes_same_directory(self):
        with launch.AstrBotInstance(self.app):
            with self.assertRaises(launch.InstanceBlocked):
                launch.AstrBotInstance(self.app).acquire()
        with launch.AstrBotInstance(self.app):
            pass

    def test_windows_restart_reroutes_main_and_preserves_options(self):
        def original(executable):
            return [executable, str(self.app / "main.py"), "--port", "6185"]
        module = types.SimpleNamespace(_build_restart_argv=original)
        bridge = (ROOT / "desktop/runtime/launch_astrbot_win.py").resolve()
        self.assertEqual(launch.adapt_windows_restart(module, self.app / "main.py", bridge), "managed")
        self.assertEqual(module._build_restart_argv("python.exe"), ["python.exe", str(bridge), "--port", "6185"])
        same_wrapper = module._build_restart_argv
        launch.adapt_windows_restart(module, self.app / "main.py", bridge)
        self.assertIs(module._build_restart_argv, same_wrapper)

    def test_windows_restart_preserves_other_upstream_invocations(self):
        invocations = [["python.exe", "-m", "astrbot"], ["other.exe", str(self.app / "main.py")], ("python.exe", "frozen")]
        for args in invocations:
            def original(executable):
                return args
            module = types.SimpleNamespace(_build_restart_argv=original)
            launch.adapt_windows_restart(module, self.app / "main.py", __file__)
            self.assertIs(module._build_restart_argv("python.exe"), args)

    def test_restart_signature_guard(self):
        module = types.SimpleNamespace(_build_restart_argv=lambda a, b: [a, b])
        self.assertEqual(launch.adapt_windows_restart(module, self.app / "main.py", __file__), "unsupported")

    def migration_fixture(self, body):
        namespace = {"logger": mock.Mock()}
        exec("async def migration(value):\n" + body, namespace)
        function = namespace["migration"]
        function.__module__ = "astrbot.core.utils.migra_helper"
        lifecycle = types.SimpleNamespace(migra=function)
        record = launch.StartupRecord(self.paths)
        self.assertTrue(launch.observe_migration(lifecycle, "4.29.3", record))
        return lifecycle, record, namespace

    def test_migration_success_preserves_return(self):
        lifecycle, record, _ = self.migration_fixture("    return value\n")
        self.assertEqual(asyncio.run(lifecycle.migra(123)), 123)
        self.assertEqual(json.loads(record.path.read_text(encoding="utf-8"))["migration"], "passed")

    def test_migration_caught_error_log_marks_failed(self):
        lifecycle, record, namespace = self.migration_fixture("    logger.error('caught')\n    return value\n")
        logger = namespace["logger"]
        self.assertEqual(asyncio.run(lifecycle.migra(123)), 123)
        self.assertEqual(json.loads(record.path.read_text(encoding="utf-8"))["migration"], "failed")
        logger.error("outside migration")
        self.assertEqual(json.loads(record.path.read_text(encoding="utf-8"))["migration"], "failed")

    def test_migration_exception_is_not_swallowed(self):
        lifecycle, record, _ = self.migration_fixture("    raise ValueError('upstream failure')\n")
        with self.assertRaisesRegex(ValueError, "upstream failure"):
            asyncio.run(lifecycle.migra(None))
        self.assertEqual(json.loads(record.path.read_text(encoding="utf-8"))["migration"], "failed")

    def test_migration_unsupported_contract_never_reports_passed(self):
        record = launch.StartupRecord(self.paths)
        self.assertFalse(launch.observe_migration(types.SimpleNamespace(migra=lambda: None), "4.29.3", record))
        self.assertEqual(json.loads(record.path.read_text(encoding="utf-8"))["migration"], "unsupported")

    def test_launch_installs_shared_helpers_and_executes_selected_main(self):
        calls = []
        modules = {"runtime_bootstrap": types.SimpleNamespace(initialize_runtime_bootstrap=lambda: calls.append("bootstrap")),
                   "astrbot": types.SimpleNamespace(__version__="4.29.3"),
                   "astrbot.core.core_lifecycle": types.SimpleNamespace(migra=None),
                   "astrbot.core.process_restart": types.SimpleNamespace(_build_restart_argv=lambda executable: [executable, str(self.app / "main.py")])}
        shared = {"log_limits": types.SimpleNamespace(install=lambda: "bounded"),
                  "managed_restart": types.SimpleNamespace(install=lambda version, callback: "managed"),
                  "whaletalk_runtime_patches": types.SimpleNamespace(install=lambda version: {"groupIdentityGuard": "installed"})}
        old_path, old_argv = list(sys.path), list(sys.argv)
        self.addCleanup(lambda: sys.path.__setitem__(slice(None), old_path))
        self.addCleanup(lambda: sys.argv.__setitem__(slice(None), old_argv))
        previous = Path.cwd()
        with mock.patch.dict(os.environ, self.environment, clear=False), \
                mock.patch.object(launch.importlib, "import_module", side_effect=lambda name: modules[name]), \
                mock.patch.object(launch, "load_shared_modules", return_value=shared), \
                mock.patch.object(launch.runpy, "run_path") as run:
            launch.launch(self.paths)
        run.assert_called_once_with(str(self.app / "main.py"), run_name="__main__")
        self.assertEqual(calls, ["bootstrap"])
        self.assertEqual(Path.cwd(), previous)
        state = json.loads((self.paths.manager / "astrbot-startup.json").read_text(encoding="utf-8"))
        self.assertEqual(state["logPolicy"], "bounded")
        self.assertEqual(state["restartPolicy"], "managed")
        self.assertEqual(state["runtimePatches"], {"groupIdentityGuard": "installed"})


class BuildTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()

    def mutated_lock(self, mutation):
        lock = json.loads(builder.DEFAULT_LOCK.read_text(encoding="utf-8"))
        mutation(lock)
        path = self.root / "sources.json"
        path.write_text(json.dumps(lock), encoding="utf-8")
        return path

    def test_lock_accepts_explicit_pending_descriptors(self):
        lock = builder.load_lock()
        self.assertEqual({source["name"] for source in lock["sources"]}, builder.REQUIRED_SOURCES)
        self.assertTrue(all(source["verification"] == "verified" for source in lock["sources"]))

    def test_check_lock_command_runs_offline(self):
        result = subprocess.run([sys.executable, str(ROOT / "tools/build_support/build_windows_runtime.py"), "--check-lock"],
                                text=True, capture_output=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Windows runtime lock: valid", result.stdout)

    def test_bootstrap_command_and_shared_asset_hashes(self):
        output = self.root / "runtime"
        result = subprocess.run([sys.executable, str(ROOT / "tools/build_support/build_windows_runtime.py"),
                                 "--mode", "bootstrap", "--output", str(output)], text=True,
                                encoding="utf-8", errors="replace", capture_output=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = json.loads((output / "manifest.json").read_text(encoding="utf-8"))
        self.assertFalse(manifest["runtimeReady"])
        self.assertEqual(manifest["mode"], "bootstrap")
        for entry in manifest["files"]:
            path = output / entry["path"]
            self.assertEqual(path.stat().st_size, entry["bytes"])
            self.assertEqual(builder.digest_file(path), entry["sha256"])
        for destination, source in builder.SHARED_ASSETS.items():
            self.assertEqual((output / destination).read_bytes(), (ROOT / source).read_bytes())
        self.assertTrue((output / "shared/workbench/letters.py").is_file())
        self.assertFalse((output / "runtime/python").exists())

    def test_bootstrap_is_repeatable_and_zip_reproducible(self):
        output = self.root / "runtime"
        first, second = self.root / "first.zip", self.root / "second.zip"
        manifest = builder.build(output, archive=first)
        self.assertEqual(builder.build(output, archive=second), manifest)
        self.assertEqual(first.read_bytes(), second.read_bytes())

    def test_bundled_refuses_unverified_pins_before_network_or_output(self):
        pending_lock = self.mutated_lock(lambda lock: lock["sources"][0].update(
            verification="pending", pendingReason="intentionally pending for test"))
        with mock.patch.object(builder.urllib.request, "urlopen") as network:
            with self.assertRaisesRegex(ValueError, "requires verified source pins"):
                builder.build(self.root / "runtime", mode="bundled", lock_path=pending_lock)
        network.assert_not_called()
        self.assertFalse((self.root / "runtime").exists())

    def test_invalid_lock_policy_rejected(self):
        path = self.mutated_lock(lambda lock: lock["verificationPolicy"].update(pendingAllowedModes=["bundled"]))
        with self.assertRaises(ValueError):
            builder.load_lock(path)

    def test_verified_without_all_pins_rejected(self):
        path = self.mutated_lock(lambda lock: lock["sources"][0].update(verification="verified", sha256=None))
        with self.assertRaises(ValueError):
            builder.load_lock(path)

    def test_fake_zero_hash_rejected(self):
        path = self.mutated_lock(lambda lock: lock["sources"][0].update(sha256="0" * 64))
        with self.assertRaises(ValueError):
            builder.load_lock(path)

    def test_mutated_shared_astrbot_pin_rejected(self):
        path = self.mutated_lock(lambda lock: lock["sources"][1].update(sha256="a" * 64))
        with self.assertRaisesRegex(ValueError, "projects.lock"):
            builder.load_lock(path)

    def test_duplicate_component_rejected(self):
        path = self.mutated_lock(lambda lock: lock["sources"].append(copy.deepcopy(lock["sources"][0])))
        with self.assertRaises(ValueError):
            builder.load_lock(path)

    def test_pending_without_reason_rejected(self):
        path = self.mutated_lock(lambda lock: lock["sources"][0].update(verification="pending", pendingReason=""))
        with self.assertRaises(ValueError):
            builder.load_lock(path)

    def test_plain_http_or_credential_url_rejected(self):
        for url in ("http://example.com/file.zip", "https://user:pass@example.com/file.zip"):
            path = self.mutated_lock(lambda lock: lock["sources"][0].update(url=url))
            with self.assertRaises(ValueError):
                builder.load_lock(path)

    def test_paths_reject_traversal_absolute_drive_ads_and_device_aliases(self):
        for name in ("../file", "/absolute", "C:/file", "folder\\file", "a/./b", "a//b", "file:stream", "NUL.txt", "a/COM1", "trailing. ", "a\x00b"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                builder.safe_relative(name)
        self.assertEqual(builder.safe_relative("鲸语/正常文件.json").as_posix(), "鲸语/正常文件.json")

    def source(self, archive="zip"):
        return {"name": "fixture", "archive": archive, "stripComponents": 0,
                "destination": "runtime/fixture", "expectedPaths": ["entry.txt"]}

    def test_zip_streamed_extraction_and_layout_check(self):
        path = self.root / "source.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("entry.txt", b"a" * (builder.BUFFER_BYTES + 1))
        builder.unpack_source(path, self.source(), self.root / "stage")
        self.assertEqual((self.root / "stage/runtime/fixture/entry.txt").stat().st_size, builder.BUFFER_BYTES + 1)

    def test_zip_unsafe_and_case_colliding_entries_rejected(self):
        for entries in (("../escape",), ("entry.txt", "ENTRY.txt"), ("NUL.txt",)):
            path = self.root / "source.zip"
            with zipfile.ZipFile(path, "w") as archive:
                for entry in entries:
                    archive.writestr(entry, b"data")
            with tempfile.TemporaryDirectory(dir=self.root) as stage:
                with self.assertRaises(ValueError):
                    builder.unpack_source(path, self.source(), Path(stage))
        self.assertFalse((self.root / "escape").exists())

    def test_zip_symlink_rejected(self):
        path = self.root / "source.zip"
        with zipfile.ZipFile(path, "w") as archive:
            info = zipfile.ZipInfo("entry.txt")
            info.create_system = 3
            info.external_attr = 0o120777 << 16
            archive.writestr(info, "../../escape")
        with self.assertRaises(ValueError):
            builder.unpack_source(path, self.source(), self.root / "stage")

    def test_tar_streamed_extraction_strip_and_symlink_rejection(self):
        path = self.root / "source.tar.gz"
        with tarfile.open(path, "w:gz") as archive:
            info = tarfile.TarInfo("root/entry.txt")
            info.size = 3
            archive.addfile(info, io.BytesIO(b"abc"))
        source = self.source("tar.gz")
        source["stripComponents"] = 1
        builder.unpack_source(path, source, self.root / "stage")
        self.assertEqual((self.root / "stage/runtime/fixture/entry.txt").read_bytes(), b"abc")
        with tarfile.open(path, "w:gz") as archive:
            info = tarfile.TarInfo("root/entry.txt")
            info.type, info.linkname = tarfile.SYMTYPE, "../../escape"
            archive.addfile(info)
        with self.assertRaises(ValueError):
            builder.unpack_source(path, source, self.root / "second")

    def test_missing_expected_entry_rejected(self):
        path = self.root / "source.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("other.txt", b"data")
        with self.assertRaisesRegex(ValueError, "layout mismatch"):
            builder.unpack_source(path, self.source(), self.root / "stage")

    def test_download_uses_verified_cache_without_network(self):
        cache = self.root / "cache"
        cache.mkdir()
        (cache / "source.zip").write_bytes(b"fixture")
        source = {"filename": "source.zip", "bytes": 7, "sha256": hashlib.sha256(b"fixture").hexdigest()}
        with mock.patch.object(builder.urllib.request, "urlopen") as network:
            self.assertEqual(builder.verified_download(source, cache), cache / "source.zip")
        network.assert_not_called()

    def test_download_rejects_tampered_bytes_and_removes_partial(self):
        source = {"name": "fixture", "filename": "source.zip", "bytes": 7,
                  "sha256": hashlib.sha256(b"fixture").hexdigest(), "url": "https://example.com/source.zip"}
        response = io.BytesIO(b"changed")
        response.url = source["url"]
        with mock.patch.object(builder.urllib.request, "urlopen", return_value=response):
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                builder.verified_download(source, self.root / "cache")
        self.assertFalse(list((self.root / "cache").iterdir()))

    def test_directory_publication_restores_old_tree_when_rename_fails(self):
        output, stage = self.root / "runtime", self.root / "stage"
        output.mkdir()
        (output / "old").write_text("preserved")
        stage.mkdir()
        rename = Path.rename
        def failing_rename(path, destination):
            if path == stage:
                raise OSError("publish failed")
            return rename(path, destination)
        with mock.patch.object(Path, "rename", failing_rename):
            with self.assertRaises(OSError):
                builder.publish_directory(stage, output)
        self.assertEqual((output / "old").read_text(encoding="utf-8"), "preserved")

    def test_archive_cannot_be_inside_runtime(self):
        directory = self.root / "runtime"
        directory.mkdir()
        with self.assertRaises(ValueError):
            builder.reproducible_zip(directory, directory / "recursive.zip")

    def test_companion_sources_verify_bundle_and_exclude_android_binaries(self):
        stage = self.root / "stage"
        stage.mkdir()
        builder.copy_shared(stage)
        builder.prepare_companion_sources(stage)
        seed = stage / "runtime/astrbot-data-seed"
        self.assertTrue((seed / "plugins/astrbot_plugin_group_chat_plus/main.py").is_file())
        self.assertTrue((seed / "plugins/astrbot_plugin_memory_companion/main.py").is_file())
        self.assertTrue((seed / "plugins/astrbot_plugin_whaletalk_workbench/main.py").is_file())
        self.assertFalse((seed / "python").exists())
        self.assertFalse(list(seed.rglob("*.so")))

    def test_companion_implicit_parent_case_alias_rejected(self):
        stage = self.root / "stage"
        shared = stage / "shared"
        shared.mkdir(parents=True)
        bundle = shared / "bundled-plugins.zip"
        names = ["plugins/Example/main.py", "plugins/example/other.py"]
        specs = {name: {"bytes": 3, "sha256": hashlib.sha256(b"abc").hexdigest()} for name in names}
        with zipfile.ZipFile(bundle, "w") as archive:
            for name in names:
                archive.writestr(name, b"abc")
        (shared / "bundled-plugins.json").write_text(json.dumps({
            "schema": 1, "bytes": bundle.stat().st_size,
            "sha256": builder.digest_file(bundle), "files": specs}), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "case-colliding path components"):
            builder.prepare_companion_sources(stage)

    def test_companion_tampering_fails_before_source_publication(self):
        stage = self.root / "stage"
        stage.mkdir()
        builder.copy_shared(stage)
        with (stage / "shared/bundled-plugins.zip").open("ab") as stream:
            stream.write(b"tamper")
        with self.assertRaisesRegex(ValueError, "does not match"):
            builder.prepare_companion_sources(stage)
        self.assertFalse((stage / "runtime/astrbot-data-seed").exists())

    def test_wheel_lock_permits_only_hashed_exact_local_pins(self):
        digest = "a" * 64
        builder.validate_wheel_lock(f"package==1.2.3 --hash=sha256:{digest}\n")
        builder.validate_wheel_lock(f"# pinned\npackage==1.2.3 \\\n    --hash=sha256:{digest}\n")
        for text in ("package>=1.0", "package==1.0", "-r other.txt", "--index-url https://example.com", f"package @ https://example.com/a.whl --hash=sha256:{digest}"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                builder.validate_wheel_lock(text)

    def test_archive_inside_runtime_rejected_before_output_mutation(self):
        output = self.root / "runtime"
        with self.assertRaises(ValueError):
            builder.build(output, archive=output / "recursive.zip")
        self.assertFalse(output.exists())

    def test_cache_inside_runtime_or_repository_sources_rejected(self):
        output = self.root / "runtime"
        for cache in (output / "cache", ROOT / "native/rust"):
            with self.subTest(cache=cache), self.assertRaises(ValueError):
                builder.build(output, cache=cache)
        self.assertFalse(output.exists())

    @unittest.skipIf(os.name == "nt", "Creating symlinks may require Windows developer mode")
    def test_output_symlink_rejected_without_mutating_destination(self):
        target = self.root / "real"
        target.mkdir()
        output = self.root / "linked"
        output.symlink_to(target, target_is_directory=True)
        with self.assertRaises(ValueError):
            builder.build(output)
        self.assertEqual(list(target.iterdir()), [])

    def test_archive_case_colliding_parent_components_rejected(self):
        path = self.root / "source.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("Folder/entry.txt", b"one")
            archive.writestr("folder/other.txt", b"two")
        with self.assertRaisesRegex(ValueError, "Case-colliding"):
            builder.unpack_source(path, self.source(), self.root / "stage")

    def test_repository_source_replacement_rejected(self):
        with self.assertRaises(ValueError):
            builder.build(ROOT)


class WorkflowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.ci = (ROOT / ".github/workflows/ci-windows.yml").read_text(encoding="utf-8")
        cls.release = (ROOT / ".github/workflows/release-windows.yml").read_text(encoding="utf-8")

    def test_yaml_contracts_have_unique_top_level_keys(self):
        for text in (self.ci, self.release):
            self.assertEqual(text.startswith("name:") + text.count("\nname:"), 1)
            self.assertEqual(text.count("\non:"), 1)
            self.assertEqual(text.count("\njobs:"), 1)
            self.assertIn("runs-on: windows-latest", text)
            self.assertIn("shell: pwsh", text)

    def test_frontend_is_built_before_locked_rust_checks(self):
        for text in (self.ci, self.release):
            self.assertLess(text.index("run: npm ci"), text.index("run: npm run typecheck"))
            self.assertLess(text.index("run: npm run typecheck"), text.index("run: npm run build"))
            self.assertLess(text.index("run: npm run build"), text.index("cargo clippy"))
            self.assertLess(text.index("run: npm run build"), text.index("cargo test"))
            self.assertIn("cargo fmt --all -- --check", text)
            self.assertIn("cargo metadata --locked", text)
            self.assertIn("cargo clippy --locked --workspace --all-targets -- -D warnings", text)
            self.assertIn("cargo test --locked --workspace", text)
            self.assertIn("build_windows_runtime.py --check-lock", text)
            self.assertIn("python -m unittest discover -s tools/bigfish/tests", text)
            self.assertNotIn("build_rust.py", text)
            self.assertNotIn("gradlew", text)

    def test_ci_links_executable_and_release_paths(self):
        for token in ("--locked --manifest-path desktop/Cargo.toml --bin whaletalk-desktop",
                      "tools/build_support/package_windows_release.py",
                      "tools/bigfish/tests/requirements-windows.txt",
                      ".github/workflows/release-windows.yml"):
            self.assertIn(token, self.ci)
        self.assertIn("--bin whaletalk-desktop", self.ci)
        config = json.loads((ROOT / "desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(config["bundle"]["windows"]["nsis"]["installMode"], "currentUser")

    def test_release_triggers_modes_and_exact_artifact_names(self):
        self.assertIn("tags: ['v*', 'windows-v*']", self.release)
        for name in ("checkout_ref", "release_tag", "runtime_lock_url", "runtime_lock_sha256"):
            self.assertRegex(self.release, rf"{name}:\n(?:.*\n){{0,5}}\s+default: ''")
        self.assertRegex(self.release, r"runtime_mode:.*\n(?:.*\n){0,4}\s+default: bundled")
        self.assertIn("options: [bundled, bootstrap]", self.release)
        self.assertIn('RUNTIME_LOCK_URL: ${{ inputs.runtime_lock_url }}', self.release)
        self.assertIn('RUNTIME_LOCK_SHA256: ${{ inputs.runtime_lock_sha256 }}', self.release)
        self.assertIn('tauri build --bundles nsis', self.release)
        self.assertIn('--config ../target/windows-release.conf.json -- --locked', self.release)
        self.assertIn('--binary desktop/target/release/whaletalk-desktop.exe', self.release)
        self.assertIn('WhaleTalk-Windows-${{ steps.prepare.outputs.version }}-x64-setup.exe', self.release)
        self.assertIn('WhaleTalk-Windows-${{ steps.prepare.outputs.version }}-x64-portable.zip', self.release)
        self.assertIn('WhaleTalk-Windows-${{ steps.prepare.outputs.version }}-SHA256.txt', self.release)
        self.assertIn('if-no-files-found: error', self.release)

    def test_release_publish_guard_and_android_race(self):
        self.assertIn("contents: write", self.release)
        self.assertIn("group: release-windows", self.release)
        self.assertIn("if: steps.refs.outputs.release_tag != ''", self.release)
        for command in ("gh release view", "gh release create", "gh release upload", "--clobber"):
            self.assertIn(command, self.release)
        self.assertGreaterEqual(self.release.count("gh release view"), 2)
        edit_lines = [line.strip() for line in self.release.splitlines() if "gh release edit" in line]
        self.assertEqual(len(edit_lines), 1)
        self.assertTrue(edit_lines[0].startswith("if ($env:RELEASE_TAG -like 'windows-v*') { gh release edit "))
        self.assertIn('--draft=false --title "鲸语 $env:VERSION · Windows x64" --notes-file "$notes"', edit_lines[0])
        self.assertTrue(edit_lines[0].endswith('if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }'))
        self.assertGreater(self.release.index(edit_lines[0]), self.release.index("gh release upload"))
        self.assertNotIn("gh release delete", self.release)


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.runtime = self.root / "payload"
        self.runtime.mkdir()
        (self.runtime / "shared").mkdir()
        payload = self.runtime / "shared/example.txt"
        payload.write_bytes(b"immutable runtime fixture")
        self.version = packager.release_version()
        manifest = {"schemaVersion": 1, "version": self.version, "platform": "windows-x86_64",
                    "mode": "bootstrap", "runtimeReady": False,
                    "files": [{"path": "shared/example.txt", "bytes": payload.stat().st_size,
                               "sha256": builder.digest_file(payload)}]}
        (self.runtime / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
        self.binary = self.root / "WhaleTalk.exe"
        self.binary.write_bytes(b"MZ-executable-fixture")
        self.installers = self.root / "nsis"
        self.installers.mkdir()
        (self.installers / "WhaleTalk_x64-setup.exe").write_bytes(b"MZ-installer-fixture")
        self.dist = self.root / "dist"

    def package(self):
        return packager.package(self.runtime, self.binary, self.installers, self.dist)

    def test_portable_layout_and_android_checksum_format(self):
        setup, portable, sums = self.package()
        self.assertEqual(setup.name, f"WhaleTalk-Windows-{self.version}-x64-setup.exe")
        self.assertEqual(portable.name, f"WhaleTalk-Windows-{self.version}-x64-portable.zip")
        self.assertEqual(sums.name, f"WhaleTalk-Windows-{self.version}-SHA256.txt")
        with zipfile.ZipFile(portable) as archive:
            self.assertIn("WhaleTalk.exe", archive.namelist())
            self.assertIn("portable.flag", archive.namelist())
            self.assertIn("manifest.json", archive.namelist())
            self.assertEqual(archive.read("shared/example.txt"), b"immutable runtime fixture")
            self.assertIn(b"Bootstrap preview", archive.read("PORTABLE-README.txt"))
            self.assertFalse(any(name.startswith("data/") for name in archive.namelist()))
        self.assertEqual(sums.read_bytes(), "".join(
            f"{builder.digest_file(p)}  {p.name}\n" for p in (setup, portable)).encode())

    def test_packaging_rejects_tampered_or_unlisted_payload(self):
        payload = self.runtime / "shared/example.txt"
        original = payload.read_bytes()
        payload.write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "manifest mismatch"):
            self.package()
        payload.write_bytes(original)
        (self.runtime / "unexpected-secret.txt").write_text("must not ship")
        with self.assertRaisesRegex(ValueError, "unlisted"):
            self.package()
        self.assertFalse(self.dist.exists())

    def test_packaging_requires_unique_installer_and_windows_binary(self):
        second = self.installers / "stale-setup.exe"
        second.write_bytes(b"MZ-stale")
        with self.assertRaisesRegex(ValueError, "exactly one"):
            self.package()
        second.unlink()
        self.binary.write_bytes(b"ELF-wrong-platform")
        with self.assertRaisesRegex(ValueError, "Not a Windows executable"):
            self.package()

    def test_release_tag_and_version_agreement(self):
        self.assertEqual(packager.release_version(release_tag=f"v{self.version}"), self.version)
        self.assertEqual(packager.release_version(release_tag=f"windows-v{self.version}"), self.version)
        with self.assertRaisesRegex(ValueError, "release_tag"):
            packager.release_version(release_tag="v0.0.0")
        with mock.patch.object(builder, "load_lock", return_value={"version": "0.0.0"}):
            with self.assertRaisesRegex(ValueError, "versions must agree"):
                packager.release_version()

    def test_prepare_maps_resources_beside_executable_and_embeds_webview_installer(self):
        config = self.root / "release.conf.json"
        (self.runtime / "runtime").mkdir(parents=True, exist_ok=True)
        (self.runtime / "manager").mkdir(parents=True, exist_ok=True)
        (self.runtime / "shared").mkdir(parents=True, exist_ok=True)
        (self.runtime / "manifest.json").write_text("{}", encoding="utf-8")
        with mock.patch.object(builder, "build") as build:
            packager.prepare(self.runtime, config, "bundled")
        build.assert_called_once_with(self.runtime, mode="bundled", lock_path=builder.DEFAULT_LOCK)
        value = json.loads(config.read_text(encoding="utf-8"))
        tauri_dir = (ROOT / "desktop/src-tauri").resolve()
        try:
            expected_root = os.path.relpath(self.runtime.resolve(), tauri_dir).replace("\\", "/")
        except ValueError:
            expected_root = self.runtime.resolve().as_posix()
        self.assertEqual(value["bundle"]["resources"], {
            f"{expected_root}/manager/": "manager/",
            f"{expected_root}/manifest.json": "manifest.json",
            f"{expected_root}/runtime/": "runtime/",
            f"{expected_root}/shared/": "shared/",
        })
        self.assertEqual(value["bundle"]["windows"]["webviewInstallMode"]["type"], "downloadBootstrapper")

    def test_bundled_pending_pins_never_fall_back_to_bootstrap(self):
        config = self.root / "not-published.json"
        lock = json.loads(builder.DEFAULT_LOCK.read_text(encoding="utf-8"))
        lock["sources"][0].update(verification="pending", pendingReason="intentionally pending")
        pending_path = self.root / "pending-lock.json"
        pending_path.write_text(json.dumps(lock), encoding="utf-8")
        with mock.patch.object(packager, "selected_lock", return_value=pending_path):
            with self.assertRaisesRegex(ValueError, "verified source pins"):
                packager.prepare(self.root / "bundled", config, "bundled")
        self.assertFalse(config.exists())

    def test_lock_override_rejects_unverified_inputs_before_network(self):
        for url, digest in (("http://example.com/lock", "a" * 64),
                            ("https://example.com/lock", ""), ("", "a" * 64),
                            ("https://user:secret@example.com/lock", "a" * 64)):
            with self.subTest(url=url), mock.patch.object(packager.urllib.request, "urlopen") as download:
                with self.assertRaises(ValueError):
                    packager.selected_lock(url, digest, self.root / "selected.json")
                download.assert_not_called()

    def test_lock_override_checks_download_digest(self):
        content = builder.DEFAULT_LOCK.read_bytes()
        for tamper in (False, True):
            response = io.BytesIO(content + (b"tampered" if tamper else b""))
            response.url = "https://example.com/lock.json"
            with mock.patch.object(packager.urllib.request, "urlopen", return_value=response):
                if tamper:
                    with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                        packager.selected_lock(response.url, hashlib.sha256(content).hexdigest(),
                                                self.root / "rejected.json")
                else:
                    path = packager.selected_lock(response.url, hashlib.sha256(content).hexdigest(),
                                                  self.root / "selected.json")
                    self.assertEqual(path.read_bytes(), content)
        self.assertFalse((self.root / "rejected.json").exists())


if __name__ == "__main__":
    unittest.main()
