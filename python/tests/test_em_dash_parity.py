import json
import unittest
from pathlib import Path

from omnicaliber import Document, EmDashFrequency, NoEmDash, run


class EmDashParityTests(unittest.TestCase):
    def test_shared_findings(self):
        cases = json.loads(
            (
                Path(__file__).parents[2] / "tests/fixtures/em-dash-rules.json"
            ).read_text()
        )
        for case in cases:
            with self.subTest(case=case["name"]):
                frequency = EmDashFrequency(case["maximum"])
                result = run(
                    Document(case["source"]),
                    {NoEmDash.rule_id: NoEmDash(), frequency.rule_id: frequency},
                    path="input.md",
                )
                (artifact,) = result["report"]["artifacts"]
                self.assertEqual(artifact["failures"], [])
                actual = []
                ordered = sorted(
                    artifact["findings"],
                    key=lambda f: (f["fragments"][0]["span"]["start"], f["rule_id"]),
                )
                for finding in ordered:
                    stats = finding["frequency"]
                    spans = [
                        [item["span"]["start"], item["span"]["end"]]
                        for item in finding["fragments"]
                    ]
                    actual.append(
                        {
                            "rule_id": finding["rule_id"],
                            "message": finding["message"],
                            "span": spans[0],
                            "frequency": None
                            if stats is None
                            else {
                                "count": stats["count"],
                                "words": stats["words"],
                                "rate": stats["rate"],
                                "maximum": stats["maximum"],
                                "spans": spans,
                            },
                        }
                    )
                self.assertEqual(actual, case["findings"])
