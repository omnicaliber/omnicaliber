"""Find TODO markers in the comment facts supplied by OmniCaliber."""

import re
import sys
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
from omnicaliber_worker import Finding, InputRule, Invocation, Worker

MARKER = re.compile(r"\bTODO\b", re.IGNORECASE)


def check(invocation: Invocation, _options: dict) -> Iterator[Finding]:
    for comment in invocation.comments("comments").comments:
        if MARKER.search(comment.text):
            yield invocation.finding("Resolve this TODO.", comment.evidence)


if __name__ == "__main__":
    Worker("markers", "1.0.0", {"todo": InputRule(check)}).serve()
