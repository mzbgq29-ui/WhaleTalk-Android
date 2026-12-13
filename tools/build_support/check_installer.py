"""Read NSIS resources without launching the desktop app or registering an installation."""
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def fingerprint(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(dist, runtime):
    installer, = dist.glob("*-setup.exe")
    manifest = json.loads((runtime / "manifest.json").read_text(encoding="utf8"))
    if manifest.get("mode") != "bundled" or not manifest.get("runtimeReady") or manifest["pendingSources"]:
        raise ValueError("A complete runtime is required for the installer")
    with tempfile.TemporaryDirectory(prefix="wt-nsis-") as temp:
        executable = shutil.which("7z") or r"C:\Program Files\7-Zip\7z.exe"
        subprocess.run([executable, "x", "-y", "-bd", "-bso0", f"-o{temp}", str(installer)], check=True)
        expected = fingerprint(runtime / "manifest.json")
        matches = [p.parent for p in Path(temp).rglob("manifest.json") if fingerprint(p) == expected]
        if len(matches) != 1:
            raise ValueError(f"Expected one embedded runtime manifest, found {len(matches)}")
        folder = matches[0]
        binary_hash = fingerprint(runtime.parent / "release/whaletalk-desktop.exe")
        if not any(fingerprint(p) == binary_hash for p in folder.glob("*.exe")):
            raise ValueError("Missing desktop binary or mismatch with portable build")
        for entry in manifest["files"]:
            path = folder / entry["path"]
            if not path.is_file() or path.stat().st_size != entry["bytes"] or fingerprint(path) != entry["sha256"]:
                raise ValueError(f"Missing or changed installer payload: {entry['path']}")
        print(f"Verified embedded program and {len(manifest['files'])} runtime files in NSIS")


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]))
