"""Check the exact deployed-copy Windows substitutions against the shared plugin."""
import json
import os
from pathlib import Path
import re
import tempfile
import types
import unittest


HOST = Path(__file__).resolve().parents[1]
ROOT = HOST.parents[1]
RUST = (HOST / "src/engines/astrbot.rs").read_text(encoding="utf-8")
LITERAL = r'"(?:[^"\\]|\\.)*"'
REPLACEMENTS = [(json.loads(left), json.loads(right)) for left, right in re.findall(
    rf'\.replace\(\s*({LITERAL}),\s*({LITERAL}),?\s*\)', RUST)]


class WindowsOs:
    name = "nt"

    def __getattr__(self, key):
        return getattr(os, key)


def adapted(name):
    source = (ROOT / "app/src/main/assets/workbench" / name).read_text(encoding="utf-8")
    for previous, replacement in REPLACEMENTS:
        source = source.replace(previous, replacement)
    namespace = {}
    exec(compile(source, name, "exec"), namespace)
    namespace["os"] = WindowsOs()
    return namespace


class WorkbenchAdapterTests(unittest.TestCase):
    def test_real_inbox_history_and_task_status_write_with_windows_directory_sync(self):
        letters = adapted("letters.py")
        tasks = adapted("tasks.py")
        with tempfile.TemporaryDirectory(prefix="wt-workbench-") as temporary:
            root = Path(temporary)
            inbox = letters["Inbox"](root)
            video = types.SimpleNamespace(content_id="BV1234567890", platform="bilibili",
                                          content_type="video", url="https://www.bilibili.com/video/BV1234567890",
                                          title="海洋", author="作者")
            saved = inbox.save("a" * 64, "12345", video, "真实来信", None, "metadata_only")
            self.assertEqual(inbox.get(saved["id"])["body"], "真实来信")
            self.assertEqual(len(list(inbox.cards("12345"))), 1)
            self.assertEqual(list(inbox.cards("54321")), [])
            history = letters["WatchHistory"](root)
            history.record("12345", "bilibili", video.content_id)
            self.assertEqual(history.seen("12345", "bilibili"), {video.content_id})
            task = tasks["Tasks"](root)
            task.record("job", "运行中", "12345")
            self.assertEqual(json.loads(task.status.read_text(encoding="utf-8"))["letterOwner"], "12345")


if __name__ == "__main__":
    unittest.main()
