"""Native indexes at the worker boundary, exercised without the native parser."""

import json
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path

from omnicaliber_worker.prose import LocatedText

ROOT = Path(__file__).resolve().parents[2]


class LocatedTextTests(unittest.TestCase):
    def test_regex_ranges_after_unicode(self):
        text = "é e\u0301 😀 café café"
        located = LocatedText(text)
        self.assertEqual(
            [located.span(*match.span()) for match in re.finditer("café", text)],
            [{"start": 12, "end": 17}, {"start": 18, "end": 23}],
        )
        self.assertEqual(located.span(2, 4), {"start": 3, "end": 6})
        self.assertEqual(located.span(5, 6), {"start": 7, "end": 11})

    def test_invalid_ranges_and_surrogates(self):
        located = LocatedText("😀é")
        for start, end in [(-1, 1), (1, 0), (0, 0), (0, 3), (True, 2), (0, 1.5)]:
            with self.subTest(start=start, end=end), self.assertRaises(ValueError):
                located.span(start, end)  # ty: ignore[invalid-argument-type]
        with self.assertRaises(ValueError):
            LocatedText("").span(0, 0)
        for text in ["\ud800", "\udfff", "\ud83d\ude00"]:
            with self.assertRaises(UnicodeEncodeError):
                LocatedText(text)

    def test_phrase_worker_repeats_nonoverlapping_fixes_and_rejects_empty(self):
        request = {
            "protocol": 1,
            "operation": "check",
            "prose": {"text": "é 😀 aaaa"},
            "options": {"phrase": "aa", "replacement": "b"},
        }
        command = [sys.executable, str(ROOT / "examples/plugins/rule.py")]
        result = subprocess.run(
            command,
            input=json.dumps(request),
            text=True,
            capture_output=True,
            check=True,
        )
        findings = json.loads(result.stdout)["result"]["findings"]
        self.assertEqual(
            [f["span"] for f in findings],
            [{"start": 8, "end": 10}, {"start": 10, "end": 12}],
        )
        for finding in findings:
            self.assertEqual(
                finding["fix"]["edits"], [{"span": finding["span"], "replacement": "b"}]
            )
        request["options"]["phrase"] = ""
        result = subprocess.run(
            command,
            input=json.dumps(request),
            text=True,
            capture_output=True,
            timeout=5,
            check=False,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("phrase must not be empty", result.stderr)

    def test_spec_worker_locates_regex_evidence_after_unicode(self):
        text = (
            "é é 😀 Requirement: REQ-001 | current | #1 | AC-001 :: TODO End. "
            "Acceptance: AC-001 :: Given a When b Then c End."
        )
        result = subprocess.run(
            [sys.executable, str(ROOT / "examples/spec-driven/rules.py")],
            input=json.dumps(
                {
                    "protocol": 1,
                    "operation": "check",
                    "export": "review",
                    "prose": {"text": text},
                }
            ),
            capture_output=True,
            text=True,
            check=True,
        )
        findings = json.loads(result.stdout)["result"]["findings"]
        self.assertEqual(len(findings), 1)
        span = findings[0]["span"]
        self.assertEqual(text.encode()[span["start"] : span["end"]], b"TODO")

    def test_import_does_not_load_native_parser(self):
        result = subprocess.run(
            [
                sys.executable,
                "-S",
                "-c",
                (
                    "from omnicaliber_worker.prose import LocatedText; import sys; "
                    "assert 'omnicaliber._native' not in sys.modules; "
                    "assert LocatedText('é').span(0, 1) == {'start': 0, 'end': 2}"
                ),
            ],
            env={**os.environ, "PYTHONPATH": str(ROOT / "python")},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
