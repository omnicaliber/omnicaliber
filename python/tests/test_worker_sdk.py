"""Authoring API boundaries: states, evidence ownership, and protocol dispatch."""

import copy
import io
import json
import sys
import unittest
from datetime import date
from decimal import Decimal
from functools import partial
from pathlib import Path
from unittest.mock import patch

from omnicaliber_worker import (
    CAPABILITY,
    Facts,
    Fetched,
    Fetcher,
    Rule,
    Scalars,
    Worker,
)


class FetcherTests(unittest.TestCase):
    def test_fetch_only_export_isolates_failures_and_keeps_partial_evidence(self):
        calls = []
        result: Fetched = {
            "id": "A",
            "scope": "body",
            "artifacts": [],
            "errors": ["missing"],
        }

        def fetch(url):
            calls.append(url)
            if url.endswith("/private"):
                raise OSError("secret")
            return result

        worker = Worker("sample", "1", {"ticket": Fetcher(fetch)})
        request = {
            "protocol": 2,
            "request": 1,
            "export": "ticket",
            "options": {},
            "url": "https://example.org/private",
            "operation": "fetch",
        }
        for operation in ("enumerate", "check-inputs@1", "fetch"):
            (reply,) = worker.respond({**request, "operation": operation})
            self.assertNotIn("secret", reply["error"])
            self.assertNotIn("result", reply)
        url = "https://example.org/A"
        (reply,) = worker.respond({**request, "request": 2, "url": url})
        self.assertEqual(reply["request"], 2)
        self.assertEqual(reply["result"], result)
        self.assertEqual(calls, [request["url"], url])


class WorkerSdkTests(unittest.TestCase):
    def setUp(self):
        self.declared = {"record": Scalars({"amount": "$.amount"})}
        self.inputs: dict = {
            "record": {
                "capability": CAPABILITY,
                "source": {"role": "primary", "path": "input.json"},
                "identity": "a" * 64,
                "snapshot": {"digest": "b" * 64, "byte_length": 80},
                "complete": True,
                "fields": [
                    {
                        "id": "amount",
                        "selector": "$.amount",
                        "value": {"kind": "decimal", "value": "9007199254740993.01"},
                        "location": {"span": {"start": 10, "end": 30}},
                    }
                ],
            },
        }

    def test_serve_reports_setup_exceptions_as_protocol_errors(self):
        for operation in ("plan-inputs@1", "check-inputs@1"):
            for error in (
                AttributeError("missing setup attribute"),
                LookupError("missing setup value"),
                RuntimeError("setup failed"),
                RecursionError("recursive setup"),
                KeyError("x"),
            ):
                with self.subTest(operation=operation, error=type(error).__name__):

                    def inputs(_options, error=error):
                        raise error

                    worker = Worker("test", "1", {"check": Rule(inputs, lambda *_: [])})
                    request = {
                        "protocol": 2,
                        "request": 1,
                        "operation": operation,
                        "export": "check",
                        "options": {},
                    }
                    stdout = io.StringIO()
                    with (
                        patch("sys.stdin", io.StringIO(json.dumps(request) + "\n")),
                        patch("sys.stdout", stdout),
                    ):
                        worker.serve()
                    self.assertEqual(
                        json.loads(stdout.getvalue()),
                        {
                            "protocol": 2,
                            "request": 1,
                            "export": "check",
                            "id": "test",
                            "version": "1",
                            "error": f"{type(error).__name__}: {error}",
                        },
                    )
                    self.assertEqual(len(stdout.getvalue().splitlines()), 1)

    def test_serve_propagates_process_control_exceptions(self):
        for error_type in (KeyboardInterrupt, SystemExit):
            with self.subTest(error_type=error_type):

                def inputs(_options, error_type=error_type):
                    raise error_type()

                worker = Worker("test", "1", {"check": Rule(inputs, lambda *_: [])})
                request = {
                    "protocol": 2,
                    "request": 1,
                    "operation": "plan-inputs@1",
                    "export": "check",
                    "options": {},
                }
                stdout = io.StringIO()
                with (
                    patch("sys.stdin", io.StringIO(json.dumps(request) + "\n")),
                    patch("sys.stdout", stdout),
                    self.assertRaises(error_type),
                ):
                    worker.serve()
                self.assertEqual(stdout.getvalue(), "")

    def test_exact_decimals_and_invocation_owned_evidence(self):
        facts = Facts(self.inputs, self.declared)
        field = facts.field("record", "amount")
        self.assertEqual(field.decimal(), Decimal("9007199254740993.01"))
        finding = facts.finding("over budget", field)
        self.assertEqual(
            facts.encode(finding)["facts"],
            [
                {
                    "input": "record",
                    "identity": "a" * 64,
                    "fact": "amount",
                }
            ],
        )
        other = Facts(self.inputs, self.declared)
        with self.assertRaisesRegex(ValueError, "another invocation"):
            other.encode(finding)

    def test_missing_and_null_are_distinct_and_never_numeric_zero(self):
        for kind in ("missing", "null"):
            inputs = copy.deepcopy(self.inputs)
            cell = inputs["record"]["fields"][0]
            cell["value"] = {"kind": kind}
            if kind == "missing":
                cell.pop("location")
            facts = Facts(inputs, self.declared)
            field = facts.field("record", "amount")
            self.assertEqual(field.kind, kind)
            with self.assertRaises(ValueError):
                field.decimal()
            if kind == "missing":
                with self.assertRaisesRegex(ValueError, "cannot anchor"):
                    facts.encode(facts.finding("missing", field))
            else:
                self.assertEqual(
                    len(facts.encode(facts.finding("null", field))["facts"]), 1
                )

    def test_dates_match_rust_calendar_contract_and_preserve_evidence(self):
        sys.path.insert(
            0, str(Path(__file__).resolve().parents[2] / "examples/plugins")
        )
        try:
            from facts import strict_date
            from planning import date_value
        finally:
            sys.path.pop(0)
        valid = ["0001-01-01", "2000-02-29", "2024-02-29", "9999-12-31"]
        invalid = [
            "0000-01-01",
            "10000-01-01",
            "1900-02-29",
            "2023-02-29",
            "2024-04-31",
            "2024-00-01",
            "2024-13-01",
            "2024-01-00",
            "2024-1-01",
            "10-20",
            "2024-01-01T00:00:00Z",
            " 2024-01-01",
            "2024-01-01 ",
            "2024-01-01\n",
            "20240101",
            "2024-W01-1",
            "\uff12\uff10\uff12\uff14-01-01",
            "🦀2024",
            "",
        ]
        cases: list[tuple[str, str | bool | None]] = [
            ("string", value) for value in valid + invalid
        ]
        cases += [
            ("boolean", True),
            ("decimal", "20240101"),
            ("null", None),
            ("missing", None),
        ]
        for kind, value in cases:
            with self.subTest(kind=kind, value=value):
                inputs = copy.deepcopy(self.inputs)
                cell = inputs["record"]["fields"][0]
                cell["value"] = {"kind": kind, "value": value}
                if kind == "missing":
                    cell.pop("location")
                facts = Facts(inputs, self.declared)
                field = facts.field("record", "amount")
                conversions = [
                    field.date,
                    partial(strict_date, cell["value"], "record/amount"),
                    partial(date_value, inputs, "record", "amount"),
                ]
                for convert in conversions:
                    if isinstance(value, str) and value in valid:
                        self.assertEqual(convert(), date.fromisoformat(value))
                    else:
                        with self.assertRaisesRegex(ValueError, "record/amount"):
                            convert()
                self.assertEqual(field.value, value)
                if kind != "missing":
                    self.assertEqual(
                        facts.encode(facts.finding("date", field))["facts"],
                        [{"input": "record", "identity": "a" * 64, "fact": "amount"}],
                    )

    def test_incomplete_wrong_selectors_and_duplicate_fields_fail(self):
        for mutation in ("incomplete", "selector", "duplicate", "span", "identity"):
            inputs = copy.deepcopy(self.inputs)
            projection = inputs["record"]
            if mutation == "incomplete":
                projection["complete"] = False
            elif mutation == "selector":
                projection["fields"][0]["selector"] = "$.other"
            elif mutation == "duplicate":
                projection["fields"].append(projection["fields"][0])
            elif mutation == "span":
                projection["fields"][0]["location"]["span"]["end"] = 100
            else:
                projection["identity"] = "stale"
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                Facts(inputs, self.declared)

    def test_check_receives_options(self):
        calls = []

        def check(facts, options):
            calls.append(options)
            return [facts.finding("check", facts.field("record", "amount"))]

        worker = Worker("test", "1", {"check": Rule(lambda _: self.declared, check)})
        request = {
            "protocol": 2,
            "request": 1,
            "export": "check",
            "options": {"limit": 4},
            "operation": "check-inputs@1",
            "inputs": self.inputs,
        }
        result = worker.handle(request)
        self.assertEqual(calls, [{"limit": 4}])
        self.assertEqual(len(result["findings"]), 1)

    def test_snapshot_mismatch_and_unavailable_capability_fail(self):
        inputs = copy.deepcopy(self.inputs)
        inputs["other"] = copy.deepcopy(inputs["record"])
        inputs["other"]["snapshot"]["digest"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "different snapshots"):
            Facts(inputs, {**self.declared, "other": self.declared["record"]})
        worker = Worker(
            "test", "1", {"check": Rule(lambda _: self.declared, lambda *_: [])}
        )
        with self.assertRaisesRegex(ValueError, "requires structured"):
            worker.handle(
                {
                    "protocol": 2,
                    "request": 1,
                    "export": "check",
                    "options": {},
                    "operation": "plan-inputs@1",
                    "capabilities": [],
                    "sources": {"primary": {"capabilities": []}},
                }
            )

    def test_distinct_sources_allow_distinct_snapshots_but_reject_wrong_roles(self):
        inputs = copy.deepcopy(self.inputs)
        inputs["catalog"] = copy.deepcopy(inputs["record"])
        inputs["catalog"]["source"] = {"role": "catalog", "path": "catalog.json"}
        inputs["catalog"]["snapshot"]["digest"] = "c" * 64
        inputs["catalog"]["identity"] = "d" * 64
        declared = {
            **self.declared,
            "catalog": Scalars({"amount": "$.amount"}, source="catalog"),
        }
        facts = Facts(inputs, declared)
        finding = facts.finding(
            "compare", facts.field("record", "amount"), facts.field("catalog", "amount")
        )
        self.assertEqual(len(facts.encode(finding)["facts"]), 2)
        inputs["catalog"]["source"]["role"] = "primary"
        with self.assertRaisesRegex(ValueError, "different source role"):
            Facts(inputs, declared)

    def test_invalid_sibling_evidence_keeps_valid_findings_and_reports_errors(self):
        other = Facts(self.inputs, self.declared)

        def check(facts, _options):
            return [
                facts.finding("valid", facts.field("record", "amount")),
                facts.finding("stale", other.field("record", "amount")),
                facts.finding("no evidence"),
            ]

        worker = Worker("test", "1", {"check": Rule(lambda _: self.declared, check)})
        result = worker.handle(
            {
                "protocol": 2,
                "request": 1,
                "export": "check",
                "options": {},
                "operation": "check-inputs@1",
                "inputs": self.inputs,
                "plan": "d" * 64,
            }
        )
        self.assertEqual([item["message"] for item in result["findings"]], ["valid"])
        self.assertEqual(
            result["errors"],
            [
                "evidence belongs to another invocation",
                "a finding needs original evidence",
            ],
        )

    def run_check(self, check):
        worker = Worker("test", "1", {"check": Rule(lambda _: self.declared, check)})
        return worker.handle(
            {
                "protocol": 2,
                "request": 1,
                "export": "check",
                "options": {},
                "operation": "check-inputs@1",
                "inputs": self.inputs,
            }
        )

    def test_independent_targets_keep_findings_before_and_after_failures(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            for target in ("first", "invalid", "last"):
                with facts.results.independent(target, catch=(ValueError,)):
                    if target == "invalid":
                        raise ValueError("bad operand")
                    facts.results.add(facts.finding(target, field))

        result = self.run_check(check)
        self.assertEqual([f["message"] for f in result["findings"]], ["first", "last"])
        self.assertEqual(result["errors"], ["invalid: bad operand"])

    def test_failed_target_keeps_prior_findings_and_skips_dependent_work(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            with facts.results.independent("target", catch=(ValueError,)):
                facts.results.add(facts.finding("established", field))
                field.text()
                facts.results.add(facts.finding("dependent", field))
            facts.results.add(facts.finding("independent", field))

        result = self.run_check(check)
        self.assertEqual(
            [f["message"] for f in result["findings"]], ["established", "independent"]
        )
        self.assertIn("target: record/amount: expected string", result["errors"][0])

    def test_shared_prerequisite_failure_stops_all_dependent_targets(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            field.text()
            for target in ("first", "last"):
                with facts.results.independent(target, catch=(ValueError,)):
                    facts.results.add(facts.finding(target, field))

        result = self.run_check(check)
        self.assertEqual(result["findings"], [])
        self.assertEqual(len(result["errors"]), 1)
        self.assertIn("expected string", result["errors"][0])

    def test_unhandled_target_error_stops_siblings_and_keeps_collected_findings(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            facts.results.add(facts.finding("established", field))
            with facts.results.independent("target", catch=(ArithmeticError,)):
                field.text()
            facts.results.add(facts.finding("unvisited", field))

        result = self.run_check(check)
        self.assertEqual([f["message"] for f in result["findings"]], ["established"])
        self.assertTrue(result["errors"][0].startswith("target: record/amount:"))

    def test_unexpected_exceptions_stop_rule_but_preserve_findings(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            facts.results.add(facts.finding("established", field))
            with facts.results.independent("target", catch=(ValueError,)):
                raise RuntimeError("programming error")
            facts.results.add(facts.finding("unvisited", field))

        result = self.run_check(check)
        self.assertEqual([f["message"] for f in result["findings"]], ["established"])
        self.assertEqual(result["errors"], ["target: programming error"])

    def test_independent_boundary_propagates_undeclared_exceptions(self):
        facts = Facts(self.inputs, self.declared)
        with (
            self.assertRaisesRegex(RuntimeError, "programming error"),
            facts.results.independent("target", catch=(ValueError,)),
        ):
            raise RuntimeError("programming error")

    def test_collector_validates_all_evidence_and_preserves_valid_siblings(self):
        other = Facts(self.inputs, self.declared)

        def check(facts, _options):
            field = facts.field("record", "amount")
            with facts.results.independent("target", catch=(ValueError,)):
                facts.results.add(facts.finding("first", field))
                facts.results.add(
                    facts.finding("stale", other.field("record", "amount"))
                )
                facts.results.add(facts.finding("no evidence"))
                facts.results.add(facts.finding("last", field))

        result = self.run_check(check)
        self.assertEqual([f["message"] for f in result["findings"]], ["first", "last"])
        self.assertEqual(
            result["errors"],
            [
                "target: evidence belongs to another invocation",
                "target: a finding needs original evidence",
            ],
        )

    def test_generator_failure_keeps_collected_and_yielded_findings(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            facts.results.add(facts.finding("collected", field))
            yield facts.finding("yielded", field)
            raise ValueError("unfinished")

        result = self.run_check(check)
        self.assertEqual(
            [f["message"] for f in result["findings"]], ["collected", "yielded"]
        )
        self.assertEqual(result["errors"], ["unfinished"])

    def test_nested_target_labels_restore_after_each_boundary(self):
        def check(facts, _options):
            with facts.results.independent("market", catch=(ValueError,)):
                with facts.results.independent("fee", catch=(ValueError,)):
                    raise ValueError("invalid fee")
                facts.results.add(facts.finding("missing market evidence"))
            facts.results.add(facts.finding("missing rule evidence"))

        result = self.run_check(check)
        self.assertEqual(
            result["errors"],
            [
                "market/fee: invalid fee",
                "market: a finding needs original evidence",
                "a finding needs original evidence",
            ],
        )

    def test_outer_handler_preserves_innermost_failed_target(self):
        def check(facts, _options):
            field = facts.field("record", "amount")
            with facts.results.independent("market", catch=(ValueError,)):
                with facts.results.independent("fee", catch=(ArithmeticError,)):
                    field.text()
                facts.results.add(facts.finding("dependent", field))
            facts.results.add(facts.finding("independent", field))

        result = self.run_check(check)
        self.assertEqual([f["message"] for f in result["findings"]], ["independent"])
        self.assertTrue(result["errors"][0].startswith("market/fee: record/amount:"))


class InvocationTests(unittest.TestCase):
    def invocation(self):
        from omnicaliber_worker import Invocation

        return Invocation(
            {
                "text": {
                    "outcomes": [],
                    "capability": "omnicaliber/mapped-prose@1",
                    "identity": "a" * 64,
                    "snapshot": {"digest": "b" * 64, "byte_length": 10},
                    "complete": True,
                    "segments": [{"id": "segment-0", "text": "hi"}],
                }
            }
        )

    def test_mixed_results_reject_foreign_evidence_and_outcomes(self):
        current, other = self.invocation(), self.invocation()
        result = current.result(
            [
                current.finding("valid", current.evidence("text", "segment-0")),
                current.finding("foreign", other.evidence("text", "segment-0")),
                current.outcome("text", "segment-0", "uncertain"),
                other.outcome("text", "segment-0", "foreign"),
            ]
        )
        self.assertEqual([f["message"] for f in result["findings"]], ["valid"])
        self.assertEqual([o["reason"] for o in result["outcomes"]], ["uncertain"])
        self.assertEqual(len(result["errors"]), 2)
        with self.assertRaises(KeyError):
            current.evidence("text", "unknown")
        with self.assertRaises(ValueError):
            current.outcome("text", "unknown", "uncertain")

    def test_collected_outcomes_survive_failure_and_reject_foreign_owners(self):
        current, other = self.invocation(), self.invocation()

        def check():
            current.results.add(current.outcome("text", "segment-0", "uncertain"))
            current.results.add(other.outcome("text", "segment-0", "foreign"))
            current.results.add(
                current.finding("valid", current.evidence("text", "segment-0"))
            )
            raise RuntimeError("failed later")
            yield

        result = current.result(check())
        self.assertEqual([o["reason"] for o in result["outcomes"]], ["uncertain"])
        self.assertEqual([f["message"] for f in result["findings"]], ["valid"])
        self.assertEqual(
            result["errors"], ["outcome belongs to another invocation", "failed later"]
        )

    def test_exception_after_finding_preserves_evidence_and_identity(self):
        def check(invocation, error_type):
            yield invocation.finding("valid", invocation.evidence("text", "segment-0"))
            raise error_type("failed later")

        for error_type in (ValueError, RuntimeError, OSError, IndexError):
            with self.subTest(error_type=error_type):
                invocation = self.invocation()
                invocation.inputs["text"]["identity"] = "changed"
                result = invocation.result(check(invocation, error_type))
                self.assertEqual(len(result["findings"]), 1)
                self.assertEqual(result["errors"], ["failed later"])
                self.assertEqual(result["inputs"]["text"]["identity"], "a" * 64)
        invocation = self.invocation()
        with self.assertRaises(KeyboardInterrupt):
            invocation.result(check(invocation, KeyboardInterrupt))

    def test_fixed_input_rules_share_collector_and_failure_attribution(self):
        from omnicaliber_worker import InputRule

        def check(invocation, _options):
            evidence = invocation.evidence("text", "segment-0")
            invocation.results.add(invocation.finding("established", evidence))
            with invocation.results.independent("segment-0", catch=(ValueError,)):
                raise RuntimeError("failed later")
            invocation.results.add(invocation.finding("unvisited", evidence))

        worker = Worker("test", "1", {"check": InputRule(check)})
        result = worker.handle(
            {
                "protocol": 2,
                "request": 1,
                "export": "check",
                "options": {},
                "operation": "check-inputs@1",
                "inputs": self.invocation().inputs,
            }
        )
        self.assertEqual([f["message"] for f in result["findings"]], ["established"])
        self.assertEqual(result["errors"], ["segment-0: failed later"])

    def test_decision_reply_validation(self):
        from omnicaliber_worker import Decisions

        replies = [
            None,
            {},
            {"id": "wrong"},
            {"id": "1", "error": "budget exhausted"},
            {"id": "1"},
            {"id": "1", "result": None},
            {"id": "1", "result": {"answers": {}}},
        ]
        replies.extend(
            {"id": "1", "result": {"answers": {"q": value}}}
            for value in [
                None,
                "yes",
                True,
                -0.1,
                1.1,
                float("nan"),
                float("inf"),
                10**1000,
            ]
        )
        for reply in replies:
            with self.subTest(reply=reply), self.assertRaises(ValueError):
                Decisions(lambda _, reply=reply: reply).decide(
                    "evidence", {"q": "valid?"}
                )
        messages = []

        def exchange(message):
            messages.append(message)
            return {"id": message["id"], "result": {"answers": {"q": 0.9}}}

        decisions = Decisions(exchange)
        for _ in range(2):
            self.assertEqual(decisions.decide("evidence", {"q": "valid?"}), {"q": 0.9})
        self.assertEqual([m["id"] for m in messages], ["1", "2"])
