"""Run the shared worker contract without importing the native binding."""

import copy
import io
import json
import unittest
from pathlib import Path
from unittest.mock import patch

from omnicaliber_worker import InputRule, Rule, Scalars, Worker

CORPUS = json.loads(
    (
        Path(__file__).parents[2] / "tests/fixtures/worker-sdk-conformance.json"
    ).read_text()
)


def make_request(case):
    request = copy.deepcopy({**CORPUS["requests"][case["base"]], **case["request"]})
    if "records" in case:
        projection = request["inputs"]["record"]
        for index in range(case["records"]):
            identity = str(index)
            projection["records"].append(
                {
                    "id": identity,
                    "pointer": f"/{index}",
                    "fields": {"amount": identity},
                    "errors": [],
                }
            )
            projection["fields"].append(
                {
                    "id": identity,
                    "selector": "$.amount",
                    "value": {"kind": "null"},
                    "location": {
                        "span": {"start": 0, "end": 1},
                        "pointer": f"/{index}",
                        "coarse": False,
                    },
                }
            )
    return request


def make_worker(spec):
    def inputs(_options):
        if "setup_error" in spec:
            raise RuntimeError(spec["setup_error"])
        return {
            name: Scalars(**value)
            for name, value in spec.get(
                "inputs", {"record": {"fields": {"amount": "$.amount"}}}
            ).items()
        }

    def check(invocation, _options):
        def items():
            for action in spec.get("actions", []):
                match action["kind"]:
                    case "raise":
                        raise RuntimeError(action["message"])
                    case "decimal":
                        invocation.field(action["input"], action["fact"]).decimal()
                    case "finding":
                        yield invocation.finding(
                            action["message"],
                            invocation.evidence(action["input"], action["fact"]),
                        )
                    case "outcome":
                        yield invocation.outcome(
                            action["input"], action["fact"], action["message"]
                        )
                    case _:
                        raise AssertionError(f"unknown action: {action}")

        match spec.get("delivery", "yield"):
            case "yield":
                return items()
            case "return":
                return list(items())
            case "collect":
                for item in items():
                    invocation.results.add(item)
                return None
            case _:
                raise AssertionError("unknown delivery")

    rule = InputRule(check) if spec.get("fixed") else Rule(inputs, check)
    return Worker("conformance", "1", {"check": rule})


class WorkerConformanceTests(unittest.TestCase):
    def test_shared_corpus(self):
        for case in CORPUS["cases"]:
            with self.subTest(case=case["name"]):
                worker = make_worker(case["rule"])
                request = make_request(case)
                if case.get("transport"):
                    stdout = io.StringIO()
                    with (
                        patch("sys.stdin", io.StringIO(json.dumps(request) + "\n")),
                        patch("sys.stdout", stdout),
                    ):
                        worker.serve()
                    response = json.loads(stdout.getvalue())
                    self.assertEqual(
                        set(response),
                        {"protocol", "request", "export", "id", "version", "error"},
                    )
                    self.assertEqual(response["protocol"], 2)
                    self.assertEqual(response["id"], "conformance")
                    self.assertEqual(response["version"], "1")
                    self.assertEqual(
                        response["error"], "RuntimeError: " + case["expected"]["error"]
                    )
                elif "error" in case["expected"]:
                    with self.assertRaises(ValueError) as caught:
                        worker.handle(request)
                    self.assertEqual(str(caught.exception), case["expected"]["error"])
                else:
                    self.assertEqual(worker.handle(request), case["expected"]["result"])
