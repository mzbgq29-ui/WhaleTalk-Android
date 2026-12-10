#!/usr/bin/env python3
"""Prepare Tauri resources and package the three independent Windows assets."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import tomllib
import urllib.parse
import urllib.request

import build_windows_runtime as runtime_builder

ROOT = Path(__file__).resolve().parents[2]


def release_version(root=ROOT, release_tag=""):
    config = json.loads((root / "desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    cargo = tomllib.loads((root / "desktop/Cargo.toml").read_text(encoding="utf-8"))
    ui = json.loads((root / "desktop/ui/package.json").read_text(encoding="utf-8"))
    lock = runtime_builder.load_lock(root / "runtime/windows-sources.lock.json")
    version = config["version"]
    if (not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", version)
            or any(v != version for v in (cargo["workspace"]["package"]["version"],
                                         ui["version"], lock["version"]))):
        raise ValueError("Windows Cargo, Tauri, UI and runtime lock versions must agree")
    if release_tag and release_tag not in (f"v{version}", f"windows-v{version}"):
        raise ValueError(f"release_tag must be v{version} or windows-v{version} for this checkout")
    return version


def selected_lock(url, digest, destination):
    """An optional complete source descriptor, never an unchecked runtime ZIP."""
    if not url and not digest:
        return runtime_builder.DEFAULT_LOCK
    parsed = urllib.parse.urlsplit(url)
    if (parsed.scheme != "https" or not parsed.hostname or parsed.username
            or parsed.password or parsed.fragment
            or not re.fullmatch(r"[0-9a-fA-F]{64}", digest)):
        raise ValueError("Provide both a credential-free HTTPS runtime_lock_url and its SHA-256")
    request = urllib.request.Request(url, headers={"User-Agent": "WhaleTalk-Windows-Release"})
    with urllib.request.urlopen(request, timeout=60) as response:
        if urllib.parse.urlsplit(response.url).scheme != "https":
            raise ValueError("Runtime lock redirected outside HTTPS")
        content = response.read(1024 * 1024 + 1)
    if len(content) > 1024 * 1024 or hashlib.sha256(content).hexdigest() != digest.lower():
        raise ValueError("Runtime lock size or SHA-256 mismatch")
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(content)
    runtime_builder.load_lock(destination)
    return destination


def prepare(runtime, config, mode, *, release_tag="", lock_url="", lock_sha256=""):
    version = release_version(release_tag=release_tag)
    lock_path = selected_lock(lock_url, lock_sha256, config.parent / "windows-selected.lock.json")
    if runtime_builder.load_lock(lock_path)["version"] != version:
        raise ValueError("Selected runtime lock version differs from desktop version")
    runtime_builder.build(runtime, mode=mode, lock_path=lock_path)
    # Resource map directories preserve their children directly beside the .exe.
    # This is the immutable resource root AppPaths expects in both distributions.
    config.parent.mkdir(parents=True, exist_ok=True)
    tauri_dir = (ROOT / "desktop/src-tauri").resolve()
    resolved_runtime = runtime.resolve()
    try:
        resource_root = os.path.relpath(resolved_runtime, tauri_dir).replace("\\", "/")
    except ValueError:
        resource_root = resolved_runtime.as_posix()
    resources = {}
    if resolved_runtime.is_dir():
        for child in sorted(resolved_runtime.iterdir(), key=lambda p: p.name):
            if child.is_dir():
                resources[f"{resource_root}/{child.name}/"] = f"{child.name}/"
            else:
                resources[f"{resource_root}/{child.name}"] = child.name
    if not resources:
        resources = {f"{resource_root}/": ""}
    override = {
        "bundle": {
            "resources": resources,
            "windows": {
                "webviewInstallMode": {"type": "downloadBootstrapper", "silent": True},
            },
        }
    }
    config.write_text(json.dumps(override, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as stream:
            stream.write(f"version={version}\n")
    return version


def verify_payload(runtime):
    manifest = json.loads((runtime / "manifest.json").read_text(encoding="utf-8"))
    if (manifest.get("schemaVersion") != 1 or manifest.get("platform") != "windows-x86_64"
            or manifest.get("mode") not in ("bootstrap", "bundled")
            or manifest.get("runtimeReady") != (manifest["mode"] == "bundled")):
        raise ValueError("Invalid Windows runtime manifest")
    expected = {"manifest.json"}
    for entry in manifest["files"]:
        relative = runtime_builder.safe_relative(entry["path"]).as_posix()
        if relative in expected:
            raise ValueError("Duplicate runtime manifest entry")
        expected.add(relative)
        path = runtime / relative
        if (path.is_symlink() or not path.is_file() or path.stat().st_size != entry["bytes"]
                or runtime_builder.digest_file(path) != entry["sha256"]):
            raise ValueError(f"Runtime manifest mismatch: {relative}")
    actual = set()
    for path in runtime.rglob("*"):
        if path.is_symlink():
            raise ValueError("Runtime payload contains a symlink")
        if path.is_file():
            actual.add(path.relative_to(runtime).as_posix())
    if actual != expected:
        raise ValueError("Runtime payload contains unlisted or missing files")
    return manifest


def package(runtime, binary, installer_dir, dist):
    version = release_version()
    manifest = verify_payload(runtime)
    if manifest["version"] != version:
        raise ValueError("Runtime manifest version differs from desktop version")
    installers = list(installer_dir.glob("*-setup.exe"))
    if len(installers) != 1:
        raise ValueError("Expected exactly one freshly built NSIS setup executable")
    for path in (binary, installers[0]):
        with path.open("rb") as stream:
            if stream.read(2) != b"MZ":
                raise ValueError(f"Not a Windows executable: {path}")
    dist.mkdir(parents=True, exist_ok=True)
    prefix = f"WhaleTalk-Windows-{version}"
    setup = dist / f"{prefix}-x64-setup.exe"
    portable = dist / f"{prefix}-x64-portable.zip"
    sums = dist / f"{prefix}-SHA256.txt"
    shutil.copyfile(installers[0], setup)
    if manifest["mode"] == "bundled" and setup.stat().st_size < 50 * 1024 * 1024:
        raise ValueError(
            f"Bundled NSIS installer is unexpectedly small ({setup.stat().st_size} bytes); "
            "runtime directories were not embedded"
        )
    with tempfile.TemporaryDirectory(prefix="whaletalk-portable-", dir=dist.parent) as temporary:
        stage = Path(temporary) / "portable"
        shutil.copytree(runtime, stage)
        shutil.copyfile(binary, stage / "WhaleTalk.exe")
        (stage / "portable.flag").write_bytes(b"")
        (stage / "PORTABLE-README.txt").write_text(
            f"WhaleTalk {version} Windows x64\nRuntime mode: {manifest['mode']}\n"
            "Extract the entire ZIP into a writable folder, then run WhaleTalk.exe.\n"
            "Data is stored beside this executable in data/; keep portable.flag.\n"
            "Microsoft Edge WebView2 Runtime must already be installed.\n"
            "Executables are unsigned; SHA-256 verifies bytes, not publisher identity.\n"
            + ("Bootstrap preview: verified full runtime required before services can start.\n"
               if manifest["mode"] == "bootstrap" else "Bundled: all six runtime sources verified.\n"),
            encoding="utf-8",
        )
        runtime_builder.reproducible_zip(stage, portable)
    # Match Android deliver.py: lowercase SHA-256, two spaces, basename, LF.
    sums.write_text("".join(f"{runtime_builder.digest_file(path)}  {path.name}\n"
                            for path in (setup, portable)), encoding="utf-8", newline="\n")
    return [setup, portable, sums]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    prepare_parser = commands.add_parser("prepare")
    prepare_parser.add_argument("--runtime", type=Path, required=True)
    prepare_parser.add_argument("--config", type=Path, required=True)
    prepare_parser.add_argument("--mode", choices=("bootstrap", "bundled"), default="bootstrap")
    prepare_parser.add_argument("--release-tag", default=os.environ.get("RELEASE_TAG", ""))
    prepare_parser.add_argument("--lock-url", default=os.environ.get("RUNTIME_LOCK_URL", ""))
    prepare_parser.add_argument("--lock-sha256", default=os.environ.get("RUNTIME_LOCK_SHA256", ""))
    package_parser = commands.add_parser("package")
    package_parser.add_argument("--runtime", type=Path, required=True)
    package_parser.add_argument("--binary", type=Path, required=True)
    package_parser.add_argument("--installer-dir", type=Path, required=True)
    package_parser.add_argument("--dist", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "prepare":
            print("Prepared Windows version:", prepare(
                args.runtime, args.config, args.mode, release_tag=args.release_tag,
                lock_url=args.lock_url, lock_sha256=args.lock_sha256))
        else:
            for path in package(args.runtime, args.binary, args.installer_dir, args.dist):
                print(path)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"Windows release packaging failed: {error}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
