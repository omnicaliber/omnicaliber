"""Semantic comment rules keep findings and uncertainty separate."""

import unittest

from comment_rules import check
from evaluate import compare, labeled_rules
from omnicaliber_worker import Decisions, Invocation


def check_comments(comments, rule, decide):
    comments = {
        "capability": "omnicaliber/code-comments@1",
        "complete": True,
        "snapshot": {"digest": "a" * 64, "byte_length": 100},
        **comments,
    }
    invocation = Invocation(
        {"comments": comments},
        Decisions(
            lambda message: {
                "id": message["id"],
                "result": {"answers": decide(message["state"], message["questions"])},
            }
        ),
    )
    result = invocation.result(check(invocation, rule))
    return result["findings"], result["errors"] + [
        item["reason"] for item in result["outcomes"]
    ]


class SemanticRuleTests(unittest.TestCase):
    def test_calibrate_only_enabled_rules(self) -> None:
        rule = "consistent-with-code"
        config = {"rules": {f"comment-policy/{rule}": {}}}
        labels = [{"file": "claim.rs", rule: "incomplete"}]
        self.assertEqual(labeled_rules(config, labels), [rule])
        config["rules"]["comment-policy/what-not-why"] = {}
        with self.assertRaisesRegex(ValueError, "Label every enabled"):
            labeled_rules(config, labels)

    def test_calibration_requires_evidence_for_clean_and_inconclusive(self) -> None:
        rule = "consistent-with-code"
        key = f"comment-policy/{rule}"
        artifact = {"findings": [], "failures": [], "completed": []}
        self.assertEqual(compare(artifact, rule, "clean")["actual"], "failed")
        artifact["failures"].append({"extension": key, "status": "inconclusive"})
        self.assertEqual(compare(artifact, rule, "incomplete")["actual"], "incomplete")
        artifact["failures"].append({"extension": key, "status": "failed"})
        artifact["findings"].append({"rule_id": key})
        result = compare(artifact, rule, "incomplete")
        self.assertEqual(result["actual"], "failed")
        self.assertEqual(len(result["findings"]), 1)

    def test_semantic_findings_survive_uncertainty(self) -> None:
        comments = {
            "identity": "snapshot",
            "errors": [],
            "comments": [
                {
                    "id": "comment-0",
                    "text": "Returns zero",
                    "context_id": "context-0",
                    "context": "return 1",
                    "documentation": False,
                    "context_complete": True,
                },
                {
                    "id": "comment-1",
                    "text": "why",
                    "context": "",
                    "documentation": False,
                    "context_complete": False,
                },
            ],
        }
        findings, errors = check_comments(
            comments,
            "consistent-with-code",
            lambda *_: {"sufficient": 0.99, "violation": 0.99},
        )
        self.assertEqual(len(findings), 1)
        self.assertEqual(
            [x["fact"] for x in findings[0]["facts"]], ["comment-0", "context-0"]
        )
        self.assertTrue(any("insufficient" in error for error in errors))
        findings, errors = check_comments(
            comments,
            "consistent-with-code",
            lambda *_: {"sufficient": 0.5, "violation": 0.99},
        )
        self.assertEqual(findings, [])
        self.assertTrue(errors)

    def test_confident_clean_judgment_completes(self) -> None:
        comments = {
            "identity": "snapshot",
            "errors": [],
            "comments": [
                {
                    "id": "comment-0",
                    "text": "Reserve one byte",
                    "context_id": "context-0",
                    "context": "value.min(255)",
                    "documentation": False,
                    "context_complete": True,
                },
            ],
        }
        findings, errors = check_comments(
            comments, "what-not-why", lambda *_: {"violation": 0.01}
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, [])

    def test_extraction_errors_survive_without_comments(self) -> None:
        findings, errors = check_comments(
            {"identity": "snapshot", "errors": ["parse failed"], "comments": []},
            "what-not-why",
            lambda *_: {"violation": 0.01},
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, ["comments: parse failed"])

    def test_missing_sufficiency_answer_is_a_failure(self) -> None:
        findings, errors = check_comments(
            {
                "identity": "snapshot",
                "errors": [],
                "comments": [
                    {
                        "id": "comment-0",
                        "text": "Returns zero",
                        "context_id": "context-0",
                        "context": "return 1",
                        "documentation": False,
                        "context_complete": True,
                    }
                ],
            },
            "consistent-with-code",
            lambda *_: {"violation": 0.99},
        )
        self.assertEqual(findings, [])
        self.assertEqual(errors, ["model answer set mismatch"])


if __name__ == "__main__":
    unittest.main()
