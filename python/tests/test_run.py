"""Python callbacks use Rust baseline and completion policy."""

import gc
import json
import unittest
from dataclasses import replace
from pathlib import Path

from omnicaliber import (
    Document,
    EmDashFrequency,
    Finding,
    Frequency,
    NoEmDash,
    list_rules,
    run,
)


def em_dash_finding(document):
    """Return a custom callback finding for the first em dash."""
    start = document.source.encode().index("—".encode())
    return Finding(
        "custom/dash", "Avoid em dashes.", document.location(start, start + 3)
    )


class SharedRunTests(unittest.TestCase):
    def test_baseline_reuse_and_failure_preserve_findings(self):
        document = Document("An example—aside.")

        class Dash:
            def check(self, document):
                yield em_dash_finding(document)

        # Built-in em-dash findings are warnings; the callback's error gates.
        rules = {"omnicaliber/no-em-dash": NoEmDash(), "custom/dash": Dash()}
        initial = run(document, rules, path="input.md", generate_baseline=True)
        self.assertEqual(initial["report"]["gate"], "findings")
        severities = [
            f["severity"] for f in initial["report"]["artifacts"][0]["findings"]
        ]
        self.assertEqual(sorted(severities), ["error", "warning"])
        baseline = json.dumps(initial["baseline"])
        accepted = run(document, rules, path="input.md", baseline=baseline)
        self.assertEqual(accepted["report"]["gate"], "clean")
        findings = accepted["report"]["artifacts"][0]["findings"]
        self.assertTrue(all(finding["accepted"] for finding in findings))

        class Partial:
            def check(self, document):
                yield em_dash_finding(document)
                raise ValueError("failed after yielding")

        partial = run(
            document,
            {"custom/partial": Partial()},
            path="input.md",
            generate_baseline=True,
        )
        self.assertEqual(partial["report"]["completion"], "partial")
        self.assertEqual(partial["report"]["gate"], "error")
        self.assertEqual(len(partial["report"]["artifacts"][0]["findings"]), 1)
        self.assertIsNone(partial["baseline"])
        self.assertIsNotNone(partial["baseline_error"])

    def test_semantic_revision_and_duplicate_ambiguity(self):
        class Dash:
            def check(self, document):
                yield em_dash_finding(document)

        rules = {"omnicaliber/no-em-dash": NoEmDash(), "custom/dash": Dash()}
        original = Document("An example—aside.")
        initial = run(
            original, rules, path="input.md", semantics="v1", generate_baseline=True
        )
        baseline = json.dumps(initial["baseline"])
        changed = run(
            original, rules, path="input.md", semantics="v2", baseline=baseline
        )
        # The caller's revision covers its own callbacks, not built-in rules.
        self.assertEqual(
            {
                finding["rule_id"]: finding["accepted"]
                for finding in changed["report"]["artifacts"][0]["findings"]
            },
            {"omnicaliber/no-em-dash": True, "custom/dash": False},
        )
        duplicate = run(
            Document("An example—aside.\nAn example—aside."),
            rules,
            path="input.md",
            semantics="v1",
            baseline=baseline,
        )
        artifact = duplicate["report"]["artifacts"][0]
        self.assertEqual(duplicate["report"]["version"], 4)
        self.assertTrue(all(not f["accepted"] for f in artifact["findings"]))
        self.assertTrue(
            all(m["state"] == "ambiguous" for m in artifact["comparison"]["matches"])
        )

    def test_nonfinite_confidence_preserves_valid_siblings(self):
        document = Document("a—b")

        class InvalidConfidence:
            def __init__(self, confidence):
                self.confidence = confidence

            def check(self, document):
                original = em_dash_finding(document)
                yield original
                yield replace(original, confidence=self.confidence)
                yield original

        for confidence in (float("nan"), float("inf"), float("-inf")):
            with self.subTest(confidence=confidence):
                result = run(
                    document,
                    {"project/check": InvalidConfidence(confidence)},
                    path="input.md",
                    generate_baseline=True,
                )
                self.assertEqual(result["report"]["completion"], "partial")
                self.assertEqual(result["report"]["gate"], "error")
                artifact = result["report"]["artifacts"][0]
                self.assertEqual(len(artifact["findings"]), 2)
                self.assertEqual(len(artifact["failures"]), 1)
                self.assertIsNone(result["baseline"])
                self.assertIsNotNone(result["baseline_error"])

    def test_frequency_measurements_survive_capture(self):
        document = Document("a—b")

        class Measured:
            def check(self, document):
                location = document.location(1, 4)
                yield Finding(
                    "custom/frequency",
                    "Too frequent.",
                    location,
                    Frequency(1, 2, 500.0, 0.0, (location,)),
                )

        result = run(document, {"custom/frequency": Measured()}, path="input.md")
        self.assertEqual(
            result["report"]["artifacts"][0]["findings"][0]["frequency"],
            {
                "count": 1,
                "occurrences": None,
                "words": 2,
                "rate": 500.0,
                "per": 1000,
                "maximum": 0.0,
                "exceeded": True,
            },
        )

    def test_builtin_frequency_reports_measurements(self):
        result = run(
            Document("a—b"),
            {"omnicaliber/em-dash-frequency": EmDashFrequency(0)},
            path="input.md",
        )
        (finding,) = result["report"]["artifacts"][0]["findings"]
        self.assertEqual(finding["producer"], {"runner": "builtin"})
        stats = finding["frequency"]
        self.assertEqual((stats["count"], stats["per"], stats["maximum"]), (1, 1000, 0))
        self.assertEqual(stats["rate"], 1000 / stats["words"])
        self.assertTrue(stats["exceeded"])

    def test_first_party_provenance_survives_equivalent_handle_collection(self):
        for factory in (NoEmDash, lambda: EmDashFrequency(1)):
            with self.subTest(factory=factory):
                discarded = factory()
                surviving = factory()
                del discarded
                gc.collect()
                result = run(
                    Document("a—b"),
                    {surviving.rule_id: surviving},
                    path="input.md",
                )
                self.assertEqual(result["report"]["completion"], "complete")
                findings = result["report"]["artifacts"][0]["findings"]
                self.assertEqual(len(findings), 1)
                self.assertEqual(findings[0]["rule_id"], surviving.rule_id)

    def test_reserved_identity_requires_sdk_handle_before_callbacks(self):
        document = Document("a—b")
        called = []

        class Callback:
            def check(self, document):
                called.append(True)
                yield em_dash_finding(document)

        for identity in ("omnicaliber/no-em-dash", "no-em-dash", "builtin/no-em-dash"):
            with self.subTest(identity=identity), self.assertRaises(ValueError):
                run(document, {identity: Callback()}, path="input.md")
            self.assertEqual(called, [])
        for identity in ("project/renamed", "omnicaliber/em-dash-frequency"):
            with self.subTest(identity=identity), self.assertRaises(ValueError):
                run(document, {identity: NoEmDash()}, path="input.md")

    def test_first_party_handles_reject_callbacks(self):
        handle = EmDashFrequency(1)
        with self.assertRaises(AttributeError):
            handle.max_per_1000_words = 2  # ty: ignore[invalid-assignment]

        class CustomNoEmDash(NoEmDash):
            def check(self, document):
                del document
                return []

        with self.assertRaises(ValueError):
            run(
                Document("a—b"),
                {"omnicaliber/no-em-dash": CustomNoEmDash()},
                path="input.md",
            )

    def test_metadata_lists_rule_owned_schemas_without_evaluation(self):
        catalog = list_rules()
        expected = json.loads(
            (
                Path(__file__).resolve().parents[2] / "schemas/rules-native.json"
            ).read_text()
        )
        self.assertEqual(
            [rule["id"] for rule in catalog], [rule["id"] for rule in expected]
        )
        self.assertEqual(len({rule["id"] for rule in catalog}), len(catalog))
        preferred = next(
            rule for rule in catalog if rule["id"] == "omnicaliber/preferred-terms"
        )
        self.assertTrue(preferred["availability"]["available"])
        self.assertIn("terms", preferred["options_schema"]["properties"])
        self.assertTrue(preferred["summary"])

    def test_configured_options_change_baseline_semantics(self):
        document = Document("An example—aside.")
        reports = [
            run(
                document,
                {"omnicaliber/em-dash-frequency": EmDashFrequency(maximum)},
                path="input.md",
            )
            for maximum in (1, 2)
        ]
        self.assertNotEqual(
            reports[0]["report"]["artifacts"][0]["evaluation_identities"],
            reports[1]["report"]["artifacts"][0]["evaluation_identities"],
        )
