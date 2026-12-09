"""A local async prose rule; offsets on the wire are UTF-8 bytes."""

import asyncio
import json
import sys
from dataclasses import asdict
from enum import Enum
from pathlib import Path

# The worker-protocol binding is generated in-repo (ADR 0009). Workers run as a
# bare `python3`, so put it on the path instead of installing a package.
sys.path.insert(
    0,
    str(Path(__file__).resolve().parents[2] / "schemas" / "worker-protocol" / "python"),
)

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

import worker_protocol as wire
from omnicaliber_worker.prose import LocatedText


async def check(request: dict) -> wire.Checked:
    """Await all work before returning the response."""
    await asyncio.sleep(0.01)
    text = request["prose"]["text"]
    located = LocatedText(text)
    phrase = request["options"]["phrase"]
    if not phrase:
        raise ValueError("phrase must not be empty")
    # A configured replacement makes each finding carry a safe fix: swapping one
    # fixed phrase for another preserves meaning (ADR 0019).
    replacement = request["options"].get("replacement")
    findings = []
    offset = 0
    while (start := text.find(phrase, offset)) >= 0:
        offset = start + len(phrase)
        span = wire.Span(**located.span(start, offset))
        fix = (
            wire.Fix(
                safety=wire.FixSafety.safe,
                edits=[wire.Edit(span=span, replacement=replacement)],
            )
            if replacement is not None
            else None
        )
        findings.append(wire.Finding(span=span, message="Avoid this phrase", fix=fix))
    return wire.Checked(findings=findings)


if __name__ == "__main__":
    request = json.load(sys.stdin)
    if request["protocol"] != 1 or request["operation"] != "check":
        raise ValueError("expected protocol-1 check request")
    response = wire.CheckResponse(
        protocol=1,
        id="phrases",
        version="1.0.0",
        result=asyncio.run(check(request)),
    )
    # The fix-safety field is an Enum; emit its wire string value.
    print(  # noqa: T201 - stdout carries the response.
        json.dumps(
            asdict(response),
            default=lambda value: value.value if isinstance(value, Enum) else value,
        )
    )
