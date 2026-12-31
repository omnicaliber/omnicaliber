"""Exercise the published threshold sweep without model calls."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "examples/docs/trials/sweep.py"
HIT = {
    "rule": "rule",
    "case": "one",
    "expected": "violation",
    "outcome": "violation",
    "fresh_decisions": 1,
    "scores": {"question": [0.8]},
}


class TrialSweep(unittest.TestCase):
    def sweep(
        self,
        *rows: dict,
        cutoff: str = "0.8",
        error: bool = False,
        combined: bool = False,
    ) -> dict:
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / "report.json"
            report.write_text(
                json.dumps({"trials": rows, "entries": []} if combined else rows)
            )
            result = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    str(report),
                    rows[0]["rule"],
                    "question",
                    cutoff,
                    "--configured",
                    "0.8",
                ],
                capture_output=True,
                text=True,
                timeout=10,
                check=False,
            )
        self.assertEqual(result.returncode, 2 if error else 0, result.stderr)
        return {} if error else json.loads(result.stdout)

    def test_combined_ledger(self) -> None:
        self.assertEqual(self.sweep(HIT, combined=True), self.sweep(HIT))

    def test_excluded_positive(self) -> None:
        report = self.sweep(
            HIT,
            dict(HIT, case="two", expected="clean"),
            dict(HIT, case="three", outcome="budget_skipped"),
        )
        self.assertEqual(report["excluded"], {"budget_skipped": 1})
        metrics = report["results"][0]
        self.assertEqual(metrics["precision"], 0.5)
        self.assertEqual(metrics["recall"], 1)
        self.assertEqual(metrics["share_of_all_positives"], 0.5)

    def test_no_judgment(self) -> None:
        report = self.sweep(dict(HIT, outcome="abstained", expected="clean"))
        metrics = report["results"][0]
        for key in ("precision", "recall", "share_of_all_positives"):
            self.assertIsNone(metrics[key])

    def test_reject_ambiguous_or_invalid_input(self) -> None:
        self.sweep(HIT, cutoff="0", error=True)
        self.sweep(dict(HIT, fresh_decisions=2), error=True)
        self.sweep(dict(HIT, scores={"question": [0.1, 0.2]}), error=True)
        self.sweep(dict(HIT, scores={"question": [0.1], "other": [0.2]}), error=True)

    def test_configured_and_frequency_boundaries(self):
        self.sweep(dict(HIT, outcome="clean"), error=True)
        row: dict = dict(HIT, rule="omnicaliber/unslop-decision-model", outcome="clean")
        self.sweep(row, error=True)
        row["decisions"] = [{"target": {"words": 500}}]
        self.assertEqual(self.sweep(row)["results"][0]["frequency_limited"], 1)
        row["decisions"][0]["target"]["words"] = 499
        self.assertEqual(
            self.sweep(dict(row, outcome="violation"))["results"][0]["true_positives"],
            1,
        )
