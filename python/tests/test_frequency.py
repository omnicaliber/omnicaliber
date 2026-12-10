import json
import unittest
from pathlib import Path
from unittest.mock import patch

from omnicaliber import Document, EmDashFrequency, NoEmDash, run


def findings(document, rule):
    result = run(document, {rule.rule_id: rule}, path="input.md")
    (artifact,) = result["report"]["artifacts"]
    if artifact["failures"]:
        raise AssertionError(artifact["failures"])
    return artifact["findings"]


def spans(finding):
    return [
        (item["span"]["start"], item["span"]["end"]) for item in finding["fragments"]
    ]


class FrequencyTests(unittest.TestCase):
    def test_shared_cases(self):
        cases = json.loads(
            (Path(__file__).parents[2] / "examples/frequency-cases.json").read_text()
        )
        for case in cases:
            with self.subTest(case=case["name"]):
                document = Document(case["source"])
                (finding,) = findings(document, EmDashFrequency(0))
                stats = finding["frequency"]
                if stats is None:
                    self.fail("Expected frequency statistics")
                self.assertEqual(
                    (stats["words"], stats["count"]), (case["words"], case["count"])
                )
                occurrences = [
                    span
                    for item in findings(document, NoEmDash())
                    for span in spans(item)
                ]
                self.assertEqual(spans(finding), occurrences)
                self.assertEqual(stats["rate"], stats["count"] * 1000 / stats["words"])
                for fragment in finding["fragments"]:
                    span = fragment["span"]
                    self.assertEqual(
                        document.source_text(span["start"], span["end"]),
                        fragment["excerpt"],
                    )

    def test_threshold_and_empty_scopes(self):
        document = Document("one—two " + "word " * 198)
        for limit in (5, 6):
            self.assertEqual(findings(document, EmDashFrequency(limit)), [])
        self.assertEqual(len(findings(document, EmDashFrequency(4.99))), 1)
        for source in ("", "—", "```\na—b\n```", "no dashes"):
            self.assertEqual(findings(Document(source), EmDashFrequency(0)), [])
        self.assertEqual(len(findings(Document("one—two"), EmDashFrequency(5))), 1)

    def test_invalid_limits(self):
        for limit in (-1, float("nan"), float("inf"), True, "5"):
            with self.assertRaises(ValueError):
                # Exercise runtime validation of invalid argument types.
                EmDashFrequency(limit)  # ty: ignore[invalid-argument-type]

    def test_passing_scope_does_not_construct_diagnostics(self):
        with patch.object(
            Document, "location", side_effect=AssertionError("unnecessary diagnostic")
        ):
            self.assertEqual(findings(Document("one—two"), EmDashFrequency(500)), [])

    def test_document_average(self):
        source = "one—two—three\n\n" + "word " * 997
        self.assertEqual(findings(Document(source), EmDashFrequency(2)), [])
