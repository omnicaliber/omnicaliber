"""Publish route occurrences and check server registrations."""

import re
import sys
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

from omnicaliber_worker import (
    CollectedSets,
    Fact,
    FileSetRule,
    Incomplete,
    Member,
    SetFinding,
    Worker,
)


def collect_route(member: Member, options: dict) -> Iterator[Fact | Incomplete]:
    member.declare_dependencies({})
    prefix = {"typescript": "// ", "python": "# "}.get(member.set, "")
    marker = prefix + options.get("marker", "route") + " "
    method = r"([A-Za-z]+)" if prefix else r"([A-Z]+)"
    lines = re.finditer(r"([^\r\n]*)(?:\r\n?|\n|$)", member.source)
    for number, raw in enumerate(lines, 1):
        line = raw[1]
        if line.startswith(marker):
            match = re.fullmatch(
                re.escape(marker) + r" *" + method + r" +(/[^\s\x00-\x1f\x7f-\x9f]*)",
                line,
            )
            if match:
                yield member.source_fact(
                    raw.start() + match.start(1),
                    raw.end(1),
                    {"method": match[1].upper(), "path": match[2]},
                )
            else:
                yield Incomplete(f"Malformed route at line {number}")


def duplicates(sets: CollectedSets, _options: dict) -> Iterator[SetFinding]:
    sets.declare_dependencies({})
    first = {}
    for fact in sets["server"].facts:
        method, path = fact.value["method"], fact.value["path"]
        original = first.setdefault((method, path), fact)
        if original is not fact:
            yield fact.finding(
                f"Duplicate registration of {method} {path}",
                related=[original],
                requires_complete=[],
            )


def document_routes(sets: CollectedSets, _options: dict) -> Iterator[SetFinding]:
    sets.declare_dependencies({})
    documented = {
        (fact.value["method"], fact.value["path"]) for fact in sets["markdown"].facts
    }
    for role in ("typescript", "python"):
        for fact in sets[role].facts:
            method, path = fact.value["method"], fact.value["path"]
            if (method, path) not in documented:
                yield fact.finding(
                    f"Document {method} {path}",
                    requires_complete=["markdown"],
                )


if __name__ == "__main__":
    Worker(
        "inventory",
        "1.0.0",
        {
            "operations": FileSetRule(collect=collect_route),
            "document-routes": FileSetRule(compare=document_routes),
            "duplicate-route": FileSetRule(compare=duplicates),
        },
    ).serve()
