"""Exercise the exact embedded credential helper without Rust or the runtime bundle."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "src/credentials.py"


class CredentialsTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="wt-credentials-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.config = self.root / "persistent/astrbot/data/cmd_config.json"
        self.config.parent.mkdir(parents=True)
        self.original = {"dashboard": {"username": "owner"}, "provider": [{"id": "keep"}]}
        self.config.write_text(json.dumps(self.original), encoding="utf-8")

    def call(self, action):
        return subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", str(SCRIPT),
                               str(self.root), action], capture_output=True, text=True,
                              encoding="utf-8", check=False)

    def test_unicode_account_round_trips_through_isolated_python(self):
        self.original["dashboard"]["username"] = "鲸语 管理员"
        self.config.write_text(json.dumps(self.original), encoding="utf-8")
        initial = self.call("initialize")
        self.assertEqual(initial.returncode, 0, initial.stderr)
        account = json.loads(initial.stdout)
        self.assertEqual(account["username"], "鲸语 管理员")
        self.assertEqual(json.loads(self.call("read").stdout), account)

    def test_initialization_reset_and_user_password_replacement(self):
        initial = self.call("initialize")
        self.assertEqual(initial.returncode, 0, initial.stderr)
        account = json.loads(initial.stdout)
        self.assertEqual(account["username"], "owner")
        self.assertEqual(json.loads(self.call("read").stdout), account)
        config = json.loads(self.config.read_text(encoding="utf-8"))
        self.assertEqual(config["provider"], self.original["provider"])
        self.assertTrue(config["dashboard"]["pbkdf2_password"].startswith("pbkdf2_sha256$600000$"))
        self.assertNotIn(account["password"], self.config.read_text(encoding="utf-8"))
        self.assertEqual(json.loads(self.call("initialize").stdout), {"initialized": False})
        reset = json.loads(self.call("reset").stdout)
        self.assertNotEqual(account["password"], reset["password"])
        config = json.loads(self.config.read_text(encoding="utf-8"))
        config["dashboard"]["password_change_required"] = False
        self.config.write_text(json.dumps(config), encoding="utf-8")
        rejected = self.call("read")
        self.assertNotEqual(rejected.returncode, 0)
        self.assertEqual(rejected.stdout, "")
        self.assertNotIn(reset["password"], rejected.stderr)

    def test_modified_pbkdf2_or_linked_credentials_are_rejected(self):
        self.assertEqual(self.call("initialize").returncode, 0)
        config = json.loads(self.config.read_text(encoding="utf-8"))
        stored = config["dashboard"]["pbkdf2_password"]
        config["dashboard"]["pbkdf2_password"] = stored[:-64] + "0" * 64
        self.config.write_text(json.dumps(config), encoding="utf-8")
        self.assertNotEqual(self.call("read").returncode, 0)
        secret = self.root / "manager/astrbot-initial-password"
        secret.rename(secret.with_suffix(".original"))
        try:
            secret.symlink_to(secret.with_suffix(".original"))
        except OSError:
            return
        self.assertNotEqual(self.call("reset").returncode, 0)

    def test_oversized_and_dangling_credentials_leave_config_unchanged(self):
        self.assertEqual(self.call("initialize").returncode, 0)
        original = self.config.read_bytes()
        secret = self.root / "manager/astrbot-initial-password"
        secret.write_bytes(b"x" * 4097)
        self.assertNotEqual(self.call("reset").returncode, 0)
        self.assertEqual(self.config.read_bytes(), original)
        secret.unlink()
        try:
            secret.symlink_to(self.root / "missing-secret")
        except OSError:
            return
        self.assertNotEqual(self.call("reset").returncode, 0)
        self.assertTrue(secret.is_symlink())
        self.assertEqual(self.config.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
