"""Business examples preserve independent targets and stop on shared failures."""

import copy
import importlib.util
import json
import unittest
from pathlib import Path

from omnicaliber_worker import CAPABILITY

EXAMPLES = Path(__file__).resolve().parents[2] / "examples/plugins"
SPEC = importlib.util.spec_from_file_location("code_first", EXAMPLES / "code_first.py")
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("missing business worker example")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
WORKER = MODULE.WORKER

CASES = [
    (
        "deployment",
        "release.json",
        "environments",
        "production_eu",
        "tested-build",
        "tested_build",
    ),
    (
        "deployment",
        "release.json",
        "environments",
        "production_eu",
        "deployment-approval",
        "approval_expires",
    ),
    ("commerce", "marketplace.json", "markets", "eu", "margin-floor", "fee_rate"),
    ("commerce", "marketplace.json", "markets", "eu", "fee-ceiling", "fee_rate"),
    (
        "supplier",
        "suppliers.json",
        "suppliers",
        "south",
        "supplier-insurance",
        "coverage",
    ),
    (
        "supplier",
        "suppliers.json",
        "suppliers",
        "south",
        "supplier-audit",
        "audit_passed",
    ),
]


def request(rule, options, source):
    inputs = {}
    for name, projection in WORKER.rules[rule].inputs(options).items():
        fields = []
        for alias, selector in projection.fields.items():
            value = source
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
            "source": {"role": "primary", "path": "input.json"},
            "identity": "a" * 64,
            "snapshot": {"digest": "b" * 64, "byte_length": 1},
            "complete": True,
            "fields": fields,
        }
    return {
        "protocol": 2,
        "request": 1,
        "operation": "check-inputs@1",
        "export": rule,
        "options": options,
        "inputs": inputs,
    }


class BusinessWorkerTests(unittest.TestCase):
    def test_all_six_checks_preserve_siblings_around_invalid_target(self):
        for case, file, group, failing, rule, invalid_field in CASES:
            with self.subTest(rule=rule):
                source = json.loads((EXAMPLES / file).read_text())
                policy = json.loads(
                    (EXAMPLES / f"code-first-{case}-policy.json").read_text()
                )
                options = policy["rules"][f"code-first/{rule}"]["options"]
                targets = ["first", "invalid", "last"]
                original = source[group][failing]
                source[group] = {target: copy.deepcopy(original) for target in targets}
                source[group]["invalid"][invalid_field] = None
                options[group] = (
                    targets
                    if isinstance(options[group], list)
                    else dict.fromkeys(targets, options[group][failing])
                )
                result = WORKER.handle(request(rule, options, source))
                self.assertEqual(
                    [f["message"].split(":")[0] for f in result["findings"]],
                    ["first", "last"],
                )
                self.assertEqual(len(result["errors"]), 1)
                self.assertTrue(result["errors"][0].startswith("invalid:"))

    def test_shared_release_and_delivery_fail_before_target_evaluation(self):
        for case, file, _group, _failing, rule, _invalid_field in CASES:
            if case == "commerce":
                continue
            with self.subTest(rule=rule):
                source = json.loads((EXAMPLES / file).read_text())
                policy = json.loads(
                    (EXAMPLES / f"code-first-{case}-policy.json").read_text()
                )
                options = policy["rules"][f"code-first/{rule}"]["options"]
                if case == "supplier":
                    source["order"]["delivery_on"] = None
                else:
                    source["release"][
                        "build" if rule == "tested-build" else "deploy_on"
                    ] = None
                result = WORKER.handle(request(rule, options, source))
                self.assertEqual(result["findings"], [])
                self.assertEqual(len(result["errors"]), 1)
