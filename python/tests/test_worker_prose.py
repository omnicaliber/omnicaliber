"""Native indexes at the worker boundary, exercised without the native parser."""

import json
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path

from omnicaliber_worker import LocatedText

ROOT = Path(__file__).resolve().parents[2]


def ask(script, text, *checks):
    """Send one request to a worker, and return its response to each check."""
    request = {
        "protocol": 2,
        "request": 1,
        "operation": "check",
        "root": str(ROOT),
        "prose": {"text": text, "words": len(text.split())},
        "checks": checks,
    }
    result = subprocess.run(
        [sys.executable, str(ROOT / script)],
        input=json.dumps(request) + "\n",
        text=True,
        capture_output=True,
        check=True,
        timeout=30,
    )
    return [json.loads(line) for line in result.stdout.splitlines()]


class LocatedTextTests(unittest.TestCase):
    def test_byte_span_recovers_regex_matches(self):
        for source in ("", "skill", "Résumé skill", "😀 café"):
            located = LocatedText(source)
            encoded = source.encode()
            for match in re.finditer(r"skill|😀|café|(?= )|$", source):
                with self.subTest(source=source, match=match.span()):
                    span = located.byte_span(*match.span())
                    start, end = span["start"], span["end"]
                    self.assertEqual(start, len(source[: match.start()].encode()))
                    self.assertEqual(encoded[start:end].decode(), match.group())
                    self.assertEqual(end, start + len(match.group().encode()))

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
            located.byte_span(3, 3)
        with self.assertRaises(ValueError):
            LocatedText("").span(0, 0)
        for text in ["\ud800", "\udfff", "\ud83d\ude00"]:
            with self.assertRaises(UnicodeEncodeError):
                LocatedText(text)

    def test_phrase_worker_repeats_nonoverlapping_fixes_and_rejects_empty(self):
        phrase = {"export": "avoid", "options": {"phrase": "aa", "replacement": "b"}}
        empty = {"export": "avoid", "options": {"phrase": ""}}
        located, failed = ask("examples/plugins/rule.py", "é 😀 aaaa", phrase, empty)
        findings = located["result"]["findings"]
        spans = [finding["location"]["span"] for finding in findings]
        self.assertEqual(spans, [{"start": 8, "end": 10}, {"start": 10, "end": 12}])
        for finding, span in zip(findings, spans, strict=True):
            self.assertEqual(
                finding["fix"]["edits"], [{"span": span, "replacement": "b"}]
            )
        self.assertIn("phrase must not be empty", failed["error"])

    def test_spec_worker_locates_regex_evidence_after_unicode(self):
        text = (
            "é é 😀 Requirement: REQ-001 | current | #1 | AC-001 :: TODO End. "
            "Acceptance: AC-001 :: Given a When b Then c End."
        )
        review = {"export": "review", "options": {}}
        (response,) = ask("examples/spec-driven/rules.py", text, review)
        (finding,) = response["result"]["findings"]
        span = finding["location"]["span"]
        self.assertEqual(text.encode()[span["start"] : span["end"]], b"TODO")

    def test_import_does_not_load_native_parser(self):
        result = subprocess.run(
            [
                sys.executable,
                "-S",
                "-c",
                (
                    "from omnicaliber_worker import LocatedText; import sys; "
                    "assert 'omnicaliber._native' not in sys.modules; "
                    "assert LocatedText('é').span(0, 1) == {'start': 0, 'end': 2}"
                ),
            ],
            env={**os.environ, "PYTHONPATH": str(ROOT / "python")},
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
