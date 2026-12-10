"""Private AstrBot first-login assistance, executed by the bundled Python only."""
import hashlib
import hmac
import json
import os
from pathlib import Path
import secrets
import sys
import tempfile


def checked(path):
    for item in (path, *path.parents):
        if item.is_symlink() or (hasattr(item, "is_junction") and item.is_junction()):
            raise ValueError("linked credential path")
    return path


def read_bounded(path, maximum):
    checked(path)
    if not path.is_file():
        raise ValueError("credential path is not a regular file")
    with path.open("rb") as stream:
        content = stream.read(maximum + 1)
    if len(content) > maximum:
        raise ValueError("credential file exceeds limit")
    return content


def replace(path, content):
    checked(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
            stream.close()
            os.replace(temporary, path)
        finally:
            temporary.unlink(missing_ok=True)


def credentials(root, action):
    config = root / "persistent/astrbot/data/cmd_config.json"
    document = json.loads(read_bounded(config, 16 * 1024 * 1024).decode("utf-8-sig"))
    dashboard = document.setdefault("dashboard", {})
    manager = root / "manager"
    password_file = manager / "astrbot-initial-password"
    username_file = manager / "astrbot-initial-username"
    if action == "initialize" and dashboard.get("password"):
        return {"initialized": False}
    if action in {"initialize", "reset"}:
        username = dashboard.get("username") or "astrbot"
        password = "Aa7!" + secrets.token_hex(24)
        salt = secrets.token_bytes(16)
        rounds = 600_000
        digest = hashlib.pbkdf2_hmac("sha256", password.encode(), salt, rounds).hex()
        dashboard.update(username=username, password=hashlib.md5(password.encode()).hexdigest(),
                         pbkdf2_password=f"pbkdf2_sha256${rounds}${salt.hex()}${digest}",
                         password_change_required=True, password_storage_upgraded=True,
                         jwt_secret=secrets.token_hex(32))
        previous = {path: read_bounded(path, 4096) if checked(path).exists() else None
                    for path in (username_file, password_file)}
        try:
            replace(username_file, username.encode())
            replace(password_file, password.encode())
            replace(config, json.dumps(document, ensure_ascii=False, indent=2).encode())
        except BaseException:
            for path, content in previous.items():
                if content is None:
                    path.unlink(missing_ok=True)
                else:
                    replace(path, content)
            raise
        return {"username": username, "password": password, "change_pwd_hint": True}
    if action != "read" or not dashboard.get("password_change_required"):
        raise ValueError("initial account unavailable")
    password = read_bounded(password_file, 4096).decode("utf-8").strip()
    username = read_bounded(username_file, 4096).decode("utf-8").strip()
    if not password or dashboard.get("username") != username:
        raise ValueError("initial account changed")
    if not hmac.compare_digest(dashboard.get("password", "").lower(),
                               hashlib.md5(password.encode()).hexdigest()):
        raise ValueError("initial password changed")
    stored = dashboard.get("pbkdf2_password")
    if stored:
        algorithm, rounds, salt, expected = stored.split("$")
        if algorithm != "pbkdf2_sha256" or not 1 <= int(rounds) <= 1_000_000:
            raise ValueError("invalid password encoding")
        actual = hashlib.pbkdf2_hmac("sha256", password.encode(), bytes.fromhex(salt), int(rounds))
        if not hmac.compare_digest(actual, bytes.fromhex(expected)):
            raise ValueError("initial password changed")
    return {"username": username, "password": password, "change_pwd_hint": True}


try:
    print(json.dumps(credentials(Path(sys.argv[1]), sys.argv[2]), ensure_ascii=False))
except Exception:
    print("AstrBot initial credentials unavailable", file=sys.stderr)
    sys.exit(1)
