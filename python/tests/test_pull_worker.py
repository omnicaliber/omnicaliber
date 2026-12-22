"""Check the GitHub pull request worker with local fixtures."""

import importlib.util
import json
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[2] / "examples/github-pulls/fetch.py"
SPEC = importlib.util.spec_from_file_location("pull_worker", SCRIPT)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("cannot load pull request worker")
fetch = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fetch)

URL = "https://github.com/example/repo/pulls"
PULL = {
    "node_id": "P1",
    "number": 1,
    "draft": False,
    "state": "open",
    "updated_at": "2026-10-01T10:00:00Z",
    "title": "Fix the check",
    "body": "Details",
    "changed_files": 1,
}


def metadata(result):
    return json.loads(
        next(a["content"] for a in result["artifacts"] if a["name"] == "metadata")
    )


class PullTests(unittest.TestCase):
    def test_inline_and_deferred_reads(self) -> None:
        draft = dict(PULL, node_id="P2", number=2, draft=True)
        closed = dict(PULL, node_id="P3", number=3, state="closed", merged_at=None)
        with patch.object(fetch, "api", return_value=[PULL, draft, closed, {}]) as api:
            result = fetch.discover(URL)
        api.assert_called_once()
        ready, waiting, abandoned = result["items"]
        self.assertNotIn("evidence", ready)
        for item in (waiting, abandoned):
            self.assertFalse(metadata(item["evidence"])["requires_verification"])
        self.assertEqual(result["errors"], ["Invalid pull request at position 4"])

    def test_file_selection(self) -> None:
        for filename, expected in (("src/lib.rs", True), ("README.md", False)):
            with patch.object(
                fetch, "api", side_effect=[PULL, [{"filename": filename}]]
            ):
                result = fetch.fetch("https://github.com/example/repo/pull/1")
            self.assertEqual(result["errors"], [])
            self.assertEqual(metadata(result)["requires_verification"], expected)

    def test_rename_out_of_code_still_requires_verification(self) -> None:
        change = {
            "status": "renamed",
            "filename": "archive/lib.txt",
            "previous_filename": "src/lib.rs",
        }
        with patch.object(fetch, "api", side_effect=[PULL, [change]]):
            result = fetch.fetch("https://github.com/example/repo/pull/1")
        self.assertEqual(result["errors"], [])
        self.assertTrue(metadata(result)["requires_verification"])
        self.assertIn("src/lib.rs", metadata(result)["files"])

    def test_incomplete_files_keep_description_without_claiming_absence(self) -> None:
        rename = {"status": "renamed", "filename": "archive/lib.txt"}
        for files in ([], OSError(), [{}], [rename]):
            with patch.object(fetch, "api", side_effect=[PULL, files]):
                result = fetch.fetch("https://github.com/example/repo/pull/1")
            self.assertTrue(result["errors"])
            self.assertNotIn("requires_verification", metadata(result))
            self.assertIn("Details", [a["content"] for a in result["artifacts"]])

    def test_reject_other_hosts_before_gh(self) -> None:
        with patch.object(fetch, "api") as api:
            with self.assertRaises(ValueError):
                fetch.discover("https://other.example/owner/repo/pulls")
            api.assert_not_called()
