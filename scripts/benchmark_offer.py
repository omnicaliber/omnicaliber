"""One offer judgment per Markdown page through OmniCaliber's decision service."""

import sys
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))

from omnicaliber_worker import Finding, InputRule, Invocation, Outcome, Worker


def check(invocation: Invocation, options: dict) -> Iterable[Finding | Outcome]:
    page = invocation.prose("page")
    if not page.complete or not page.segments:
        raise ValueError("Need complete page evidence")
    text = "\n".join(segment.text for segment in page.segments)
    score = invocation.decide(text, {"offer": options["question"]})["offer"]
    if score >= options["positive_threshold"]:
        yield invocation.finding(
            f"Withdrawn offer (score {score})",
            *(segment.evidence for segment in page.segments),
        )
    elif score > options["negative_threshold"]:
        yield invocation.outcome(
            "page", page.segments[0].id, f"Uncertain offer (score {score})"
        )


if __name__ == "__main__":
    Worker("campaign", "1.0.0", {"offer": InputRule(check)}).serve()
