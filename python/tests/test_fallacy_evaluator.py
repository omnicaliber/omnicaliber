"""Evaluation reports retain evidence when provider requests fail."""

import contextlib
import io
import json
import runpy
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch


class FallacyEvaluatorTests(unittest.TestCase):
    def test_partial_failures_preserve_findings_and_unknown_judgments(self):
        script = (
            Path(__file__).resolve().parents[2]
            / "examples/evaluate-logical-fallacies.py"
        )
        main = runpy.run_path(str(script))["main"]
        cases = [
            {"name": "clean", "text": "Clean text.", "expected": []},
            {
                "name": "violation",
                "text": "An argument.",
                "expected": ["straw_man", "false_cause"],
            },
            {"name": "all-failed", "text": "An argument.", "expected": ["ad_hominem"]},
        ]
        responses = [
            subprocess.CompletedProcess(
                [],
                2,
                "Review document for ad_hominem (model score 0.950)\n",
                "ad_hominem: score=0.950000\nstraw_man: provider error\n",
            ),
            subprocess.CompletedProcess(
                [], 2, "", "false_cause: score=0.100000\nstraw_man: provider error\n"
            ),
            subprocess.CompletedProcess([], 2, "", "missing credentials\n"),
        ]
        output = io.StringIO()
        corpus = "\n".join(json.dumps(case) for case in cases)
        with (
            patch("pathlib.Path.read_text", return_value=corpus),
            patch("subprocess.run", side_effect=responses),
            contextlib.redirect_stdout(output),
        ):
            status = main()
        self.assertEqual(status, 1)
        report = output.getvalue()
        self.assertIn("cases=3, false_positives=1, missed=1, errors=3", report)
        self.assertIn("Unevaluated expected labels: ['straw_man']", report)
        self.assertIn("Unevaluated expected labels: ['ad_hominem']", report)
        self.assertIn("found=['ad_hominem']", report)


if __name__ == "__main__":
    unittest.main()
