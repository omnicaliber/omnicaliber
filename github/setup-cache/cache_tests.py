"""Exercise setup and post-run export without credentials or a provider."""

import hashlib
import io
import json
import os
import sqlite3
import tempfile
import time
import unittest
import zipfile
from contextlib import closing, redirect_stdout
from importlib import import_module
from pathlib import Path
from unittest.mock import patch

cache = import_module("cache")

REPO = {
    "id": 42,
    "full_name": "owner/repo",
    "private": True,
    "fork": False,
    "default_branch": "trunk",
}
REF = "refs/heads/trunk"


def seed(directory: Path, namespace: str, lifetime: int = 3600) -> None:
    directory.mkdir(exist_ok=True)
    now = int(time.time())
    row = {
        "created": now,
        "expires": now + lifetime,
        "answers": {"test": 0.25},
        "snapshot_namespace": cache.snap.digest(namespace),
    }
    with closing(sqlite3.connect(directory / cache.snap.DATABASE)) as db, db:
        db.execute(
            "CREATE TABLE IF NOT EXISTS decisions_v1("
            "key TEXT PRIMARY KEY, value TEXT, expires INTEGER)"
        )
        db.execute(
            "INSERT OR REPLACE INTO decisions_v1 VALUES(?,?,?)",
            (cache.snap.digest("fixture"), json.dumps(row), row["expires"]),
        )


class ActionTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.event = self.root / "event"
        self.event.write_text(json.dumps({"repository": REPO}))
        self.enterContext(
            patch.dict(
                os.environ,
                {
                    "RUNNER_TEMP": temp.name,
                    "GITHUB_RUN_ID": "50",
                    "GITHUB_EVENT_PATH": str(self.event),
                    "GITHUB_EVENT_NAME": "push",
                    "GITHUB_REF": REF,
                    "GITHUB_JOB": "check",
                    "GITHUB_REPOSITORY": REPO["full_name"],
                    "GITHUB_SERVER_URL": "https://github.com",
                    "GITHUB_WORKFLOW_REF": "owner/repo/.github/workflows/check.yml@"
                    + REF,
                    "GITHUB_OUTPUT": str(self.root / "output"),
                    "GITHUB_ENV": str(self.root / "env"),
                    "GITHUB_STATE": str(self.root / "state"),
                    "INPUT_NAMESPACE": "route",
                    "INPUT_PUBLISH": "true",
                    "INPUT_ALLOW-PUBLIC": "false",
                },
            )
        )
        self.api = self.enterContext(patch.object(cache, "api"))
        self.api.side_effect = ['{"workflow_id":1}', '{"workflow_runs":[]}']

    def test_access(self) -> None:
        event = {"repository": REPO}
        self.assertEqual(cache.access(event, "push", REF, False, False), (True, False))
        self.assertEqual(
            cache.access(event, "push", REF + "2", False, True), (True, False)
        )
        for kind in ("pull_request_target", "workflow_dispatch"):
            self.assertEqual(cache.access(event, kind, REF, True, True), (False, False))
        for repo in (dict(REPO, fork=True), dict(REPO, private=False)):
            self.assertEqual(
                cache.access({"repository": repo}, "push", REF, False, True),
                (False, False),
            )
        self.assertEqual(
            cache.access(
                {"repository": dict(REPO, private=False)}, "push", REF, True, True
            ),
            (True, True),
        )
        self.event.write_text(
            json.dumps({**event, "pull_request": {"head": {"repo": {"id": 4}}}})
        )
        os.environ["GITHUB_EVENT_NAME"] = "pull_request"
        cache.setup()
        self.api.assert_not_called()
        self.assertFalse((self.root / "state").exists())

    def publisher(self) -> Path:
        cache.setup()
        state = dict(
            line.split("=", 1)
            for line in (self.root / "state").read_text().splitlines()
        )
        os.environ.update({"STATE_" + key: value for key, value in state.items()})
        return Path(state["PUBLISHER"]) / "cache"

    def test_empty_export(self) -> None:
        directory = self.publisher()
        with redirect_stdout(io.StringIO()) as output:
            cache.export()
            seed(directory, "another")
            cache.export()
        self.assertEqual(output.getvalue(), "")

    def test_transfer(self) -> None:
        directory = self.publisher()
        day = 86400
        with patch.object(time, "time", return_value=time.time() - 15 * day):
            seed(directory, "route", 30 * day)
        with redirect_stdout(io.StringIO()) as output:
            cache.export()
        snapshot = Path(output.getvalue())
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w") as bundle:
            bundle.write(snapshot, snapshot.name)
        data = archive.getvalue()
        run = {
            "event": "push",
            "conclusion": "success",
            "repository": REPO,
            "head_repository": REPO,
            "head_branch": "trunk",
            "path": ".github/workflows/check.yml",
            "check_suite_node_id": "suite",
            "head_sha": "a" * 40,
            "id": 7,
            "run_number": 1,
        }
        runs = [
            run,
            dict(run, id=8, run_number=2, event="pull_request"),
            dict(run, id=9, run_number=3, path=".github/workflows/other.yml"),
        ]
        artifact = {
            "name": os.environ["STATE_NAME"],
            "expired": False,
            "size_in_bytes": len(data),
            "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
            "id": 23,
        }
        self.event.write_text(
            json.dumps({"repository": REPO, "pull_request": {"head": {"repo": REPO}}})
        )
        os.environ["GITHUB_EVENT_NAME"] = "pull_request"
        (self.root / "state").unlink()

        def restore(prefix: str = "refs/heads/", status: str = "BEHIND") -> None:
            ref = {"name": "trunk", "prefix": prefix, "compare": {"status": status}}
            self.api.side_effect = [
                '{"workflow_id":1}',
                json.dumps({"workflow_runs": runs}),
                json.dumps({"artifacts": [artifact]}),
                json.dumps({"data": {"node": {"branch": ref}}}),
                data,
            ]
            cache.setup()

        for prefix, status in (
            ("refs/tags/", "IDENTICAL"),
            ("refs/heads/", "DIVERGED"),
        ):
            restore(prefix, status)
            self.assertEqual(self.api.call_args.args[0], "graphql")
            self.assertTrue(
                (self.root / "output").read_text().endswith("cache-hit=false\n")
            )

        restore()
        self.assertIn("/runs/7/artifacts?", self.api.call_args_list[-3].args[0])
        self.assertFalse((self.root / "state").exists())
        self.assertIn("cache-hit=true", (self.root / "output").read_text())
        directory = Path(
            (self.root / "env").read_text().splitlines()[-2].split("=", 1)[1]
        )
        self.assertTrue((directory / cache.snap.DATABASE).exists())
        with patch.object(time, "time", return_value=time.time() + 16 * day):
            restore()
        self.assertTrue(
            (self.root / "output").read_text().endswith("cache-hit=false\n")
        )
        artifact["digest"] = "wrong"
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            restore()
