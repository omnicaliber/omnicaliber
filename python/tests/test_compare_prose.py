"""Offline protocol fixtures for the cross-format comparison example."""

import json
import subprocess
import sys
import unittest
from pathlib import Path

WORKER = Path(__file__).resolve().parents[2] / "examples/plugins/compare_prose.py"


def input_facts(kind="docx", complete=True):
    return {
        "identity": "projection",
        "snapshot": {"digest": "captured", "byte_length": 20},
        "outcomes": [],
        "capability": "omnicaliber/mapped-prose@1",
        "format": kind,
        "complete": complete,
        "segments": [{"id": "segment-0", "text": "observed statement"}],
    }


class CompareProseTests(unittest.TestCase):
    def run_worker(self, statement, answers=None):
        request = {
            "protocol": 2,
            "request": 1,
            "operation": "check-inputs@1",
            "export": "comparison",
            "options": {},
            "inputs": {"statement": statement, "reference": input_facts("pdf")},
        }
        messages = [request]
        if answers is not None:
            messages.append({"id": "1", "result": {"answers": answers}})
        result = subprocess.run(
            [sys.executable, str(WORKER)],
            input="".join(json.dumps(message) + "\n" for message in messages),
            text=True,
            capture_output=True,
            check=True,
            timeout=30,
        )
        return [json.loads(line) for line in result.stdout.splitlines()]

    def test_observed_contradiction_uses_both_named_operands(self):
        messages = self.run_worker(
            input_facts(), {"contradiction": 0.99, "supported": 0.01}
        )
        self.assertEqual(messages[0]["operation"], "decide@1")
        finding = messages[-1]["result"]["findings"][0]
        self.assertEqual(
            {f["input"] for f in finding["facts"]}, {"statement", "reference"}
        )

    def test_ambiguous_decision_remains_inconclusive(self):
        messages = self.run_worker(
            input_facts(), {"contradiction": 0.5, "supported": 0.5}
        )
        self.assertEqual(messages[-1]["result"]["findings"], [])
        self.assertEqual(
            messages[-1]["result"]["outcomes"][0]["status"], "inconclusive"
        )

    def test_audio_unknown_confidence_and_omissions_prevent_semantic_claims(self):
        for statement in [input_facts("audio"), input_facts("audio", complete=False)]:
            messages = self.run_worker(statement)
            self.assertEqual(len(messages), 1)
            self.assertEqual(
                messages[0]["result"]["outcomes"][0]["status"], "inconclusive"
            )

    def test_confident_audio_uses_the_same_host_decision_contract(self):
        statement = input_facts("audio")
        statement["segments"][0]["confidence"] = 0.99
        messages = self.run_worker(
            statement, {"contradiction": 0.99, "supported": 0.01}
        )
        self.assertEqual(messages[0]["operation"], "decide@1")
        self.assertEqual(len(messages[-1]["result"]["findings"]), 1)

    def test_missing_or_incomplete_prose_cannot_pass(self):
        for mutation in ("empty", "incomplete"):
            statement = input_facts()
            if mutation == "empty":
                statement["segments"] = []
            else:
                statement["complete"] = False
            messages = self.run_worker(statement)
            result = messages[-1]["result"]
            self.assertEqual(result["findings"], [])
            self.assertTrue(result["errors"] or result["outcomes"])

    def test_malformed_answers_remain_inconclusive(self):
        for answers in (
            {},
            {"contradiction": True, "supported": 0.01},
            {"contradiction": 0.99, "supported": "no"},
        ):
            result = self.run_worker(input_facts(), answers)[-1]["result"]
            self.assertEqual(result["findings"], [])
            self.assertEqual(result["outcomes"][0]["status"], "inconclusive")
