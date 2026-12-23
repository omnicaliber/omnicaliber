"""Run with PYTHONPATH=python python examples/docs/adr-sections/replacements.py."""

import re

from omnicaliber_worker import CollectedSets, FileSetRule, Incomplete, Member
from omnicaliber_worker.file_sets import validate_replacements


def collect(member: Member, _options: dict):
    """This project's index gives each record one line."""
    for line in re.finditer(r"[^\n]+", member.source):
        row = re.fullmatch(r"(ADR-\d+) (?:current|replaced by (ADR-\d+))", line[0])
        if row is None:
            yield Incomplete(f"Unreadable index row {line[0]!r}")
            continue
        start, end = row.span(2 if row[2] else 1)
        yield member.source_fact(
            line.start() + start, line.start() + end, [row[1], row[2]]
        )


def compare(sets: CollectedSets, _options: dict):
    yield from validate_replacements(sets["index"])


rule = FileSetRule(collect, compare)


if __name__ == "__main__":
    member = Member(
        {
            "set": "index",
            "path": "index.md",
            "source": "ADR-1 replaced by ADR-2\nADR-2 current\nADR-3 replaced by ADR-4",
        }
    )
    result = rule.collected(member, {})
    if result["errors"]:
        raise ValueError(result["errors"])
    facts = result["facts"]
    index = {
        "complete": True,
        "files": [{"path": member.path, "facts": [fact["value"] for fact in facts]}],
    }
    report = rule.compared(CollectedSets({"index": index}), {})
    if report["errors"]:
        raise ValueError(report["errors"])
    (finding,) = report["findings"]
    print(finding["message"], facts[finding["primary"]["index"]]["location"])
