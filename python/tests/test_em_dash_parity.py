import json
import unittest
from pathlib import Path

from omnicaliber import Document, EmDashFrequency, NoEmDash, lint


class EmDashParityTests(unittest.TestCase):
    def test_shared_findings(self):
        cases = json.loads(
            (
                Path(__file__).parents[2] / "tests/fixtures/em-dash-rules.json"
            ).read_text()
        )
        for case in cases:
            with self.subTest(case=case["name"]):
                document = Document(case["source"])
                actual = []
                for finding in lint(
                    document, [NoEmDash(), EmDashFrequency(case["maximum"])]
                ):
                    stats = finding.frequency
                    actual.append(
                        {
                            "rule_id": finding.rule_id,
                            "message": finding.message,
                            "span": [finding.location.start, finding.location.end],
                            "frequency": None
                            if stats is None
                            else {
                                "count": stats.count,
                                "words": stats.words,
                                "rate": stats.per_1000_words,
                                "maximum": stats.max_per_1000_words,
                                "spans": [
                                    [loc.start, loc.end] for loc in stats.locations
                                ],
                            },
                        }
                    )
                self.assertEqual(actual, case["findings"])
