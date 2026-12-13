"""Exercise failure cases without publishing or contacting GitHub."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/build_support"))
import release_gate as gate


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.sha = "a" * 40
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)
        self.version, self.code = gate.versions(ROOT)
        self.tag = "v" + self.version
        for manifest, files in gate.names(self.version).items():
            for name in files:
                (self.path / name).write_text(name, encoding="utf-8")
            (self.path / manifest).write_text("".join(f"{gate.file_hash(self.path / n)}  {n}\n" for n in files),
                                              encoding="utf-8")
        for name in gate.REPORTS:
            (self.path / name).write_text(self.sha, encoding="utf-8")
        self.results = gate.inventory(self.path, self.version, self.sha)
        self.assets = [dict(name=name, state="uploaded", **meta) for name, meta in self.results.items()]

    def test_sections_can_be_mixed_but_never_ambiguous(self):
        body = f"版本代码 {self.code}\n\n### 功能\n\n已验证。"
        section = f"## {self.tag}（鲸语 WhaleTalk）\n\n{body}\n\n"
        other = "## v1.9.8（鲸语 WhaleTalk）\n\n版本代码 100910\n"
        self.assertEqual(gate.release_notes(other + section + other, self.version, self.code), body)
        for text in (other, section * 2, section.replace(str(self.code), "100900")):
            with self.assertRaises(ValueError):
                gate.release_notes(text, self.version, self.code)
        self.assertIn(f"版本代码 {self.code}", gate.release_notes(
            (ROOT / "docs/CHANGELOG.md").read_text(encoding="utf-8"), self.version, self.code))

    def test_reject_mixed_sha_missing_and_changed_files(self):
        self.assertEqual(len(self.results), 7)
        for name in ["android.commit", "windows.commit", *self.results]:
            file = self.path / name
            original = file.read_bytes()
            file.unlink()
            with self.assertRaises(ValueError):
                gate.inventory(self.path, self.version, self.sha)
            file.write_bytes(b"unexpected bytes")
            with self.assertRaises(ValueError):
                gate.inventory(self.path, self.version, self.sha)
            file.write_bytes(original)

    def test_only_successful_same_repo_and_commit_verification_runs(self):
        repo = "test/project"
        good = dict(id=11, head_branch=f"verify/{self.tag}-2", path=".github/workflows/publish.yml",
                    head_repository={"full_name": repo}, event="push", head_sha=self.sha,
                    status="completed", conclusion="success")
        cases = [dict(conclusion="failure"), dict(event="pull_request"), dict(head_sha="b" * 40),
                 dict(path=".github/workflows/ci.yml"), dict(head_branch=f"release/{self.tag}"),
                 dict(head_repository={"full_name": "fork/project"}), dict(status="in_progress")]
        runs = [good, *(dict(good, id=99, **case) for case in cases)]
        self.assertEqual(gate.matching_runs(runs, repo, self.sha, self.tag), [11])

    def test_never_overwrite_and_only_resume_same_assets(self):
        good = dict(tag_name=self.tag, draft=True, target_commitish=self.sha, assets=self.assets)
        self.assertFalse(gate.check_draft(good, self.sha, self.tag, self.results))
        partial = dict(good, assets=self.assets[1:])
        self.assertEqual(gate.check_draft(partial, self.sha, self.tag, self.results), {self.assets[0]["name"]})
        with self.assertRaises(ValueError):
            gate.check_assets(partial, self.results)
        for bad in [dict(draft=False), dict(target_commitish="x"), dict(tag_name="old"),
                    dict(assets=self.assets + self.assets), dict(assets=[dict(self.assets[0], state="starter")]),
                    dict(assets=[dict(self.assets[0], digest="incorrect")])]:
            with self.assertRaises(ValueError):
                gate.check_draft(dict(good, **bad), self.sha, self.tag, self.results)

    def test_failed_upload_never_promotes(self):
        draft = dict(id=42, draft=True, target_commitish=self.sha, tag_name=self.tag, assets=[])
        with patch.object(gate, "api", return_value=[draft]) as api, patch.object(gate, "check_main"), \
                patch.object(gate, "find_tag", return_value=None), \
                patch.object(gate, "push_asset", side_effect=OSError("interrupted")):
            with self.assertRaises(OSError):
                gate.promote(self.path, self.sha, self.tag, "body", self.results)
            api.assert_called_once_with("releases?per_page=100")

    def test_draft_is_rechecked_before_publication(self):
        draft = dict(id=42, draft=True, target_commitish=self.sha, tag_name=self.tag, assets=self.assets)
        with patch.object(gate, "api", side_effect=[[draft], dict(draft, assets=[])]) as api, \
                patch.object(gate, "check_main"), patch.object(gate, "find_tag", return_value=None), \
                patch.object(gate, "push_asset") as upload:
            with self.assertRaises(ValueError):
                gate.promote(self.path, self.sha, self.tag, "body", self.results)
            upload.assert_not_called()
            self.assertEqual(len(api.call_args_list), 2)


if __name__ == "__main__":
    unittest.main()
