#!/usr/bin/env python3
"""Validate one immutable Android + Windows candidate and promote its exact files."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import tomllib
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[2]
REPORTS = {"android.commit", "windows.commit", "apk-verification.json"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def archive_hash(archive, name):
    with archive.open(name) as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def versions(root):
    props = dict(line.split("=", 1) for line in (root / "gradle.properties").read_text().splitlines()
                 if "=" in line and not line.startswith("#"))
    version = props["appVersionName"]
    code = int(props["appVersionCode"])
    require(re.fullmatch(r"\d+\.\d+\.\d+", version) and props["applicationIdOverride"] == "dev.whaletalk.android",
            "Expected stable Android application ID and version")
    if version == "2.0.0":
        require(code == 100913, "Unexpected Android 2.0 version code")
    if version == "2.1.0":
        require(code == 100914, "Unexpected Android 2.1 version code")
    if version == "2.2.0":
        require(code == 100915, "Unexpected Android 2.2 version code")
    desktop = root / "desktop"
    npm = read_json(desktop / "ui/package-lock.json")
    cargo = tomllib.loads((desktop / "Cargo.toml").read_text(encoding="utf-8"))
    crates = tomllib.loads((desktop / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    values = [cargo["workspace"]["package"]["version"], read_json(desktop / "src-tauri/tauri.conf.json")["version"],
              read_json(desktop / "ui/package.json")["version"], npm["version"], npm["packages"][""]["version"],
              read_json(root / "runtime/windows-sources.lock.json")["version"]]
    for name in ("whaletalk-core", "whaletalk-desktop"):
        require([p["version"] for p in crates if p["name"] == name] == [version], f"Unexpected lock for {name}")
    require(set(values) == {version}, "Android and Windows versions disagree")
    return version, code


def release_notes(text, version, code):
    headers = list(re.finditer(r"^##[ \t]+(.+)$", text, re.M))
    matches = [i for i, h in enumerate(headers) if re.match(rf"v{re.escape(version)}(?:$|[ （(])", h[1])]
    require(len(matches) == 1, "Expected exactly one section for this version")
    index = matches[0]
    header = headers[index]
    require(header[1] == f"v{version}（鲸语 WhaleTalk）", "Unexpected changelog heading")
    end = headers[index+1].start() if index+1 < len(headers) else len(text)
    body = text[header.end():end].strip()
    require(re.findall(r"版本代码\s*(\d+)", body) == [str(code)], "Missing or inconsistent update code")
    return body


def names(version):
    android = f"WhaleTalk-Android-{version}"
    windows = f"WhaleTalk-Windows-{version}"
    return {
        f"WhaleTalk-{version}-SHA256.txt": [f"{android}-arm64-v8a.apk", f"{android}-arm64-v8a.zip", f"{android}-source.zip"],
        f"{windows}-SHA256.txt": [f"{windows}-x64-setup.exe", f"{windows}-x64-portable.zip"],
    }


def inventory(folder, version, sha):
    groups = names(version)
    expected = set(groups).union(*groups.values())
    actual = {f.name for f in folder.iterdir()}
    require(actual == expected | REPORTS, f"Wrong file set: {sorted(actual ^ (expected | REPORTS))}")
    require(re.fullmatch("[0-9a-f]{40}", sha), "Expected a full commit SHA")
    for platform in ("android", "windows"):
        require((folder / f"{platform}.commit").read_text().strip() == sha, f"Mixed {platform} commit")
    results = {}
    for name in sorted(expected):
        path = folder / name
        require(path.is_file() and not path.is_symlink() and path.stat().st_size > 0, f"Missing or empty {name}")
        results[name] = {"size": path.stat().st_size, "digest": "sha256:" + file_hash(path)}
    for manifest, files in groups.items():
        entries = (folder / manifest).read_text(encoding="utf-8").splitlines()
        require(sorted(entries) == sorted(results[name]["digest"][7:] + "  " + name for name in files),
                f"Invalid or incomplete checksums in {manifest}")
    return results


def validate_android(root, folder, files, version, code, results):
    apk, zipped, source = files
    data = read_json(folder / "apk-verification.json")
    expected = dict(apk=apk, applicationId="dev.whaletalk.android", versionName=version, versionCode=code,
                    debuggable=False, abi="arm64-v8a", schemes=["v1", "v2", "v3"],
                    bytes=results[apk]["size"], sha256=results[apk]["digest"][7:])
    require(all(data.get(key) == value for key, value in expected.items()), "Incorrect APK or signature report")
    require(data["upgrade"] and data["nativeBuild"] and re.fullmatch("[0-9a-f]{64}", data["certificateSHA256"]),
            "Missing old certificate, upgrade or native build check")
    with zipfile.ZipFile(folder / zipped) as archive:
        require(archive.namelist() == [apk] and archive_hash(archive, apk) == data["sha256"], "APK ZIP mismatch")
    runtime = ["assets/runtime/" + name for name in ("whaletalk_chat.py", "initial_persona.py", "mobile_imports.py",
                                                    "launch_astrbot.py", "bigfish_snowluma.py")]
    with zipfile.ZipFile(folder / apk) as archive:
        for relative in runtime:
            require(archive.read(relative) == (root / "app/src/main" / relative).read_bytes(),
                    f"Android startup asset mismatch: {relative}")
    with zipfile.ZipFile(folder / source) as archive:
        require(archive.testzip() is None, "Source ZIP integrity failure")
        for relative in ["gradle.properties", "desktop/Cargo.lock", "docs/CHANGELOG.md", "tools/build_support/release_gate.py",
                         "app/src/main/java/io/astrbot/android/StudioOnboarding.kt", "desktop/ui/src/pages/Chat.tsx",
                         *("app/src/main/" + name for name in runtime)]:
            require(archive.read("BigFish-Android/" + relative) == (root / relative).read_bytes(),
                    f"Source ZIP mismatch: {relative}")


def validate_windows(root, folder, files, version):
    setup, portable = files
    with (folder / setup).open("rb") as stream:
        require(stream.read(2) == b"MZ" and (folder / setup).stat().st_size > 50 * 1024**2, "Invalid NSIS setup")
    with zipfile.ZipFile(folder / portable) as archive:
        manifest = json.loads(archive.read("manifest.json"))
        require(manifest.get("schemaVersion") == 1 and manifest.get("version") == version
                and manifest.get("platform") == "windows-x86_64" and manifest.get("mode") == "bundled"
                and manifest.get("runtimeReady") is True and manifest.get("pendingSources") == [],
                "Expected full Windows x64 runtime")
        required = {"manager/patches/whaletalk_chat.py", "manager/launch_astrbot_win.py", "shared/observer/main.py"}
        lock = read_json(root / "runtime/windows-sources.lock.json")
        for source in lock["sources"]:
            required.update(source["destination"] + "/" + name for name in source["expectedPaths"])
        payload = manifest["files"]
        indexed = {f["path"] for f in payload}
        require(len(indexed) == len(payload) and required <= indexed, f"Incomplete runtime: {required - indexed}")
        expected = indexed | {"manifest.json", "WhaleTalk.exe", "portable.flag", "PORTABLE-README.txt"}
        require(set(archive.namelist()) == expected and len(archive.namelist()) == len(expected), "Portable file list mismatch")
        with archive.open("WhaleTalk.exe") as program:
            require(program.read(2) == b"MZ", "Missing Windows binary")
        for entry in payload:
            name = entry["path"]
            require(archive.getinfo(name).file_size == entry["bytes"] and archive_hash(archive, name) == entry["sha256"],
                    f"Portable runtime hash mismatch: {name}")
        require(archive.read("manager/patches/whaletalk_chat.py") ==
                (root / "app/src/main/assets/runtime/whaletalk_chat.py").read_bytes(), "Windows guard mismatch")


def validate(root, folder, version, code, sha):
    result = inventory(folder, version, sha)
    android, windows = names(version).values()
    validate_android(root, folder, android, version, code, result)
    validate_windows(root, folder, windows, version)
    return result


def api(path, method="GET", body=None):
    command = ["gh", "api", "--method", method, f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"]
    if body is not None:
        command.extend(["--input", "-"])
    result = subprocess.run(command, input=json.dumps(body).encode() if body is not None else None,
                            stdout=subprocess.PIPE, check=False)
    if result.returncode:
        message = json.loads(result.stdout or b"{}").get("message", "request failed")
        raise RuntimeError(f"{method} {path}: {message}")
    return json.loads(result.stdout)


def check_main(sha):
    require(api("git/ref/heads/main")["object"]["sha"] == sha, "main does not point to this commit")


def matching_runs(runs, repo, sha, tag):
    return [run["id"] for run in runs if run.get("head_sha") == sha and run.get("event") == "push"
            and run.get("conclusion") == "success" and run.get("status") == "completed"
            and run.get("head_repository", {}).get("full_name") == repo
            and run.get("path") == ".github/workflows/publish.yml"
            and re.fullmatch(rf"verify/{re.escape(tag)}(?:-\d+)?", run.get("head_branch", ""))]


def candidate_run(sha, tag):
    check_main(sha)
    repo = os.environ["GITHUB_REPOSITORY"]
    records = api(f"actions/workflows/publish.yml/runs?event=push&head_sha={sha}&status=success&per_page=100")
    candidates = matching_runs(records["workflow_runs"], repo, sha, tag)
    require(candidates, "No successful verification run for this exact commit")
    run_id = max(candidates)
    artifacts = api(f"actions/runs/{run_id}/artifacts?per_page=100")["artifacts"]
    for platform in ("Android", "Windows"):
        found = [a for a in artifacts if a["name"] == f"WhaleTalk-{platform}-{sha}"]
        require(len(found) == 1 and not found[0]["expired"], f"No live {platform} candidate for {run_id}")
    return run_id


def check_assets(release, expected, complete=True):
    assets = release["assets"]
    uploaded = {a["name"] for a in assets}
    require(len(uploaded) == len(assets) and uploaded <= set(expected), "Unexpected or duplicate release files")
    for asset in assets:
        name = asset["name"]
        require(asset["state"] == "uploaded" and asset["size"] == expected[name]["size"] and
                asset.get("digest") == expected[name]["digest"], f"Incorrect release file: {name}")
    if complete:
        require(uploaded == set(expected), "Missing release assets")
    return set(expected) - uploaded


def check_draft(release, sha, tag, results):
    require(release["draft"] is True, "An already published release cannot be overwritten")
    require(release["target_commitish"] == sha and release["tag_name"] == tag, "Unrelated release draft")
    return check_assets(release, results, complete=False)


def push_asset(release_id, path):
    # A single request for each missing file. Do not retry an ambiguous write.
    import http.client
    import urllib.parse
    url = f"/repos/{os.environ['GITHUB_REPOSITORY']}/releases/{release_id}/assets?" + urllib.parse.urlencode({"name": path.name})
    conn = http.client.HTTPSConnection("uploads.github.com", timeout=600)
    try:
        headers = {"Authorization": "Bearer " + os.environ["GH_TOKEN"], "User-Agent": "WhaleTalk-Release",
                   "Content-Type": "application/octet-stream", "Content-Length": str(path.stat().st_size)}
        with path.open("rb") as stream:
            conn.request("POST", url, stream, headers)
            response = conn.getresponse()
            require(response.status == 201, f"Upload of {path.name} failed ({response.status})")
            return json.load(response)
    finally:
        conn.close()


def find_tag(tag):
    refs = api(f"git/matching-refs/tags/{tag}")
    return next((r["object"] for r in refs if r["ref"] == f"refs/tags/{tag}"), None)


def promote(folder, sha, tag, notes, results):
    check_main(sha)
    matches = [r for r in api("releases?per_page=100") if r["tag_name"] == tag]
    require(len(matches) <= 1, "Ambiguous release")
    require(find_tag(tag) is None, "Refusing to overwrite an existing tag")
    title = f"鲸语 WhaleTalk {tag} · Android & Windows"
    spec = dict(tag_name=tag, target_commitish=sha, name=title, body=notes, draft=True, prerelease=False)
    draft = matches[0] if matches else api("releases", "POST", spec)
    missing = check_draft(draft, sha, tag, results)
    for name in sorted(missing):
        print(f"Uploading {name}", flush=True)
        uploaded = push_asset(draft["id"], folder / name)
        check_assets({"assets": [uploaded]}, {name: results[name]})
    path = f"releases/{draft['id']}"
    verified = api(path)
    require(not check_draft(verified, sha, tag, results), "Release upload incomplete")
    check_main(sha)
    require(find_tag(tag) is None, "Tag changed before publication")
    released = api(path, "PATCH", dict(spec, draft=False, make_latest="true"))
    require(not released["draft"] and released["tag_name"] == tag, "Release was not promoted")
    print(released["html_url"], flush=True)


def check_download(asset, meta, tag):
    url = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases/download/{tag}/{asset['name']}"
    require(asset["browser_download_url"] == url, "Unexpected public download URL")
    for attempt in range(4):
        try:
            digest = hashlib.sha256()
            size = 0
            with urllib.request.urlopen(url, timeout=180) as response:
                while block := response.read(1024 * 1024):
                    size += len(block)
                    digest.update(block)
            require(size == meta["size"] and "sha256:" + digest.hexdigest() == meta["digest"],
                    f"Public checksum mismatch: {asset['name']}")
            print(f"Downloaded and verified {asset['name']} {size} {digest.hexdigest()}", flush=True)
            return
        except OSError:
            if attempt == 3:
                raise
            time.sleep(10 * (attempt + 1))


def confirm_public(sha, tag, notes, results):
    for _ in range(12):
        latest = api("releases/latest")
        ref = find_tag(tag)
        if latest["tag_name"] == tag and ref:
            break
        time.sleep(5)
    require(ref and ref["sha"] == sha and ref["type"] == "commit", "Public tag mismatch")
    require(latest["tag_name"] == tag and not latest["prerelease"] and not latest["draft"] and
            latest["target_commitish"] == sha and latest["body"].replace("\r\n", "\n").strip() == notes,
            "Public Latest version or notes mismatch")
    check_assets(latest, results)
    for asset in latest["assets"]:
        check_download(asset, results[asset["name"]], tag)


def main(mode, folder):
    sha = os.environ["GITHUB_SHA"]
    version, code = versions(ROOT)
    tag = "v" + version
    notes = release_notes((ROOT / "docs/CHANGELOG.md").read_text(encoding="utf-8"), version, code)
    phase = "verify" if mode == "verify" else "release"
    require(re.fullmatch(rf"{phase}/{re.escape(tag)}(?:-\d+)?", os.environ["GITHUB_REF_NAME"]), "Incorrect release branch")
    if mode == "select":
        run_id = candidate_run(sha, tag)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"run_id={run_id}", file=output)
        print(f"Reusing verified run {run_id} for {sha}")
        return
    require(mode in ("verify", "publish", "confirm"), "Invalid command")
    results = validate(ROOT, folder, version, code, sha)
    print(json.dumps(results, indent=2), flush=True)
    if mode == "publish":
        require(str(candidate_run(sha, tag)) == os.environ["VERIFIED_RUN"], "Selected run changed")
        promote(folder, sha, tag, notes, results)
    if mode in ("publish", "confirm"):
        confirm_public(sha, tag, notes, results)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as output:
        print(f"## {tag} · {mode}\n\nCommit `{sha}`\n\n| File | Bytes | SHA-256 |\n|---|---:|---|", file=output)
        for name, info in results.items():
            print(f"| {name} | {info['size']} | `{info['digest'][7:]}` |", file=output)


if __name__ == "__main__":
    try:
        main(sys.argv[1], Path(sys.argv[2]))
    except Exception as exc:
        print("::error title=Release gate::" + str(exc).replace("\n", " ")[:500], flush=True)
        raise
