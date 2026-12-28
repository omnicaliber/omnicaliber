"""Exercise fresh document checks against a grant-scoped callback fixture."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from omnicaliber_worker import Document

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples/plugins"))
from model_observation import FakeProvider, urgency


class ObservationTests(unittest.TestCase):
    def setUp(self):
        self.provider = FakeProvider()
        self.entries = {}
        self.now = 0
        self.actions = []
        self.failures = {}

    def check(self, text="Urgent", grant="local", **options):
        def exchange(call):
            action = call["action"]
            self.actions.append(action)
            key = grant, call["source"], call["revision"]
            result = {}
            if action in self.failures:
                status = self.failures[action]
            elif action == "put":
                self.entries[key] = self.now, call["ttl_seconds"], call["value"]
                status = "stored"
            elif action == "invalidate":
                self.entries.pop(key, None)
                status = "invalidated"
            elif key not in self.entries:
                status = "miss"
            else:
                written, ttl, value = self.entries[key]
                status = "expired"
                if self.now - written < min(ttl, call["ttl_seconds"]):
                    status = "hit"
                    result["value"] = value
            return {"id": call["id"], "result": dict(result, status=status)}

        document = Document(
            {"source": text, "cache_enabled": grant is not None}, exchange
        )
        return urgency(self.provider).result(document, options)

    def test_optional_storage_and_current_policy(self):
        for _ in range(2):
            self.assertTrue(self.check(grant=None)["findings"])
        self.assertEqual(self.actions, [])
        self.assertTrue(self.check()["findings"])
        self.assertFalse(self.check(threshold=95)["findings"])
        self.assertEqual(self.provider.calls, 3)
        self.assertNotIn("Urgent", repr(self.entries))

    def test_identity_and_grants(self):
        self.check()
        for changed in (
            {"text": "Urgent "},
            {"model": "fake-v2"},
            {"prompt": "Rate this."},
            {"ignore_case": False},
            {"visibility": "team"},
            {"grant": "ci"},
        ):
            with self.subTest(changed=changed):
                before = self.provider.calls
                self.check(**changed)
                self.assertEqual(self.provider.calls, before + 1)
        self.assertEqual(len(self.entries), 7)

    def test_expiry_and_refresh(self):
        self.check(ttl_seconds=5)
        self.now = 5
        self.check()
        self.check(refresh=True)
        self.failures["invalidate"] = "unavailable"
        self.assertIn("unavailable", str(self.check(refresh=True)["errors"]))
        self.assertEqual(self.provider.calls, 4)
        self.assertEqual(self.actions[-2:], ["invalidate", "put"])

    def test_failure_and_incomplete_answers_are_retried(self):
        for response in (
            TimeoutError(),
            {"complete": False, "score": 90},
            {"complete": True, "score": True},
            {"complete": True, "score": 101},
        ):
            with (
                patch.object(self.provider, "predict", side_effect=[response]),
                self.assertRaisesRegex(RuntimeError, "Urgency provider failed"),
            ):
                self.check()
            self.assertFalse(self.entries)
        self.assertTrue(self.check()["findings"])

    def test_corrupt_hit_and_failed_write_keep_findings(self):
        self.check()
        self.entries[next(iter(self.entries))] = 0, 300, '{"complete": false}'
        self.failures["put"] = "full"
        result = self.check()
        self.assertTrue(result["findings"])
        self.assertIn("Invalid cached", str(result["errors"]))
        self.assertIn("full", str(result["errors"]))
        self.assertEqual(self.provider.calls, 2)

    def test_lookup_and_provider_failures_are_both_visible(self):
        self.failures["get"] = "unavailable"
        with (
            patch.object(self.provider, "predict", side_effect=TimeoutError("private")),
            self.assertRaisesRegex(RuntimeError, "unavailable.*TimeoutError") as raised,
        ):
            self.check()
        self.assertNotIn("private", str(raised.exception))
        self.assertFalse(self.entries)

    def test_limits(self):
        with self.assertRaises(ValueError):
            self.check(text="x" * 65536)
        self.provider.calls = 32
        with self.assertRaises(RuntimeError):
            self.check()


@unittest.skipUnless(
    os.environ.get("OMNICALIBER_CLI"), "Set OMNICALIBER_CLI to run with the native host"
)
class NativeHostTests(unittest.TestCase):
    def test_fresh_processes(self):
        cli = Path(os.environ["OMNICALIBER_CLI"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "note.md").write_text("Urgent")
            (root / "worker.py").write_text("""
from pathlib import Path
from model_observation import FakeProvider, urgency, Worker

class CountingProvider(FakeProvider):
    def predict(self, request):
        with Path("calls").open("a") as log:
            log.write("x")
        return super().predict(request)

Worker("example", "1.0.0", {"urgency": urgency(CountingProvider())}).serve()
""")
            (root / "plugin.json").write_text(
                json.dumps(
                    {
                        "protocol": 2,
                        "id": "example",
                        "version": "1.0.0",
                        "command": [sys.executable, "./worker.py"],
                        "rules": {
                            "urgency": {
                                "requires": ["source"],
                                "options_schema": {"type": "object"},
                            }
                        },
                    }
                )
            )
            (root / "omnicaliber.json").write_text(
                json.dumps(
                    {
                        "plugins": [{"manifest": "plugin.json", "version": "1.0.0"}],
                        "rules": {"example/urgency": {}},
                    }
                )
            )
            for scope, expected in [
                (None, 1),
                (None, 2),
                ("local", 3),
                ("local", 3),
                ("ci", 4),
            ]:
                args = [str(cli), "check", "note.md"]
                if scope:
                    args.extend(
                        ["--worker-cache", "store", "--worker-cache-scope", scope]
                    )
                run = subprocess.run(
                    args,
                    cwd=root,
                    env={**os.environ, "PYTHONPATH": os.pathsep.join(sys.path)},
                    capture_output=True,
                    text=True,
                    timeout=30,
                )
                self.assertEqual(run.returncode, 1, run.stderr + run.stdout)
                self.assertIn("Review urgent wording", run.stdout)
                self.assertEqual((root / "calls").read_text(), "x" * expected)
