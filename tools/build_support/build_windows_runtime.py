#!/usr/bin/env python3
"""Assemble isolated Windows assets from explicit, verified source descriptors.

bootstrap is offline and may retain unresolved source pins. bundled refuses every
unresolved pin before downloading, verifies bytes before extraction, installs only
hashed offline wheels on Windows, and publishes a complete staging directory.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.parse
import urllib.request
import uuid
import zipfile

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_LOCK = ROOT / "runtime/windows-sources.lock.json"
BUFFER_BYTES = 128 * 1024
MAX_UNPACKED_BYTES = 12 * 1024 ** 3
REQUIRED_SOURCES = {"python", "astrbot", "dashboard", "wheels", "snowluma", "qq"}
SHARED_ASSETS = {
    "shared/tavern-library.json": "app/src/main/assets/bigfish/tavern-library.json",
    "shared/observer/main.py": "app/src/main/assets/observer/main.py",
    "shared/observer/metadata.yaml": "app/src/main/assets/observer/metadata.yaml",
    "shared/persona-library.json": "app/src/main/assets/bigfish/persona-library.json",
    "shared/config-labels.json": "app/src/main/assets/bigfish/config-labels.json",
    "shared/bundled-plugins.zip": "app/src/main/assets/bigfish/bundled-plugins.zip",
    "shared/bundled-plugins.json": "app/src/main/assets/bigfish/bundled-plugins.json",
    "shared/whale_girl.png": "app/src/main/res/drawable-nodpi/whale_girl.png",
    "manager/launch_astrbot_win.py": "desktop/runtime/launch_astrbot_win.py",
    "manager/patches/whaletalk_runtime_patches.py": "app/src/main/assets/runtime/whaletalk_runtime_patches.py",
    "manager/patches/whaletalk_chat.py": "app/src/main/assets/runtime/whaletalk_chat.py",
    "manager/patches/log_limits.py": "app/src/main/assets/runtime/log_limits.py",
    "manager/patches/managed_restart.py": "app/src/main/assets/runtime/managed_restart.py",
}


def safe_relative(name):
    """One portable namespace: reject Windows aliases even on Linux builders."""
    if not isinstance(name, str) or not name or "\\" in name or "\x00" in name:
        raise ValueError(f"Unsafe runtime path: {name!r}")
    path = PurePosixPath(name)
    if path.is_absolute() or any(part in ("", ".", "..") for part in name.split("/")):
        raise ValueError(f"Unsafe runtime path: {name!r}")
    for part in path.parts:
        stem = part.split(".")[0].upper()
        if (any(ord(char) < 32 for char in part) or any(char in '<>:"|?*' for char in part)
                or part.endswith((".", " "))
                or stem in {"CON", "PRN", "AUX", "NUL", *(f"COM{i}" for i in range(1, 10)),
                            *(f"LPT{i}" for i in range(1, 10))}):
            raise ValueError(f"Unsafe Windows path: {name!r}")
    return path


def load_lock(path=DEFAULT_LOCK):
    lock = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(lock, dict) or lock.get("schemaVersion") != 1 or lock.get("platform") != "windows-x86_64":
        raise ValueError("Unsupported Windows runtime lock schema/platform")
    if not isinstance(lock.get("version"), str) or not lock["version"]:
        raise ValueError("Runtime lock version is required")
    policy = lock.get("verificationPolicy", {})
    if (not isinstance(policy, dict) or policy.get("algorithm") != "sha256"
            or policy.get("pendingAllowedModes") != ["check-lock", "bootstrap"]):
        raise ValueError("Runtime lock verification policy must explicitly gate pending pins")
    sources = lock.get("sources")
    if (not isinstance(sources, list) or any(not isinstance(source, dict) for source in sources)
            or {source.get("name") for source in sources} != REQUIRED_SOURCES):
        raise ValueError("Runtime lock must contain exactly the six Windows components")
    if len(sources) != len(REQUIRED_SOURCES):
        raise ValueError("Duplicate runtime source")
    for source in sources:
        for field in ("version", "filename", "destination"):
            if not isinstance(source.get(field), str) or not source[field]:
                raise ValueError(f"Missing {field} for {source['name']}")
        if len(safe_relative(source["filename"]).parts) != 1:
            raise ValueError("Download filenames must have no directory")
        safe_relative(source["destination"])
        if not source["destination"].startswith("runtime/"):
            raise ValueError("Components must stay inside runtime/")
        if source.get("archive") not in ("zip", "tar.gz", "nsis-7z", "pypi"):
            raise ValueError("Only portable ZIP, tar.gz, nsis-7z and pypi sources are supported")
        strip = source.get("stripComponents")
        if isinstance(strip, bool) or not isinstance(strip, int) or not 0 <= strip <= 8:
            raise ValueError("Invalid stripComponents")
        expected = source.get("expectedPaths")
        if not isinstance(expected, list) or not expected:
            raise ValueError("Each source must declare expectedPaths")
        for name in expected:
            safe_relative(name)
        url, digest, size = source.get("url"), source.get("sha256"), source.get("bytes")
        if url is not None:
            if not isinstance(url, str):
                raise ValueError("Source URLs must be strings or explicit null")
            parsed = urllib.parse.urlsplit(url)
            if parsed.scheme != "https" or not parsed.hostname or parsed.username or parsed.password or parsed.fragment:
                raise ValueError("Source URLs must be credential-free HTTPS URLs")
        if digest is not None and (not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest)
                                   or digest == "0" * 64):
            raise ValueError("Invalid SHA-256 source pin")
        if size is not None and (isinstance(size, bool) or not isinstance(size, int) or size <= 0):
            raise ValueError("Source byte length must be positive")
        if source.get("verification") == "verified":
            if source.get("archive") == "pypi":
                if url is None:
                    raise ValueError("Verified pypi sources require an HTTPS index URL")
            elif None in (url, digest, size):
                raise ValueError("Verified sources require URL, SHA-256 and byte length")
        elif source.get("verification") == "pending":
            if not isinstance(source.get("pendingReason"), str) or not source["pendingReason"].strip():
                raise ValueError("Pending sources require an explicit reason")
        else:
            raise ValueError("Unknown source verification state")
    # The Android source hashes are a shared protocol baseline, not independently invented pins.
    baseline = json.loads((ROOT / "runtime/projects.lock.json").read_text(encoding="utf-8"))["astrbot"]
    for name, key in (("astrbot", "source"), ("dashboard", "dashboard")):
        source = next(source for source in sources if source["name"] == name)
        if (source["version"] != baseline["version"] or source["url"] != baseline[key]["url"]
                or source["sha256"] != baseline[key]["sha256"]):
            raise ValueError(f"{name} differs from shared projects.lock.json")
    return lock


def digest_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for chunk in iter(lambda: stream.read(BUFFER_BYTES), b""):
            digest.update(chunk)
    return digest.hexdigest()


def copy_shared(staging, root=ROOT):
    for destination, relative in SHARED_ASSETS.items():
        source = root / relative
        if not source.is_file() or source.is_symlink():
            raise ValueError(f"Missing regular shared asset: {relative}")
        target = staging / destination
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    workbench = root / "app/src/main/assets/workbench"
    for source in sorted(workbench.rglob("*")):
        if source.is_symlink():
            raise ValueError("Shared workbench must contain no symlinks")
        if source.is_file() and "__pycache__" not in source.parts and source.suffix != ".pyc":
            relative = source.relative_to(workbench).as_posix()
            safe_relative(relative)
            target = staging / "shared/workbench" / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
    if not (staging / "shared/workbench/main.py").is_file():
        raise ValueError("Shared workbench is incomplete")


def verified_download(source, cache):
    target = cache / source["filename"]
    def valid(path):
        return path.is_file() and not path.is_symlink() and path.stat().st_size == source["bytes"] and digest_file(path) == source["sha256"]
    if valid(target):
        return target
    cache.mkdir(parents=True, exist_ok=True)
    temporary = cache / f".{target.name}.{uuid.uuid4().hex}.tmp"
    try:
        request = urllib.request.Request(source["url"], headers={"User-Agent": "WhaleTalk-Windows-Runtime/1.9.7"})
        with urllib.request.urlopen(request, timeout=60) as response, temporary.open("xb") as stream:
            if urllib.parse.urlsplit(response.url).scheme != "https":
                raise ValueError("Runtime source redirected outside HTTPS")
            count = 0
            while chunk := response.read(BUFFER_BYTES):
                count += len(chunk)
                if count > source["bytes"]:
                    raise ValueError(f"Download exceeds pinned bytes: {source['name']}")
                stream.write(chunk)
            stream.flush()
            os.fsync(stream.fileno())
        if not valid(temporary):
            raise ValueError(f"Source length or SHA-256 mismatch: {source['name']}")
        os.replace(temporary, target)
    finally:
        temporary.unlink(missing_ok=True)
    return target


def unpack_nsis_7z(archive_path, source, destination):
    """Extract an official Windows NTQQ NSIS/7z installer into a clean portable tree."""
    seven_zip = shutil.which("7z") or shutil.which("7z.exe")
    if not seven_zip:
        for candidate in (Path("C:/Program Files/7-Zip/7z.exe"), Path("C:/Program Files (x86)/7-Zip/7z.exe")):
            if candidate.is_file():
                seven_zip = str(candidate)
                break
    if not seven_zip:
        raise ValueError("7z is required on Windows runners to extract nsis-7z sources")
    with tempfile.TemporaryDirectory(prefix="whaletalk-nsis-") as tmp:
        stage = Path(tmp) / "level1"
        stage.mkdir()
        subprocess.run([seven_zip, "x", "-y", f"-o{stage}", str(archive_path)], check=True)
        qq_root = None
        for hit in sorted(stage.rglob("QQ.exe")):
            if hit.is_file() and not hit.is_symlink():
                qq_root = hit.parent
                break
        if qq_root is None:
            nested = sorted(stage.rglob("*.7z"))
            for inner in nested:
                inner_dir = Path(tmp) / f"inner-{inner.stem}"
                inner_dir.mkdir(exist_ok=True)
                subprocess.run([seven_zip, "x", "-y", f"-o{inner_dir}", str(inner)], check=True)
                for hit in sorted(inner_dir.rglob("QQ.exe")):
                    if hit.is_file() and not hit.is_symlink():
                        qq_root = hit.parent
                        break
                if qq_root is not None:
                    break
        if qq_root is None:
            raise ValueError(f"Could not locate QQ.exe inside extracted {source['name']} installer")
        skip_names = {"$pluginsdir", "$temp", "uninstall.exe", "uninst.exe"}
        total = 0
        for item in sorted(qq_root.rglob("*")):
            if item.is_symlink():
                continue
            rel = item.relative_to(qq_root)
            if any(part.lower() in skip_names for part in rel.parts):
                continue
            rel_posix = rel.as_posix()
            safe_relative(rel_posix)
            target = destination / rel
            if item.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            elif item.is_file():
                total += item.stat().st_size
                if total > MAX_UNPACKED_BYTES:
                    raise ValueError("Extracted nsis-7z exceeds unpacked byte budget")
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(item, target)


def unpack_source(archive_path, source, staging):
    if source["archive"] == "pypi":
        return
    destination = staging / source["destination"]
    destination.mkdir(parents=True, exist_ok=True)
    if source["archive"] == "nsis-7z":
        unpack_nsis_7z(archive_path, source, destination)
        for relative in source["expectedPaths"]:
            if not (destination / relative).is_file():
                raise ValueError(f"Source layout mismatch: {source['name']} missing {relative}")
        return
    seen = set()
    portable_prefixes = {}
    total = 0

    def target_for(name, size):
        nonlocal total
        name = name.rstrip("/")
        path = safe_relative(name)
        stripped = path.parts[source["stripComponents"]:]
        if not stripped:
            return None
        relative = "/".join(stripped)
        for index in range(1, len(stripped) + 1):
            prefix = "/".join(stripped[:index])
            previous = portable_prefixes.setdefault(prefix.casefold(), prefix)
            if previous != prefix:
                raise ValueError(f"Case-colliding archive path: {relative}")
        folded = relative.casefold()
        if folded in seen:
            raise ValueError(f"Duplicate/case-colliding archive path: {relative}")
        seen.add(folded)
        total += size
        if size < 0 or total > MAX_UNPACKED_BYTES:
            raise ValueError("Runtime archive exceeds unpacked byte budget")
        return destination.joinpath(*stripped)

    def copy_entry(stream, target, size):
        target.parent.mkdir(parents=True, exist_ok=True)
        remaining = size
        with target.open("xb") as output:
            while chunk := stream.read(min(BUFFER_BYTES, remaining + 1)):
                remaining -= len(chunk)
                if remaining < 0:
                    raise ValueError("Archive entry exceeds declared length")
                output.write(chunk)
        if remaining:
            raise ValueError("Truncated runtime archive entry")

    if source["archive"] == "zip":
        with zipfile.ZipFile(archive_path) as archive:
            for entry in archive.infolist():
                mode = (entry.external_attr >> 16) & 0o170000
                if mode not in (0, stat.S_IFREG, stat.S_IFDIR) or entry.flag_bits & 1:
                    raise ValueError("Runtime ZIP contains a link, special file or encrypted entry")
                target = target_for(entry.filename, 0 if entry.is_dir() else entry.file_size)
                if target is None:
                    continue
                if entry.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    with archive.open(entry) as stream:
                        copy_entry(stream, target, entry.file_size)
    else:
        with tarfile.open(archive_path, "r|gz") as archive:
            for entry in archive:
                if not entry.isfile() and not entry.isdir():
                    raise ValueError("Runtime TAR contains a link or special file")
                target = target_for(entry.name, 0 if entry.isdir() else entry.size)
                if target is None:
                    continue
                if entry.isdir():
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    with archive.extractfile(entry) as stream:
                        copy_entry(stream, target, entry.size)
    for relative in source["expectedPaths"]:
        if not (destination / relative).is_file():
            raise ValueError(f"Source layout mismatch: {source['name']} missing {relative}")



def prepare_companion_sources(staging):
    """Deploy verified plugin source only; Android python/ ELF payload stays unused.

    The Windows wheelhouse supplies both plugins' dependencies. The prepared data
    is a seed for the later supervisor's persistent/astrbot/data transaction.
    """
    shared = staging / "shared"
    bundle = shared / "bundled-plugins.zip"
    manifest = json.loads((shared / "bundled-plugins.json").read_text(encoding="utf-8"))
    if (manifest.get("schema") != 1 or bundle.stat().st_size != manifest.get("bytes")
            or digest_file(bundle) != manifest.get("sha256")):
        raise ValueError("Shared companion archive does not match its manifest")
    specs = manifest.get("files")
    if not isinstance(specs, dict) or not specs:
        raise ValueError("Shared companion manifest has no files")
    seed = staging / "runtime/astrbot-data-seed"
    seen, folded_names = set(), set()
    portable_prefixes = {}
    with zipfile.ZipFile(bundle) as archive:
        for entry in archive.infolist():
            name = safe_relative(entry.filename).as_posix()
            parts = name.split("/")
            for index in range(1, len(parts) + 1):
                prefix = "/".join(parts[:index])
                previous = portable_prefixes.setdefault(prefix.casefold(), prefix)
                if previous != prefix:
                    raise ValueError("Shared companion archive has case-colliding path components")
            if (entry.is_dir() or name not in specs or name in seen
                    or name.casefold() in folded_names
                    or ((entry.external_attr >> 16) & 0o170000) not in (0, stat.S_IFREG)):
                raise ValueError("Shared companion archive has an unexpected entry")
            seen.add(name)
            folded_names.add(name.casefold())
            spec = specs[name]
            if (entry.file_size != spec.get("bytes") or not 0 <= entry.file_size <= 16 * 1024 * 1024
                    or not re.fullmatch(r"[0-9a-f]{64}", spec.get("sha256", ""))):
                raise ValueError("Shared companion entry size or digest descriptor is invalid")
            target = seed / name if name.startswith("plugins/") else None
            if target is None and not name.startswith("python/"):
                raise ValueError("Unknown companion archive namespace")
            digest = hashlib.sha256()
            if target is not None:
                target.parent.mkdir(parents=True, exist_ok=True)
                output = target.open("xb")
            else:
                output = None
            try:
                with archive.open(entry) as stream:
                    for chunk in iter(lambda: stream.read(BUFFER_BYTES), b""):
                        digest.update(chunk)
                        if output is not None:
                            output.write(chunk)
            finally:
                if output is not None:
                    output.close()
            if digest.hexdigest() != spec["sha256"]:
                raise ValueError("Shared companion file SHA-256 mismatch")
    if seen != set(specs):
        raise ValueError("Shared companion archive is incomplete")
    for plugin in manifest.get("plugins", []):
        identifier = safe_relative(plugin["id"])
        if len(identifier.parts) != 1 or not (seed / "plugins" / plugin["id"] / "metadata.yaml").is_file():
            raise ValueError("Shared companion plugin source is incomplete")
    shutil.copytree(shared / "observer", seed / "plugins/astrbot_plugin_android_observer")
    shutil.copytree(shared / "workbench", seed / "plugins/astrbot_plugin_whaletalk_workbench")


def install_wheels(staging, wheels_source=None):
    if os.name != "nt":
        raise ValueError("Bundled dependency installation requires a Windows x64 build host")
    python = staging / "runtime/python/python.exe"
    wheelhouse = staging / "runtime/wheelhouse"
    lock = wheelhouse / "requirements.lock.txt"
    if wheels_source and wheels_source.get("archive") == "pypi":
        requirements = staging / "runtime/astrbot/requirements.txt"
        if not requirements.is_file():
            raise ValueError("AstrBot requirements.txt is missing before PyPI dependency install")
        environment = {**os.environ, "PYTHONNOUSERSITE": "1", "PIP_CONFIG_FILE": os.devnull,
                       "PIP_DISABLE_PIP_VERSION_CHECK": "1", "PYTHONUTF8": "1"}
        environment.pop("PYTHONPATH", None)
        subprocess.run([str(python), "-I", "-m", "pip", "install", "--prefer-binary",
                        "--no-warn-script-location", "--index-url", wheels_source["url"],
                        "--requirement", str(requirements),
                        "aiocqhttp==1.4.4", "argon2-cffi==25.1.0"], env=environment, check=True)
        for cache_dir in sorted((staging / "runtime/python").rglob("__pycache__"), reverse=True):
            if cache_dir.is_dir():
                shutil.rmtree(cache_dir)
        subprocess.run([str(python), "-I", "-c",
                        f"import sys; sys.path.insert(0, r'{staging / 'runtime/astrbot'}'); "
                        "import astrbot, aiocqhttp, argon2; print('BUNDLED_PYTHON_OK', astrbot.__version__)"],
                       env=environment, check=True)
        for relative in wheels_source.get("expectedPaths", []):
            if not (staging / wheels_source["destination"] / relative).is_file():
                raise ValueError(f"Bundled Python dependency missing expected file: {relative}")
        return
    text = lock.read_text(encoding="utf-8")
    validate_wheel_lock(text)
    environment = {**os.environ, "PYTHONNOUSERSITE": "1", "PIP_CONFIG_FILE": os.devnull,
                   "PIP_NO_INDEX": "1", "PIP_DISABLE_PIP_VERSION_CHECK": "1"}
    environment.pop("PYTHONPATH", None)
    subprocess.run([str(python), "-I", "-m", "pip", "install", "--no-index", "--no-deps",
                    "--require-hashes", "--only-binary=:all:", "--find-links", str(wheelhouse),
                    "--requirement", str(lock)], env=environment, check=True)
    subprocess.run([str(python), "-I", "-m", "pip", "check"], env=environment, check=True)


def validate_wheel_lock(text):
    """Only plain exact package pins and SHA-256 hashes may reach pip."""
    logical_lines = text.replace("\\\n", " ").splitlines()
    requirements = [line.strip() for line in logical_lines if line.strip() and not line.lstrip().startswith("#")]
    pinned = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.-]*(?:\[[A-Za-z0-9_,.-]+\])?==[A-Za-z0-9][A-Za-z0-9.!+_-]*(?:\s+--hash=sha256:[0-9a-f]{64})+")
    if not requirements or any(not pinned.fullmatch(line) for line in requirements):
        raise ValueError("Wheel lock must use only local, exactly pinned hashed requirements")


def manifest_for(staging, lock, mode):
    files = []
    for path in sorted(staging.rglob("*")):
        if path.is_file():
            files.append({"path": path.relative_to(staging).as_posix(), "bytes": path.stat().st_size,
                          "sha256": digest_file(path)})
    astrbot_version = next((s["version"] for s in lock["sources"] if s["name"] == "astrbot"), "4.29.3")
    return {"schemaVersion": 1, "platform": lock["platform"], "version": lock["version"],
            "astrbotVersion": astrbot_version,
            "mode": mode, "runtimeReady": mode == "bundled", "files": files,
            "pendingSources": [source["name"] for source in lock["sources"] if source["verification"] == "pending"]}


def publish_directory(staging, output):
    """Same-filesystem replacement with rollback if publishing the new tree fails."""
    backup = output.with_name(f".{output.name}.{uuid.uuid4().hex}.previous")
    if output.is_symlink() or (output.exists() and not output.is_dir()):
        raise ValueError("Runtime output must be a directory, never a symlink")
    had_previous = output.exists()
    if had_previous:
        output.rename(backup)
    try:
        staging.rename(output)
    except BaseException:
        if had_previous:
            backup.rename(output)
        raise
    if had_previous:
        shutil.rmtree(backup)


def reproducible_zip(directory, target):
    target = Path(target).resolve()
    if target.is_relative_to(directory.resolve()):
        raise ValueError("Archive output must be outside the assembled directory")
    target.parent.mkdir(parents=True, exist_ok=True)
    temporary = target.with_name(f".{target.name}.{uuid.uuid4().hex}.tmp")
    try:
        with zipfile.ZipFile(temporary, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            for path in sorted(directory.rglob("*")):
                if not path.is_file():
                    continue
                info = zipfile.ZipInfo(path.relative_to(directory).as_posix(), (1980, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.create_system = 3
                info.external_attr = 0o100644 << 16
                with path.open("rb") as source, archive.open(info, "w", force_zip64=True) as sink:
                    shutil.copyfileobj(source, sink, BUFFER_BYTES)
        os.replace(temporary, target)
    finally:
        temporary.unlink(missing_ok=True)


def build(output, *, mode="bootstrap", lock_path=DEFAULT_LOCK, cache=None, archive=None):
    if mode not in ("bootstrap", "bundled"):
        raise ValueError("Unknown build mode")
    lock = load_lock(lock_path)
    requested_output = Path(output).expanduser().absolute()
    if requested_output.is_symlink():
        raise ValueError("Runtime output must never be a symlink")
    output = requested_output.resolve()
    # Inside the checkout, generated output is confined to the independent build tree.
    if (output == ROOT or output in ROOT.parents
            or (output.is_relative_to(ROOT) and not output.is_relative_to(ROOT / "desktop/target"))):
        raise ValueError("Refusing to replace a repository source directory; use desktop/target or an external output")
    archive_path = None
    if archive:
        archive_path = Path(archive).expanduser().absolute()
        if (archive_path.is_symlink() or archive_path.resolve().is_relative_to(output)
                or (archive_path.resolve().is_relative_to(ROOT)
                    and not archive_path.resolve().is_relative_to(ROOT / "desktop/target"))):
            raise ValueError("Archive output must be outside the assembled directory and repository sources")
    cache_path = None
    if cache:
        requested_cache = Path(cache).expanduser().absolute()
        cache_path = requested_cache.resolve()
        if (requested_cache.is_symlink() or cache_path.is_relative_to(output)
                or output.is_relative_to(cache_path)
                or (cache_path.is_relative_to(ROOT) and not cache_path.is_relative_to(ROOT / "desktop/target"))):
            raise ValueError("Download cache must be separate from output and repository sources")
    if mode == "bundled":
        pending = [source["name"] for source in lock["sources"] if source["verification"] != "verified"]
        if pending:
            raise ValueError("Bundled runtime requires verified source pins: " + ", ".join(pending))
    output.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=f".{output.name}.staging-", dir=output.parent))
    try:
        copy_shared(staging)
        (staging / "windows-sources.lock.json").write_text(json.dumps(lock, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        if mode == "bundled":
            download_cache = cache_path if cache_path else output.parent / ".windows-runtime-cache"
            wheels_source = None
            for source in lock["sources"]:
                if source["archive"] == "pypi":
                    wheels_source = source
                    continue
                unpack_source(verified_download(source, download_cache), source, staging)
            prepare_companion_sources(staging)
            install_wheels(staging, wheels_source=wheels_source)
        manifest = manifest_for(staging, lock, mode)
        (staging / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        publish_directory(staging, output)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    if archive_path:
        reproducible_zip(output, archive_path)
    return manifest


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-lock", action="store_true")
    parser.add_argument("--mode", choices=("bootstrap", "bundled"), default="bootstrap")
    parser.add_argument("--lock", type=Path, default=DEFAULT_LOCK)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--archive", type=Path)
    args = parser.parse_args(argv)
    try:
        if args.check_lock:
            lock = load_lock(args.lock)
            pending = sum(source["verification"] == "pending" for source in lock["sources"])
            print(f"Windows runtime lock: valid ({len(lock['sources'])} sources, {pending} explicitly pending; bootstrap allowed)")
            return 0
        if args.output is None:
            parser.error("--output is required when assembling a runtime")
        manifest = build(args.output, mode=args.mode, lock_path=args.lock, cache=args.cache, archive=args.archive)
        print(f"Windows {args.mode} runtime assembled: {len(manifest['files'])} verified files at {args.output}")
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"Windows runtime build failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
