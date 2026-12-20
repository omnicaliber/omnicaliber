"""Exercise the runnable worker's rejection of unavailable structural inputs."""

import copy
import importlib.util
import unittest
from pathlib import Path

WORKER_PATH = Path(__file__).resolve().parents[2] / "examples/plugins/facts.py"
SPEC = importlib.util.spec_from_file_location("fact_worker", WORKER_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("missing worker example")
WORKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(WORKER)


class FactWorkerTests(unittest.TestCase):
    def request(self):
        return {
            "protocol": 2,
            "request": 1,
            "operation": "check-inputs@1",
            "export": "heading-increment",
            "options": {},
            "inputs": {
                "document": {
                    "identity": "b" * 64,
                    "capability": "omnicaliber/headings@1",
                    "snapshot": {"digest": "a" * 64, "byte_length": 20},
                    "complete": True,
                    "headings": [
                        {
                            "id": "a",
                            "scope": "main",
                            "text": "Title",
                            "top_level": True,
                            "level": 1,
                            "span": {"start": 0, "end": 4},
                        },
                        {
                            "id": "b",
                            "scope": "main",
                            "text": "Title",
                            "top_level": True,
                            "level": 3,
                            "span": {"start": 5, "end": 10},
                        },
                    ],
                }
            },
        }

    def test_complete_empty_is_distinct_from_missing_or_incomplete(self):
        request = self.request()
        request["inputs"]["document"]["headings"] = []
        self.assertEqual(WORKER.check(request)["findings"], [])
        for key, value in [("headings", None), ("complete", False)]:
            invalid = copy.deepcopy(request)
            invalid["inputs"]["document"][key] = value
            with self.assertRaises((ValueError, TypeError)):
                WORKER.check(invalid)
        del request["inputs"]["document"]["headings"]
        with self.assertRaises(KeyError):
            WORKER.check(request)

    def test_versions_identities_and_locations_are_checked(self):
        for key, value in [("capability", "headings@2"), ("snapshot", {})]:
            request = self.request()
            request["inputs"]["document"][key] = value
            with self.assertRaises((KeyError, ValueError)):
                WORKER.check(request)
        for key, value in [
            ("id", "a"),
            ("level", 0),
            ("level", True),
            ("scope", ""),
            ("span", {"start": 0, "end": 100}),
        ]:
            request = self.request()
            request["inputs"]["document"]["headings"][1][key] = value
            with self.assertRaises(ValueError):
                WORKER.check(request)

    def test_interleaved_scopes_resume_independent_outlines(self):
        request = self.request()
        other = copy.deepcopy(request["inputs"]["document"]["headings"][0])
        other.update(id="c", scope="other", level=5)
        request["inputs"]["document"]["headings"].insert(1, other)
        result = WORKER.check(request)
        self.assertEqual(
            [reference["fact"] for reference in result["findings"][0]["facts"]],
            ["b", "a"],
        )
        self.assertEqual(len(result["findings"]), 1)
