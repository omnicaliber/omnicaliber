import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from omnicaliber import Document, EmDashFrequency, em_dash_locations, lint


class FrequencyTests(unittest.TestCase):
    def test_shared_cases(self):
        cases = json.loads(
            (Path(__file__).parents[2] / "examples/frequency-cases.json").read_text()
        )
        for case in cases:
            with self.subTest(case=case["name"]):
                document = Document(case["source"])
                (finding,) = lint(document, [EmDashFrequency(0)])
                stats = finding.frequency
                if stats is None:
                    self.fail("Expected frequency statistics")
                self.assertEqual(
                    (stats.words, stats.count), (case["words"], case["count"])
                )
                self.assertEqual(stats.locations, tuple(em_dash_locations(document)))
                self.assertEqual(finding.location, stats.locations[0])
                self.assertEqual(stats.per_1000_words, stats.count * 1000 / stats.words)
                for location in stats.locations:
                    self.assertEqual(
                        document.source_text(location.start, location.end),
                        location.source_text,
                    )

    def test_threshold_and_empty_scopes(self):
        document = Document("one—two " + "word " * 198)
        for limit in (5, 6):
            self.assertEqual(lint(document, [EmDashFrequency(limit)]), [])
        self.assertEqual(len(lint(document, [EmDashFrequency(4.99)])), 1)
        for source in ("", "—", "```\na—b\n```", "no dashes"):
            self.assertEqual(lint(Document(source), [EmDashFrequency(0)]), [])
        self.assertEqual(len(lint(Document("one—two"), [EmDashFrequency(5)])), 1)

    def test_invalid_limits(self):
        for limit in (-1, float("nan"), float("inf"), True, "5"):
            with self.assertRaises(ValueError):
                # Exercise runtime validation of invalid argument types.
                EmDashFrequency(limit)  # ty: ignore[invalid-argument-type]

    def test_passing_scope_does_not_construct_diagnostics(self):
        with patch.object(
            Document, "location", side_effect=AssertionError("unnecessary diagnostic")
        ):
            self.assertEqual(lint(Document("one—two"), [EmDashFrequency(500)]), [])

    def test_document_average(self):
        source = "one—two—three\n\n" + "word " * 997
        self.assertEqual(lint(Document(source), [EmDashFrequency(2)]), [])

    def test_cli_frequency(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "input.md"
            path.write_text("café&mdash;tea—fin")
            command = [
                sys.executable,
                "-c",
                "from omnicaliber.cli import main; raise SystemExit(main())",
                str(path),
                "--max-em-dashes-per-1000-words",
            ]
            result = subprocess.run([*command, "5"], capture_output=True, text=True)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("Found 2 em dashes in 3 words", result.stdout)
            self.assertEqual(result.stdout.count("UTF-8 bytes"), 2)
            self.assertEqual(result.stdout.count("omnicaliber/em-dash-frequency:"), 1)
            self.assertEqual(
                subprocess.run([*command, "1000"], capture_output=True).returncode, 0
            )
            for limit in ("-1", "nan", "inf", "bad"):
                self.assertEqual(
                    subprocess.run([*command, limit], capture_output=True).returncode, 2
                )
