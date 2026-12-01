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

    def get(self, key):
        try:
            return json.loads((self.directory / f"{key}.json").read_text(encoding="utf-8"))
        except FileNotFoundError:
            return None

    def cards(self, owner):
        for path in self.directory.glob("*.json"):
            try:
                if path.is_symlink() or path.stat().st_size > 8192:
                    continue
                card = self.get(path.stem)
                if isinstance(card, dict) and card.get("owner") == owner:
                    yield card
            except (OSError, ValueError):
                continue

    def seen(self, owner, platform="bilibili"):
        seen = set()
        for card in self.cards(owner):
            if card.get("platform") == platform:
                content_id = card.get("contentId") or card.get("videoId") or card.get("topicId")
                if isinstance(content_id, str):
                    seen.add(content_id)
        return seen

    def save(self, key, owner, video, body, picture, visual):
        self.directory.mkdir(exist_ok=True)
        sync_directory(self.directory.parent)
        if picture:
            replace_bytes(self.directory / f"{key}.jpg", picture)
        content_id = video.content_id
        platform = video.platform
        card = {
            "schema": 2 if platform == "douyin" else 1, "id": key, "owner": owner, "platform": platform,
            "contentType": video.content_type, "contentId": content_id,
            "videoId": content_id, "url": video.url, "title": video.title,
            "author": video.author, "body": body, "createdAtMs": int(time.time() * 1000),
            "thumbnail": bool(picture), "visual": visual, "delivery": "saved",
        }
        if platform == "douyin":
            card["topicId"] = content_id
        self.write(card)
        return card

    def write(self, card):
        replace_bytes(self.directory / f"{card['id']}.json", json.dumps(card, ensure_ascii=False).encode())

    def delivery(self, card, status):
        card = {**card, "delivery": status}
        self.write(card)
        return card


class WatchHistory:
    """Store direct browsing history separately for each owner and platform."""

    def __init__(self, workbench):
        self.directory = workbench / "watch-history"
        self.legacy = workbench / "bilibili-history.json"

    def path_for(self, owner):
        key = hashlib.sha256(owner.encode("utf-8")).hexdigest()
        return self.directory / f"{key}.json"

    def _read(self, owner):
        try:
            data = json.loads(self.path_for(owner).read_text(encoding="utf-8"))
        except FileNotFoundError:
            return {"schema": 1, "owner": owner, "platforms": {}}
        except (OSError, ValueError):
            return {"schema": 1, "owner": owner, "platforms": {}}
        if (not isinstance(data, dict) or data.get("schema") != 1 or data.get("owner") != owner
                or not isinstance(data.get("platforms"), dict)):
            return {"schema": 1, "owner": owner, "platforms": {}}
        return data

    def migrate_legacy(self, owner):
        """Attribute the old unscoped Bilibili history to the configured owner once."""
        target = self.path_for(owner)
        if target.exists() or not self.legacy.is_file() or self.legacy.is_symlink():
            return
        try:
            if self.legacy.stat().st_size > 1024 * 1024:
                return
            previous = json.loads(self.legacy.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return
        videos = [item for item in previous if isinstance(item, str)
                  and len(item) == 12 and item.startswith("BV") and item[2:].isascii() and item[2:].isalnum()] \
            if isinstance(previous, list) else []
        if not videos:
            return
        self.directory.mkdir(exist_ok=True)
        document = {"schema": 1, "owner": owner, "platforms": {"bilibili": list(dict.fromkeys(videos))}}
        replace_bytes(target, json.dumps(document, ensure_ascii=False).encode())
        archived = self.legacy.with_name("bilibili-history.json.migrated")
        if not archived.exists():
            self.legacy.replace(archived)

    def seen(self, owner, platform):
        values = self._read(owner)["platforms"].get(platform, [])
        return {item for item in values if isinstance(item, str)} if isinstance(values, list) else set()

    def record(self, owner, platform, content_id):
        data = self._read(owner)
        platforms = {key: value for key, value in data["platforms"].items()
                     if key in {"bilibili", "douyin"} and isinstance(value, list)}
        values = [item for item in platforms.get(platform, []) if isinstance(item, str)]
        if content_id not in values:
            values.append(content_id)
        platforms[platform] = values
        data = {"schema": 1, "owner": owner, "platforms": platforms}
        self.directory.mkdir(exist_ok=True)
        replace_bytes(self.path_for(owner), json.dumps(data, ensure_ascii=False).encode())
