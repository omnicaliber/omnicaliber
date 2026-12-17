"""Native temporal checks in a document worker."""

import re
import unittest

from omnicaliber import evaluate_ordering
from omnicaliber_worker import DocumentRule, Worker


def procedure(document, _options):
    steps = list(re.finditer(r"\b(setup|teardown)\b", document.prose))
    (report,) = evaluate_ordering(
        events=[{"proposition": step[0]} for step in steps],
        complete=True,
        checks=[
            {
                "scope": "global",
                "pattern": {
                    "kind": "precedence",
                    "cause": "setup",
                    "effect": "teardown",
                },
            }
        ],
    )
    if report["inconclusive"]:
        raise ValueError("Incomplete procedure")
    for index in report["violations"]:
        if index is not None:
            yield document.prose_finding(*steps[index].span(), "Run setup first.")


class OrderingTests(unittest.TestCase):
    def test_worker_uses_original_evidence(self):
        worker = Worker("test", "1", {"steps": DocumentRule(procedure)})
        (response,) = worker.respond(
            {
                "protocol": 2,
                "request": 1,
                "operation": "check",
                "root": "/project",
                "checks": [{"export": "steps", "options": {}}],
                "prose": {"text": "é teardown setup teardown", "words": 4},
            }
        )
        (item,) = response["result"]["findings"]
        self.assertEqual(item["location"]["span"], {"start": 3, "end": 11})

    def test_missing_occurrence_and_missing_clock(self):
        reports = evaluate_ordering(
            events=[{"proposition": "a"}, {"proposition": "b"}],
            complete=False,
            checks=[
                {
                    "scope": "global",
                    "pattern": {"kind": "existence", "proposition": "c"},
                },
                {
                    "scope": {"after": "a"},
                    "pattern": {
                        "kind": "response",
                        "stimulus": "a",
                        "response": "b",
                        "within": {"bytes": 1},
                    },
                },
            ],
        )
        self.assertEqual([r["inconclusive"] for r in reports], [[None], [0]])
        with self.assertRaises(ValueError):
            evaluate_ordering(events=[], complete=True, checks=[{"unknown": 1}])

    def test_published_glossary_has_no_drafts_or_duplicate_definitions(self):
        reports = evaluate_ordering(
            events=[
                {"proposition": "draft"},
                {"proposition": "publish"},
                {"proposition": "define", "subject": "claim"},
                {"proposition": "define", "subject": "term"},
                {"proposition": "define", "subject": "claim"},
                {"proposition": "draft"},
            ],
            complete=True,
            checks=[
                {
                    "scope": {"after": "publish"},
                    "pattern": {"kind": "absence", "proposition": "draft"},
                },
                {
                    "scope": "global",
                    "pattern": {
                        "kind": "bounded_existence",
                        "proposition": "define",
                        "at_most": 1,
                    },
                },
            ],
        )
        self.assertEqual([r["violations"] for r in reports], [[5], [4]])

    def test_null_bound_does_not_disable_the_deadline(self):
        events = [
            {"proposition": "speech", "at": {"milliseconds": 0}},
            {"proposition": "caption", "at": {"milliseconds": 100}},
        ]
        pattern = {"kind": "response", "stimulus": "speech", "response": "caption"}
        check = {"scope": "global", "pattern": pattern}
        (report,) = evaluate_ordering(events=events, complete=True, checks=[check])
        self.assertEqual(report, {"violations": [], "inconclusive": []})
        invalid = {**check, "pattern": {**pattern, "within": None}}
        with self.assertRaises(ValueError):
            evaluate_ordering(events=events, complete=True, checks=[invalid])
