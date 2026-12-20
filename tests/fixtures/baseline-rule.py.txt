"""A local prose rule. The host maps its findings and fixes to the source."""

import sys
from collections.abc import Iterator
from pathlib import Path

# Workers run as a bare `python3`, so put the SDK on the path instead of
# installing a package.
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

from omnicaliber_worker import (
    Document,
    DocumentFinding,
    DocumentRule,
    Edit,
    Fix,
    Worker,
)


def avoid(document: Document, options: dict) -> Iterator[DocumentFinding]:
    """Report each use of a phrase, with a replacement if one is configured."""
    phrase = options["phrase"]
    if not phrase:
        raise ValueError("phrase must not be empty")
    replacement = options.get("replacement")
    start = document.prose.find(phrase)
    while start >= 0:
        end = start + len(phrase)
        # Swapping one fixed phrase for another preserves meaning, so it's a safe
        # fix (ADR 0019).
        fix = (
            Fix("safe", (Edit(start, end, replacement),))
            if replacement is not None
            else None
        )
        yield document.prose_finding(start, end, "Avoid this phrase", fix)
        start = document.prose.find(phrase, end)


if __name__ == "__main__":
    Worker("phrases", "1.0.0", {"avoid": DocumentRule(avoid)}).serve()
