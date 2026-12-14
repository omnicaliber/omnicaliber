"""Domain checks over facts selected from deployment and marketplace records."""

import json
import sys
from datetime import date
from decimal import Decimal
from fractions import Fraction

from facts import checked_facts, strict_date

CAPABILITY = "omnicaliber/structured-fields@1"


def requests(export: str, options: dict) -> list[dict]:
    """Derive a bounded set of dependencies without inspecting source contents."""
    if export == "release-readiness":
        projections = {
            "release": {"build": "$.release.build", "deploy_on": "$.release.deploy_on"}
        }
        for environment in options["environments"]:
            prefix = f"$.environments.{environment}"
            projections[environment] = {
                "tested_build": f"{prefix}.tested_build",
                "approved": f"{prefix}.approved",
                "approval_expires": f"{prefix}.approval_expires",
            }
    elif export == "marketplace-margin":
        projections = {}
        for market in options["markets"]:
            prefix = f"$.markets.{market}"
            projections[market] = {
                field: f"{prefix}.{field}"
                for field in ("price", "unit_cost", "fulfillment", "fee_rate")
            }
    else:
        raise ValueError("unknown export")
    return [
        {"name": name, "capability": CAPABILITY, "fields": fields}
        for name, fields in projections.items()
    ]


def value(inputs: dict, name: str, field: str, kind: str) -> str | bool:
    fields = {item["id"]: item for item in inputs[name]["fields"]}
    cell = fields[field]["value"]
    if cell["kind"] != kind:
        raise ValueError(f"{name}/{field}: expected {kind}, got {cell['kind']}")
    return cell["value"]


def finding(inputs: dict, message: str, *references: tuple[str, str]) -> dict:
    return {
        "message": message,
        "facts": [
            {"input": name, "identity": inputs[name]["identity"], "fact": field}
            for name, field in references
        ],
    }


def date_value(inputs: dict, name: str, field: str) -> date:
    fields = {item["id"]: item for item in inputs[name]["fields"]}
    return strict_date(fields[field]["value"], f"{name}/{field}")


def release_readiness(inputs: dict, options: dict) -> list[dict]:
    build = value(inputs, "release", "build", "string")
    deploy_on = date_value(inputs, "release", "deploy_on")
    findings = []
    for environment in options["environments"]:
        tested = value(inputs, environment, "tested_build", "string")
        approved = value(inputs, environment, "approved", "boolean")
        expires = date_value(inputs, environment, "approval_expires")
        if tested != build:
            findings.append(
                finding(
                    inputs,
                    f"{environment}: tested build {tested} "
                    f"differs from release {build}.",
                    (environment, "tested_build"),
                    ("release", "build"),
                )
            )
        if not approved or expires < deploy_on:
            findings.append(
                finding(
                    inputs,
                    f"{environment}: deployment requires "
                    f"approval valid on {deploy_on}.",
                    (environment, "approved"),
                    (environment, "approval_expires"),
                    ("release", "deploy_on"),
                )
            )
    return findings


def marketplace_margin(inputs: dict, options: dict) -> list[dict]:
    findings = []
    for market, minimum in options["markets"].items():
        price, cost, fulfillment, fee = (
            Fraction(Decimal(str(value(inputs, market, field, "decimal"))))
            for field in ("price", "unit_cost", "fulfillment", "fee_rate")
        )
        if price <= 0 or cost < 0 or fulfillment < 0 or not 0 <= fee <= 1:
            raise ValueError(f"{market}: invalid price, cost, or fee rate")
        # Compare money directly to avoid rounding a margin ratio at the threshold.
        contribution = price * (1 - fee) - cost - fulfillment
        floor = Fraction(Decimal(minimum))
        if contribution < price * floor:
            findings.append(
                finding(
                    inputs,
                    f"{market}: contribution {contribution} falls below "
                    f"the {floor * 100}% margin floor on price {price}.",
                    *(
                        (market, field)
                        for field in ("price", "unit_cost", "fulfillment", "fee_rate")
                    ),
                )
            )
    return findings


def handle(request: dict) -> dict:
    export, options = request["export"], request["options"]
    required = requests(export, options)
    if request["operation"] == "plan-inputs@1":
        available = {
            item["capability"] for item in request["capabilities"] if item["supported"]
        }
        if CAPABILITY not in available:
            raise ValueError("this check needs structured scalar fields")
        return {"request_identity": request["request_identity"], "requests": required}
    if request["operation"] != "check-inputs@1":
        raise ValueError("unsupported operation")
    inputs = request["inputs"]
    if set(inputs) != {item["name"] for item in required}:
        raise ValueError("incomplete input set")
    for item in required:
        capability, _, fields = checked_facts(inputs[item["name"]])
        if (
            capability != CAPABILITY
            or {field["id"]: field["selector"] for field in fields} != item["fields"]
        ):
            raise ValueError("unexpected projection")
    findings = (
        release_readiness(inputs, options)
        if export == "release-readiness"
        else marketplace_margin(inputs, options)
    )
    return {
        "plan": request["plan"],
        "inputs": {
            name: {key: facts[key] for key in ("identity", "capability", "snapshot")}
            for name, facts in inputs.items()
        },
        "findings": findings,
    }


if __name__ == "__main__":
    for line in sys.stdin:
        request = json.loads(line)
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": request["export"],
            "id": "planning",
            "version": "1.0.0",
        }
        try:
            response["result"] = handle(request)
        except (KeyError, TypeError, ValueError, ArithmeticError) as error:
            response["error"] = str(error)
        print(json.dumps(response), flush=True)  # noqa: T201 - worker protocol.
