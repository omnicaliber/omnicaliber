"""Structural checks over host facts without opening or parsing artifacts."""

import json
import re
import sys
from datetime import date
from decimal import Decimal


def checked_facts(facts: dict) -> tuple[str, dict, list[dict]]:
    """Reject unavailable or incomplete facts before evaluating any predicate."""
    capability = facts["capability"]
    if capability not in (
        "omnicaliber/headings@1",
        "omnicaliber/structured-fields@1",
    ):
        raise ValueError("unsupported fact capability/version")
    if facts.get("complete") is not True:
        raise ValueError("incomplete extraction")
    if not re.fullmatch(r"[0-9a-f]{64}", facts["identity"]):
        raise ValueError("invalid fact-set identity")
    snapshot = facts["snapshot"]
    if (
        not re.fullmatch(r"[0-9a-f]{64}", snapshot["digest"])
        or type(snapshot["byte_length"]) is not int
        or snapshot["byte_length"] < 0
    ):
        raise ValueError("invalid snapshot")
    items = facts["headings" if capability == "omnicaliber/headings@1" else "fields"]
    if not isinstance(items, list):
        raise ValueError("expected a fact sequence")
    ids = set()
    for item in items:
        identity = item["id"]
        if not isinstance(identity, str) or not identity or identity in ids:
            raise ValueError("invalid or duplicate fact identity")
        ids.add(identity)
        location = (
            item if capability == "omnicaliber/headings@1" else item.get("location")
        )
        if location is not None:
            start, end = location["span"]["start"], location["span"]["end"]
            if (
                type(start) is not int
                or type(end) is not int
                or not 0 <= start <= end <= snapshot["byte_length"]
                or (capability == "omnicaliber/headings@1" and start == end)
            ):
                raise ValueError("invalid fact location")
        if capability == "omnicaliber/headings@1":
            if (
                not isinstance(item["text"], str)
                or type(item["top_level"]) is not bool
                or type(item["level"]) is not int
                or not 1 <= item["level"] <= 4294967295
                or not isinstance(item["scope"], str)
                or not item["scope"]
            ):
                raise ValueError("invalid heading text, nesting, rank or scope")
        elif item["value"]["kind"] != "missing" and location is None:
            raise ValueError("present field requires original evidence")
    return capability, snapshot, items


def required_sections(headings: list[dict]) -> list[dict]:
    if not headings:
        raise ValueError("empty outline has no heading to cite")
    present = {h["text"] for h in headings if h["top_level"] and h["level"] == 2}
    return [
        {
            "facts": [headings[0]["id"]],
            "message": f"Missing required H2 section “{name}”.",
        }
        for name in ("Behavior", "Out of scope")
        if name not in present
    ]


def heading_increment(headings: list[dict]) -> list[dict]:
    previous = {}
    findings = []
    for current in headings:
        prior = previous.get(current["scope"])
        if prior is not None and current["level"] - prior["level"] > 1:
            findings.append(
                {
                    "facts": [current["id"], prior["id"]],
                    "message": (
                        f"Heading level increases from {prior['level']} to "
                        f"{current['level']}; increase by at most one."
                    ),
                }
            )
        previous[current["scope"]] = current
    return findings


def strict_date(cell: dict, label: str) -> date:
    """Keep raw-protocol examples independent of the authoring SDK."""
    text = cell.get("value")
    error = f"{label}: expected a valid YYYY-MM-DD date in years 0001..9999"
    if (
        cell["kind"] != "string"
        or not isinstance(text, str)
        or not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", text)
    ):
        raise ValueError(error)
    try:
        return date.fromisoformat(text)
    except ValueError as exc:
        raise ValueError(error) from exc


def date_interval(fields: list[dict], options: dict) -> list[dict]:
    selected = {field["id"]: field for field in fields}
    dates = []
    for identity in ("lower", "upper"):
        value = selected[identity]["value"]
        dates.append(strict_date(value, f"document/{identity}"))
    lower, upper = dates
    if lower > upper or (lower == upper and not options.get("allow_equal", True)):
        comparison = (
            "less than or equal to" if options.get("allow_equal", True) else "less than"
        )
        return [
            {
                "facts": ["lower", "upper"],
                "message": (
                    f"{selected['lower']['selector']} must be {comparison} "
                    f"{selected['upper']['selector']}"
                ),
            }
        ]
    return []


def check(request: dict) -> dict:
    if request.get("operation") != "check-inputs@1":
        raise ValueError("expected check-inputs@1 request")
    if request["export"] == "sale-price":
        return sale_price(request)
    inputs = request["inputs"]
    if set(inputs) != {"document"}:
        raise ValueError("expected document input")
    facts = inputs["document"]
    capability, _, items = checked_facts(facts)
    export = request["export"]
    if export == "heading-increment" and capability == "omnicaliber/headings@1":
        findings = heading_increment(items)
    elif export == "required-sections" and capability == "omnicaliber/headings@1":
        findings = required_sections(items)
    elif export == "date-interval" and capability == "omnicaliber/structured-fields@1":
        findings = date_interval(items, request["options"])
    else:
        raise ValueError("export requires a different capability")
    for finding in findings:
        finding["facts"] = [
            {"input": "document", "identity": facts["identity"], "fact": fact}
            for fact in finding["facts"]
        ]
    return {
        "inputs": {
            "document": {
                key: facts[key] for key in ("identity", "capability", "snapshot")
            }
        },
        "findings": findings,
    }


def sale_price(request: dict) -> dict:
    """Reject a sale price that offers no discount on the regular price."""
    if request["export"] != "sale-price":
        raise ValueError("expected sale-price request")
    inputs = request["inputs"]
    if set(inputs) != {"regular", "sale"}:
        raise ValueError("expected regular and sale price inputs")
    prices = []
    for name in ("regular", "sale"):
        facts = inputs[name]
        if facts["capability"] != "omnicaliber/structured-fields@1":
            raise ValueError("unsupported input capability")
        _, _, fields = checked_facts(facts)
        if len(fields) != 1 or fields[0]["id"] != "value":
            raise ValueError("expected one price field")
        value = fields[0]["value"]
        if value["kind"] != "decimal":
            raise ValueError(f"{name}: expected a numeric price")
        price = Decimal(value["value"])
        if not price.is_finite() or price < 0:
            raise ValueError(f"{name}: expected a finite nonnegative price")
        prices.append(price)
    findings = []
    if prices[1] >= prices[0]:
        findings.append(
            {
                "message": "Sale price must be lower than the regular price.",
                "facts": [
                    {
                        "input": name,
                        "identity": inputs[name]["identity"],
                        "fact": "value",
                    }
                    for name in ("sale", "regular")
                ],
            }
        )
    return {
        "inputs": {
            name: {key: facts[key] for key in ("identity", "capability", "snapshot")}
            for name, facts in inputs.items()
        },
        "findings": findings,
    }


if __name__ == "__main__":
    # The host sends one request on each line, and closes the pipe when it's done.
    for line in sys.stdin:
        request = json.loads(line)
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": request["export"],
            "id": "facts",
            "version": "1.0.0",
        }
        try:
            response["result"] = check(request)
        except (KeyError, TypeError, ValueError) as error:
            response["error"] = str(error)
        print(json.dumps(response), flush=True)  # noqa: T201 - worker protocol.
