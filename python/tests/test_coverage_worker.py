"""Graph coverage remains a rule decision, independent of transport."""

import json
import subprocess
import sys
import unittest
from pathlib import Path


class CoverageWorkerTests(unittest.TestCase):
    def test_incomplete_absence_keeps_findings_for_complete_siblings(self):
        graph = {
            "identity": "a" * 64,
            "outcomes": [],
            "capability": "omnicaliber/relationships@1",
            "snapshot": {"digest": "b" * 64, "byte_length": 100},
            "complete": False,
            "edges": [],
            "nodes": [
                {
                    "id": name,
                    "role": "requirement",
                    "evidence": name + "-evidence",
                    "attributes": {},
                    "absence_complete": complete,
                }
                for name, complete in [("known", True), ("partial", False)]
            ],
        }
        path = Path(__file__).resolve().parents[2] / "examples/plugins/coverage.py"
        process = subprocess.run(
            [sys.executable, str(path)],
            input=json.dumps(
                {
                    "protocol": 2,
                    "request": 1,
                    "operation": "check-inputs@1",
                    "export": "reviewers",
                    "options": {},
                    "inputs": {"coverage": graph},
                }
            )
            + "\n",
            text=True,
            capture_output=True,
            check=True,
            timeout=30,
        )
        result = json.loads(process.stdout)["result"]
        self.assertEqual(len(result["findings"]), 1)
        self.assertIn("known:", result["findings"][0]["message"])
        self.assertEqual(result["outcomes"][0]["target"], "partial")
        self.assertEqual(result["outcomes"][0]["status"], "inconclusive")
