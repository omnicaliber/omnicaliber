"""The worker SDKs consume the same projection fixtures without native bindings."""

import json
import unittest
from dataclasses import FrozenInstanceError
from pathlib import Path

from omnicaliber_worker import Invocation

FIXTURE = Path(__file__).resolve().parents[2] / "tests/fixtures/worker-views.json"


def inputs():
    return json.loads(FIXTURE.read_text())


class WorkerViewTests(unittest.TestCase):
    def test_prose_range_uses_absolute_utf8_offsets(self):
        supplied = inputs()
        supplied["prose"]["segments"][0].update(
            text="éabc", span={"start": 7, "end": 12}
        )
        invocation = Invocation(supplied)
        evidence = invocation.prose("prose").segments[0].evidence
        finding = invocation.finding("problem", evidence, prose_range=(1, 3))
        self.assertEqual(
            invocation.encode(finding)["facts"][0]["span"], {"start": 9, "end": 11}
        )
        for span in [(0, 0), (-1, 1), (0, 5)]:
            with self.assertRaisesRegex(ValueError, "invalid prose range"):
                invocation.encode(
                    invocation.finding("problem", evidence, prose_range=span)
                )
        with self.assertRaisesRegex(ValueError, "mapped-prose"):
            invocation.encode(
                invocation.finding(
                    "problem",
                    invocation.comments("comments").comments[0].evidence,
                    prose_range=(0, 1),
                )
            )

    def test_operand_and_key_evidence(self):
        supplied = inputs()
        item = supplied["declarations"]["declarations"][0]
        item["operator"] = "+="
        item["operand"] = [
            {"id": "mapping", "kind": "object"},
            {
                "id": "value",
                "parent": "mapping",
                "kind": "leaf",
                "computed_key_id": "key",
                "computed_key_reference": "Reasons.IDLE",
                "reference": "Flags.X",
            },
            {
                "id": "nested",
                "parent": "mapping",
                "kind": "object",
                "key": "ads-hide",
                "key_id": "static",
            },
            {"id": "child", "parent": "nested", "kind": "spread"},
            {
                "id": "other",
                "parent": "mapping",
                "kind": "leaf",
                "key": "ads-hide",
                "key_id": "again",
            },
        ]
        update = Invocation(supplied).declarations("declarations").declarations[0]
        self.assertEqual(update.operator, "+=")
        self.assertFalse(update.parts)
        root, part, nested, child, other = update.operand
        self.assertEqual(root.children, (part, nested, other))
        self.assertEqual(nested.children, (child,))
        self.assertIsNone(part.key_evidence)
        if nested.key_evidence is None:
            self.fail("missing static key")
        self.assertEqual(nested.key_evidence.alias, "static")
        self.assertEqual(part.reference, "Flags.X")
        self.assertEqual(part.computed_key_reference, "Reasons.IDLE")
        if part.computed_key_evidence is None:
            self.fail("missing key evidence")
        self.assertEqual(part.computed_key_evidence.alias, "key")
        self.assertEqual(part.evidence.alias, "value")

    def test_views_keep_values_evidence_and_coverage_distinct(self):
        invocation = Invocation(inputs())
        prose = invocation.prose("prose")
        self.assertFalse(prose.complete)
        self.assertIsNone(prose.segments[0].confidence)
        self.assertEqual(prose.outcomes[0].reason, "extraction failed")
        comments = invocation.comments("comments")
        self.assertIsNone(comments.comments[0].context)
        self.assertEqual(comments.errors, ("context unavailable",))
        context = comments.comments[1].context
        self.assertIsNotNone(context)
        if context is None:
            self.fail("expected context")
        self.assertEqual(context.text, "code")
        self.assertEqual(context.evidence.alias, "ctx")
        declarations = invocation.declarations("declarations")
        self.assertFalse(declarations.complete)
        declared, other = declarations.declarations
        self.assertEqual((declared.name, declared.kind), ("MAX", "constant"))
        self.assertEqual(declared.value.value, "10000000")
        self.assertIsNotNone(declared.comment)
        if declared.comment is None or declared.value_evidence is None:
            self.fail("expected comment and value evidence")
        self.assertEqual(declared.comment.evidence.alias, "decl-comment")
        self.assertEqual(declared.value_evidence.alias, "decl-value")
        self.assertEqual(other.value.reason, "mapping")
        self.assertIsNone(other.value_evidence)
        self.assertIsNone(other.comment)
        graph = invocation.relationships("graph")
        self.assertFalse(graph.nodes[0].absence_complete)
        self.assertEqual(graph.nodes[0].id, "node")
        self.assertEqual(graph.nodes[0].evidence.alias, "node-evidence")
        self.assertEqual(graph.edges[0].evidence.alias, "edge-evidence")
        row = invocation.records("records")[0]
        self.assertEqual(row.errors, ("missing value",))
        self.assertEqual(row.fields["missing"].kind, "missing")
        self.assertEqual(row.fields["null"].kind, "null")
        result = invocation.result(
            [
                invocation.finding(
                    "valid",
                    prose.segments[0].evidence,
                    context.evidence,
                    graph.nodes[0].evidence,
                    row.fields["null"],
                ),
                invocation.finding("invalid", row.fields["missing"]),
            ]
        )
        self.assertEqual(len(result["findings"]), 1)
        self.assertIn("prose: incomplete projection", result["errors"])
        self.assertIn("comments: context unavailable", result["errors"])
        self.assertIn("declarations: incomplete projection", result["errors"])

    def test_captured_values_and_handles_survive_mutation(self):
        supplied = inputs()
        invocation = Invocation(supplied)
        supplied["prose"]["segments"][0]["text"] = "changed"
        invocation.inputs["prose"]["identity"] = "changed"
        invocation.inputs["prose"]["segments"][0]["id"] = "changed"
        segment = invocation.prose("prose").segments[0]
        self.assertEqual(segment.text, "hello")
        self.assertEqual(segment.evidence.identity, "a" * 64)
        with self.assertRaises(FrozenInstanceError):
            segment.text = "changed"  # ty: ignore[invalid-assignment]
        graph = invocation.relationships("graph")
        nested = graph.nodes[0].attributes["nested"]
        self.assertIsInstance(nested, dict)
        if isinstance(nested, dict):
            nested["value"] = "changed"
        self.assertEqual(
            invocation.relationships("graph").nodes[0].attributes["nested"],
            {"value": "original"},
        )

    def test_results_survive_foreign_handles_and_later_failure(self):
        invocation = Invocation(inputs())
        foreign = Invocation(inputs()).prose("prose").segments[0].evidence
        evidence = invocation.prose("prose").segments[0].evidence
        invocation.outcome("prose", "s", "not collected")

        def check():
            yield invocation.finding("valid", evidence, code="valid")
            yield invocation.finding("foreign", foreign)
            yield invocation.outcome("prose", "omitted", "extraction omitted target")
            raise RuntimeError("later callback failed")

        result = invocation.result(check())
        self.assertEqual(len(result["findings"]), 1)
        self.assertEqual(len(result["outcomes"]), 1)
        self.assertEqual(result["findings"][0]["code"], "valid")
        self.assertIn("later callback failed", result["errors"])
        self.assertIn("evidence belongs to another invocation", result["errors"])
        with self.assertRaises(ValueError):
            invocation.outcome("prose", "unknown", "unknown")

    def test_empty_malformed_and_wrong_capabilities(self):
        supplied = inputs()
        supplied["prose"]["segments"] = []
        invocation = Invocation(supplied)
        self.assertEqual(invocation.prose("prose").segments, ())
        self.assertTrue(invocation.result([])["errors"])
        for accessor in (
            invocation.prose,
            invocation.comments,
            invocation.relationships,
            invocation.records,
        ):
            with self.assertRaises(ValueError):
                accessor("records" if accessor != invocation.records else "prose")
        supplied = inputs()
        del supplied["prose"]["segments"][0]["text"]
        invocation = Invocation(supplied)

        def check():
            yield invocation.finding(
                "valid sibling", invocation.records("records")[0].fields["null"]
            )
            invocation.prose("prose")

        result = invocation.result(check())
        self.assertEqual(len(result["findings"]), 1)
        self.assertIn("invalid prose segment", result["errors"])

    def test_confidence_is_optional_but_supplied_values_must_be_probabilities(self):
        for confidence in (None, True, "0.9", -0.1, 1.1, float("nan")):
            supplied = inputs()
            supplied["prose"]["segments"][0]["confidence"] = confidence
            with self.assertRaisesRegex(ValueError, "invalid prose segment"):
                Invocation(supplied).prose("prose")
        supplied = inputs()
        supplied["prose"]["segments"][0]["confidence"] = 0.95
        self.assertEqual(
            Invocation(supplied).prose("prose").segments[0].confidence, 0.95
        )
