"""Score the recorded full and delegated reviews, including referrals."""

import math
from collections import Counter
from dataclasses import dataclass
from statistics import median
from typing import Any


@dataclass
class Result:
    counts: Counter[str]
    cost: float
    seconds: float
    differences: list[str]


def verdict(value: object) -> str:
    if value is False:
        return "-"
    if value is None:
        return "?"
    if isinstance(value, str) and value.strip():
        return "+"
    raise ValueError(value)


def campaign(data: dict[str, Any], name: str, mode: str) -> Result:
    study = data["campaigns"][name]
    counts: Counter[str] = Counter()
    differences: list[str] = []
    costs: list[float] = []
    elapsed: list[float] = []
    for trial in range(2):
        for edit in study["edits"]:
            (row,) = (
                r
                for r in data["rows"]
                if (r["campaign"], r["trial"], r["edit"]) == (name, trial, edit["id"])
            )
            result = row["full" if mode == "full" else "delegated"]
            if (
                result.get("error")
                or result.get("failures")
                or set(result["answers"]) != set(study["pages"])
            ):
                raise ValueError("Incomplete campaign review")
            if mode != "full":
                if len(result["calls"]) != len(study["pages"]) or result["hits"] != 0:
                    raise ValueError("Expected a fresh Jev call per page")
                costs.extend(c["cost"] for c in result["calls"])
            fallback = result.get("fallback", {}) if mode == "delegated" else {}
            if mode == "delegated":
                deferred = {
                    page
                    for page, answers in result["answers"].items()
                    if answers["offer"] is None
                }
                if set(fallback) != deferred:
                    raise ValueError("Fallback answers must match deferred pages")
            if mode != "cli":
                expected = (
                    1 + int("search" in result)
                    if mode == "full"
                    else int(bool(fallback))
                )
                if len(result["gpt"]) != expected:
                    raise ValueError("GPT usage does not match the review calls")
                costs.extend(c["cost"] for c in result["gpt"])
            elapsed.append(result["seconds" if mode == "cli" else "elapsed"])
            labels = study["labels"][edit["id"]]
            for page in study["pages"]:
                answers = result["answers"][page]
                keys = {"offer", "section", "term"}
                if mode != "full" and answers["offer"] is None:
                    (outcome,) = result["outcomes"][page]
                    if (outcome["rule"], outcome["status"], answers["error"]) != (
                        "campaign/offer",
                        "inconclusive",
                        "incomplete",
                    ):
                        raise ValueError(
                            "Only explicit offer abstentions can be delegated"
                        )
                    keys.add("error")
                if set(answers) != keys:
                    raise ValueError("Unexpected or missing obligation")
                for rule in ("offer", "section", "term"):
                    value = answers[rule]
                    if rule == "offer" and value is None and page in fallback:
                        value = fallback[page]
                    pair = ("+" if page in labels[rule] else "-") + verdict(value)
                    counts[pair] += 1
                    if pair not in ("++", "--"):
                        differences.append(
                            f"  {trial} {edit['id']} {page} {rule} {pair}"
                        )
    if any(not math.isfinite(cost) or cost < 0 for cost in costs):
        raise ValueError("Invalid provider charge")
    return Result(counts, sum(costs), median(elapsed), differences)
