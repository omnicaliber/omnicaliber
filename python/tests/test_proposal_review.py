"""Approved-record review keeps contradictions separate from missing evidence."""

import copy
import importlib.util
import json
import unittest
from pathlib import Path
from unittest.mock import patch

from omnicaliber_worker import CAPABILITY, Decisions

EXAMPLES = Path(__file__).resolve().parents[2] / "examples/plugins"
SPEC = importlib.util.spec_from_file_location("proposal", EXAMPLES / "proposal.py")
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("missing proposal worker")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


def request():
    policy = json.loads((EXAMPLES / "review-policy.json").read_text())
    options = policy["rules"]["proposal/review"]["options"]
    options["targets"] = (
        options["targets"][:-1]
        + policy["rules"]["proposal/review-local"]["options"]["targets"]
        + options["targets"][-1:]
    )
    sources = {
        "primary": json.loads((EXAMPLES / "review-document.json").read_text()),
        "approved": json.loads((EXAMPLES / "review-approved.json").read_text()),
    }
    inputs = {}
    for name, projection in MODULE.review_inputs(options).items():
        fields = []
        for alias, selector in projection.fields.items():
            value = sources[projection.source]
            for key in selector.removeprefix("$.").split("."):
                value = value[key]
            if value is None:
                cell = {"kind": "null"}
            elif isinstance(value, bool):
                cell = {"kind": "boolean", "value": value}
            elif isinstance(value, str):
                cell = {"kind": "string", "value": value}
            else:
                cell = {"kind": "decimal", "value": str(value)}
            fields.append(
                {
                    "id": alias,
                    "selector": selector,
                    "value": cell,
                    "location": {"span": {"start": 0, "end": 1}},
                }
            )
        inputs[name] = {
            "capability": CAPABILITY,
            "source": {"role": projection.source, "path": projection.source + ".json"},
            "identity": "a" * 64,
            "snapshot": {"digest": "b" * 64, "byte_length": 1},
            "complete": True,
            "fields": fields,
        }
    return {
        "protocol": 2,
        "request": 1,
        "operation": "check-inputs@1",
        "export": "review",
        "options": options,
        "inputs": inputs,
    }


def decide(_self, state, _questions):
    claim = json.loads(state).get("claim", "")
    return {
        "coherent": 0.99,
        "contradiction": 0.99 if "including backups" in claim else 0.01,
        "supported": 0.99 if claim == "Store primary data in the EU." else 0.01,
    }


def set_field(req, name, alias, kind, value):
    for field in req["inputs"][name]["fields"]:
        if field["id"] == alias:
            field["value"] = {"kind": kind, "value": value}


class ProposalReviewTests(unittest.TestCase):
    def run_request(self, req=None, decision=decide):
        with patch.object(Decisions, "decide", decision):
            return MODULE.WORKER.handle(
                req or request(), Decisions(lambda _message: None)
            )

    def test_document_examples_and_two_sided_evidence(self):
        result = self.run_request()
        self.assertEqual(
            [item["message"].split(":")[0] for item in result["findings"]],
            ["contradiction", "number", "date", "term"],
        )
        self.assertEqual(
            [error.split(":")[0] for error in result["errors"]],
            ["partial", "missing", "conflict", "incomplete"],
        )
        for finding in result["findings"]:
            self.assertEqual(len(finding["facts"]), 2)
            self.assertTrue(finding["facts"][0]["input"].endswith("r0"))
            self.assertTrue(finding["facts"][1]["input"].endswith("r1"))
            self.assertEqual([fact["fact"] for fact in finding["facts"]], ["value"] * 2)

    def test_identity_mismatch_never_compares_similar_numbers(self):
        for key in MODULE.IDENTITY:
            with self.subTest(key=key):
                req = request()
                set_field(req, "t4r1", key, "string", "different")
                result = self.run_request(req)
                self.assertTrue(
                    any("number: unresolved" in e for e in result["errors"])
                )
                self.assertFalse(
                    any(f["message"].startswith("number:") for f in result["findings"])
                )

    def test_provider_failure_retains_deterministic_findings(self):
        def failed(*_args):
            raise ValueError("provider unavailable")

        result = self.run_request(decision=failed)
        self.assertEqual(len(result["findings"]), 3)
        self.assertEqual(sum("provider unavailable" in e for e in result["errors"]), 3)

    def test_reference_conflict_and_uncertain_scores_are_unresolved(self):
        for scores in [
            {"coherent": 0.01, "supported": 0.99, "contradiction": 0.01},
            {"coherent": 0.5, "supported": 0.99, "contradiction": 0.01},
            {"coherent": 0.99, "supported": 0.99, "contradiction": 0.99},
            {"coherent": 0.99, "supported": 0.5, "contradiction": 0.5},
        ]:
            with self.subTest(scores=scores):
                result = self.run_request(decision=lambda *_args, scores=scores: scores)
                self.assertEqual(len(result["findings"]), 3)
                self.assertEqual(len(result["errors"]), 6)

    def test_invalid_dates_numbers_and_missing_values_preserve_siblings(self):
        for name, kind, value in [
            ("t5r0", "string", "2027-02-30"),
            ("t5r0", "string", "01/15/2027"),
            ("t4r0", "string", "30"),
            ("t4r0", "decimal", "NaN"),
            ("t4r0", "null", None),
        ]:
            with self.subTest(value=value):
                req = request()
                set_field(req, name, "value", kind, value)
                result = self.run_request(req)
                self.assertEqual(len(result["findings"]), 3)
                self.assertEqual(len(result["errors"]), 5)

    def test_decimal_equality_and_changed_reference(self):
        req = request()
        set_field(req, "t4r0", "value", "decimal", "25.00")
        result = self.run_request(req)
        self.assertEqual(len(result["findings"]), 3)
        changed = copy.deepcopy(req)
        set_field(changed, "t4r1", "value", "decimal", "26")
        self.assertEqual(len(self.run_request(changed)["findings"]), 4)

    def test_context_limit_and_authority_fail_without_dispatch(self):
        for field in ("authority", "scope"):
            req = request()
            req["options"]["targets"][0][field] = " "
            result = self.run_request(req)
            self.assertTrue(any("supported: unresolved" in e for e in result["errors"]))
        req = request()
        set_field(req, "t0r0", "value", "string", "a" * 32769)
        result = self.run_request(req)
        self.assertTrue(any("exceeds 32768" in e for e in result["errors"]))

    def test_semantic_state_changes_with_either_side_and_scope(self):
        states = []

        def capture(self, state, questions):
            if "claim" in json.loads(state):
                states.append(state)
            return decide(self, state, questions)

        req = request()
        self.run_request(req, capture)
        first = states[0]
        set_field(req, "t0r0", "value", "string", "Changed claim")
        states.clear()
        self.run_request(req, capture)
        self.assertNotEqual(first, states[0])
        second = states[0]
        set_field(req, "t0r1", "value", "string", "Changed reference")
        states.clear()
        self.run_request(req, capture)
        self.assertNotEqual(second, states[0])
        third = states[0]
        req["options"]["targets"][0]["scope"] = "Future contract"
        states.clear()
        self.run_request(req, capture)
        self.assertNotEqual(third, states[0])
