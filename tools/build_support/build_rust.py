#!/usr/bin/env python3
"""Build and verify the manager's Rust JNI core; CI supplies Rust and the Android NDK."""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[2]
CRATE = ROOT / "native/rust"
TARGET = CRATE / "target"
JNI = TARGET / "android-jni"
ASSETS = TARGET / "android-assets"
NDK_VERSION = "27.2.12479018"
API = 26
ABIS = {
    "arm64-v8a": ("aarch64-linux-android", "aarch64-linux-android", 183),
    "x86_64": ("x86_64-linux-android", "x86_64-linux-android", 62),
}
LIBRARY = "libwhaletalk_core.so"


def run(*command: str | Path, **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(list(map(str, command)), cwd=ROOT, check=True, **kwargs)


def sha(path: Path) -> str:
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def source_sha() -> str:
    result = hashlib.sha256()
    paths = [CRATE / "Cargo.toml", CRATE / "Cargo.lock", ROOT / "rust-toolchain.toml"]
    paths += sorted((CRATE / "src").rglob("*.rs"))
    for path in paths:
        result.update(path.relative_to(ROOT).as_posix().encode() + b"\0")
        result.update(path.read_bytes())
        result.update(b"\0")
    return result.hexdigest()


def toolchain() -> tuple[Path, str]:
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    ndk = Path(os.environ["ANDROID_NDK_HOME"]) if "ANDROID_NDK_HOME" in os.environ else (
        Path(sdk) / "ndk" / NDK_VERSION if sdk else None
    )
    if ndk is None or not ndk.is_dir():
        raise ValueError(f"Install Android NDK {NDK_VERSION} on the CI runner")
    revision = next(line.partition("=")[2].strip() for line in (ndk / "source.properties").read_text().splitlines()
                    if line.startswith("Pkg.Revision"))
    if revision != NDK_VERSION:
        raise ValueError(f"Expected NDK {NDK_VERSION}, found {revision}")
    binaries = ndk / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    if not (binaries / "llvm-strip").is_file():
        raise ValueError("This cloud build helper requires a Linux x86_64 NDK runner")
    return binaries, revision


def elf(data: bytes, machine: int) -> list[int]:
    if data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("Rust JNI library must be a little-endian 64-bit ELF")
    if struct.unpack_from("<H", data, 18)[0] != machine:
        raise ValueError("Rust JNI ELF architecture differs from the APK ABI")
    program_offset = struct.unpack_from("<Q", data, 32)[0]
    entry_size, count = struct.unpack_from("<HH", data, 54)
    alignments = []
    for index in range(count):
        at = program_offset + index * entry_size
        kind, _flags, offset, address, _physical, _file_size, _memory_size, alignment = struct.unpack_from("<IIQQQQQQ", data, at)
        if kind == 1:
            if alignment < 16384 or offset % alignment != address % alignment:
                raise ValueError("Rust JNI LOAD segment does not support 16 KiB pages")
            alignments.append(alignment)
    if not alignments:
        raise ValueError("Rust JNI library has no LOAD segments")
    return alignments


def build(abis: list[str], host: bool) -> None:
    if not (CRATE / "Cargo.lock").is_file():
        raise ValueError("Resolve and commit native/rust/Cargo.lock before a reproducible build")
    TARGET.mkdir(parents=True, exist_ok=True)
    cargo = ["cargo", "build", "--locked", "--release", "--manifest-path", str(CRATE / "Cargo.toml")]
    environment = dict(os.environ, CARGO_TARGET_DIR=str(TARGET))
    if host:
        run(*cargo, env=environment)
    programs = []
    if abis:
        binaries, revision = toolchain()
        for abi in abis:
            triple, compiler, machine = ABIS[abi]
            target_env = dict(environment)
            target_env[f"CARGO_TARGET_{triple.upper().replace('-', '_')}_LINKER"] = str(binaries / f"{compiler}{API}-clang")
            target_env[f"AR_{triple.replace('-', '_')}"] = str(binaries / "llvm-ar")
            target_env[f"CC_{triple.replace('-', '_')}"] = str(binaries / f"{compiler}{API}-clang")
            target_env["RUSTFLAGS"] = " ".join(filter(None, [os.environ.get("RUSTFLAGS"), "-C link-arg=-Wl,-z,max-page-size=16384"]))
            run(*cargo, "--target", triple, env=target_env)
            destination = JNI / abi / LIBRARY
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(TARGET / triple / "release" / LIBRARY, destination)
            run(binaries / "llvm-strip", "--strip-unneeded", destination)
            exports = run(binaries / "llvm-nm", "--dynamic", "--defined-only", destination,
                          capture_output=True, text=True).stdout
            symbols = sorted({parts[-1] for line in exports.splitlines()
                              if (parts := line.split()) and parts[-1].startswith("Java_")})
            if not symbols:
                raise ValueError("The Rust shared library exports no JNI entry points")
            programs.append({"abi": abi, "target": triple, "file": f"lib/{abi}/{LIBRARY}", "sha256": sha(destination),
                             "bytes": destination.stat().st_size, "jniExports": symbols,
                             "loadSegmentAlignments": elf(destination.read_bytes(), machine)})
        record = {"schema": 1, "rustVersion": run("rustc", "--version", capture_output=True, text=True).stdout.strip(),
                  "ndkVersion": revision, "api": API, "cargoLockSha256": sha(CRATE / "Cargo.lock"),
                  "sourceSha256": source_sha(), "programs": programs}
        (TARGET / "rust-build.json").write_text(json.dumps(record, indent=2) + "\n")
        ASSETS.mkdir(parents=True, exist_ok=True)
        (ASSETS / "rust-build.json").write_text(json.dumps(record, indent=2) + "\n")
        print(json.dumps(record, indent=2))


def zip_item(archive: zipfile.ZipFile, name: str, data: bytes) -> None:
    info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o100644 << 16
    archive.writestr(info, data)


def notices(merge: Path | None) -> None:
    """Retain exact Cargo dependency source and license text; no network at app runtime."""
    TARGET.mkdir(parents=True, exist_ok=True)
    vendor = TARGET / "vendor"
    if vendor.exists():
        shutil.rmtree(vendor)
    run("cargo", "vendor", "--locked", "--versioned-dirs", "--manifest-path", CRATE / "Cargo.toml", vendor)
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--manifest-path", CRATE / "Cargo.toml",
                              capture_output=True, text=True).stdout)
    packages = sorted((p for p in metadata["packages"] if p.get("source")), key=lambda p: (p["name"], p["version"]))
    license_files: dict[str, bytes] = {}
    records = []
    source_archive = TARGET / "rust-dependency-sources.zip"
    with zipfile.ZipFile(source_archive, "w", compresslevel=6) as sources:
        zip_item(sources, "Cargo.lock", (CRATE / "Cargo.lock").read_bytes())
        zip_item(sources, "Cargo.toml", (CRATE / "Cargo.toml").read_bytes())
        for package in packages:
            name = f"{package['name']}-{package['version']}"
            directory = vendor / name
            if not directory.is_dir():
                raise ValueError(f"Missing locked vendored source {name}")
            checksum = json.loads((directory / ".cargo-checksum.json").read_text())
            licenses = []
            for path in sorted(directory.rglob("*")):
                if path.is_symlink():
                    raise ValueError(f"Unexpected symlink in vendored source {path}")
                if not path.is_file():
                    continue
                relative = path.relative_to(directory).as_posix()
                content = path.read_bytes()
                expected = checksum["files"].get(relative)
                if expected and hashlib.sha256(content).hexdigest() != expected:
                    raise ValueError(f"Vendored source differs from Cargo checksum: {name}/{relative}")
                zip_item(sources, f"vendor/{name}/{relative}", content)
                leaf = path.name.upper()
                if leaf.startswith(("LICENSE", "COPYING", "NOTICE", "UNLICENSE")) or relative == package.get("license_file"):
                    key = f"rust/{name}/{relative}"
                    license_files[key] = content
                    licenses.append(key)
            records.append({"name": package["name"], "version": package["version"], "license": package.get("license"),
                            "repository": package.get("repository"), "source": package["source"],
                            "cargoPackageSha256": checksum["package"], "notices": licenses})
    inventory = {"schema": 1, "cargoLockSha256": sha(CRATE / "Cargo.lock"), "packages": records,
                 "sourceArchive": source_archive.name, "sourceArchiveSha256": sha(source_archive)}
    inventory_bytes = (json.dumps(inventory, indent=2) + "\n").encode()
    license_files["rust/inventory.json"] = inventory_bytes
    notice_dir = ASSETS / "third-party"
    notice_dir.mkdir(parents=True, exist_ok=True)
    (notice_dir / "rust-inventory.json").write_bytes(inventory_bytes)
    with zipfile.ZipFile(notice_dir / "rust-notices.zip", "w", compresslevel=6) as output:
        for name, content in sorted(license_files.items()):
            zip_item(output, name, content)
    if merge is not None:
        path = merge / "notices.zip"
        manifest_path = merge / "manifest.json"
        manifest = json.loads(manifest_path.read_text())
        with tempfile.NamedTemporaryFile(dir=merge, suffix=".zip", delete=False) as temporary:
            temporary_path = Path(temporary.name)
        try:
            with zipfile.ZipFile(path) as previous, zipfile.ZipFile(temporary_path, "w", compresslevel=6) as output:
                for name in sorted(previous.namelist()):
                    if not name.startswith("rust/"):
                        zip_item(output, name, previous.read(name))
                for name, content in sorted(license_files.items()):
                    zip_item(output, name, content)
            temporary_path.replace(path)
        finally:
            temporary_path.unlink(missing_ok=True)
        with zipfile.ZipFile(path) as archive:
            manifest["names"] = sorted(archive.namelist())
        manifest["noticesSha256"] = sha(path)
        manifest["rustCargoLockSha256"] = inventory["cargoLockSha256"]
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps({"packages": len(records), "notices": len(license_files), "sourceArchive": str(source_archive),
                      "sourceArchiveSha256": inventory["sourceArchiveSha256"]}, indent=2))


def verify_apk(apk: Path, report: Path) -> None:
    build_record = json.loads((TARGET / "rust-build.json").read_text())
    if build_record["sourceSha256"] != source_sha() or build_record["cargoLockSha256"] != sha(CRATE / "Cargo.lock"):
        raise ValueError("Rust build record does not match the current locked source tree")
    with zipfile.ZipFile(apk) as archive:
        if json.loads(archive.read("assets/rust-build.json")) != build_record:
            raise ValueError("APK Rust build record differs from the fresh build")
        for program in build_record["programs"]:
            payload = archive.read(program["file"])
            if hashlib.sha256(payload).hexdigest() != program["sha256"]:
                raise ValueError("APK Rust library differs from the fresh cloud build")
            elf(payload, ABIS[program["abi"]][2])
            for symbol in program["jniExports"]:
                if symbol.encode() + b"\0" not in payload:
                    raise ValueError(f"JNI export missing from packaged library: {symbol}")
        inventory = json.loads(archive.read("assets/third-party/rust-inventory.json"))
        if inventory["cargoLockSha256"] != build_record["cargoLockSha256"]:
            raise ValueError("APK Rust dependency inventory differs from Cargo.lock")
        with zipfile.ZipFile(io.BytesIO(archive.read("assets/third-party/rust-notices.zip"))) as notices_zip:
            if not all(name in notices_zip.namelist() for package in inventory["packages"] for name in package["notices"]):
                raise ValueError("APK Rust license notice is missing")
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_text(json.dumps({"apk": apk.name, "status": "verified", "build": build_record,
                                  "dependencyPackages": len(inventory["packages"])}, indent=2) + "\n")
    print(report.read_text())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    build_args = commands.add_parser("build")
    build_args.add_argument("--abis", nargs="*", choices=ABIS, default=[])
    build_args.add_argument("--host", action="store_true")
    notice_args = commands.add_parser("notices")
    notice_args.add_argument("--merge-notices", type=Path)
    verify_args = commands.add_parser("verify-apk")
    verify_args.add_argument("--apk", type=Path, required=True)
    verify_args.add_argument("--report", type=Path, default=ROOT / "validation/rust-native-verification.json")
    arguments = parser.parse_args()
    if arguments.command == "build":
        build(arguments.abis, arguments.host)
    elif arguments.command == "notices":
        notices(arguments.merge_notices)
    else:
        verify_apk(arguments.apk, arguments.report)
