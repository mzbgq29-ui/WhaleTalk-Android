"""On-device postcards and at-most-once attempts at QQ delivery."""
import hashlib
import json
import os
import tempfile
import time


def replace_bytes(path, data):
    # The Android app reads these files while AstrBot is running.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as target:
        tmp = path.parent / target.name
        try:
            target.write(data)
            target.flush()
            os.fsync(target.fileno())
            target.close()
            tmp.replace(path)
            sync_directory(path.parent)
        finally:
            tmp.unlink(missing_ok=True)


def sync_directory(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def request_key(platform, bot, owner, message_id):
    return hashlib.sha256(json.dumps([platform, bot, owner, message_id]).encode()).hexdigest()


class Inbox:
    def __init__(self, workbench):
        self.directory = workbench / "letters"
        self.history = workbench / "bilibili-history.json"

    def get(self, key):
        try:
            return json.loads((self.directory / f"{key}.json").read_text(encoding="utf-8"))
        except FileNotFoundError:
            return None

    def seen(self, owner):
        try:
            legacy = json.loads(self.history.read_text(encoding="utf-8"))
        except FileNotFoundError:
            legacy = []
        seen = {item for item in legacy if isinstance(item, str)} if isinstance(legacy, list) else set()
        recent = sorted(self.directory.glob("*.json"), key=lambda path: path.stat().st_mtime, reverse=True)
        for path in recent[:120]:
            try:
                card = self.get(path.stem)
                if card and card["owner"] == owner:
                    seen.add(card["videoId"])
            except (ValueError, KeyError):
                continue
        return seen

    def save(self, key, owner, video, body, picture, visual):
        self.directory.mkdir(exist_ok=True)
        sync_directory(self.directory.parent)
        if picture:
            replace_bytes(self.directory / f"{key}.jpg", picture)
        card = {
            "schema": 1, "id": key, "owner": owner, "platform": "bilibili",
            "videoId": video.bvid, "url": video.url, "title": video.title,
            "author": video.author, "body": body, "createdAtMs": int(time.time() * 1000),
            "thumbnail": bool(picture), "visual": visual, "delivery": "saved",
        }
        self.write(card)
        return card

    def write(self, card):
        replace_bytes(self.directory / f"{card['id']}.json", json.dumps(card, ensure_ascii=False).encode())

    def delivery(self, card, status):
        card = {**card, "delivery": status}
        self.write(card)
        return card
