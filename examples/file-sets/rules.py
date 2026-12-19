"""Local rules that compare files. Each one collects facts, then compares them."""

import re
import sys
from collections import Counter, defaultdict
from collections.abc import Iterator
from pathlib import Path

# Workers run as a bare `python3`, so put the SDK on the path instead of
# installing a package.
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

FLAG = re.compile(r"""\bisEnabled\(\s*["']([^"']+)["']""")


def action_refs(data: object) -> Iterator[tuple[str, str]]:
    """Only jobs and their steps can call an action or reusable workflow."""
    if not isinstance(data, dict):
        raise ValueError("expected a workflow mapping")
    for name, job in data.get("jobs", {}).items():
        pointer = "/jobs/" + name.replace("~", "~0").replace("/", "~1")
        if "uses" in job:
            yield pointer + "/uses", job["uses"]
        for index, step in enumerate(job.get("steps", [])):
            if "uses" in step:
                yield f"{pointer}/steps/{index}/uses", step["uses"]


def collect_actions(workflow: Member, _options: dict) -> Iterator[Fact | Incomplete]:
    """Collect each action and version at the value of its uses field."""
    workflow.declare_dependencies({})
    for pointer, ref in action_refs(workflow.data):
        action, separator, version = ref.partition("@")
        if action.startswith(("./", "$/", "docker:")):
            continue
        if not separator:
            yield Incomplete(f"{ref!r} has no version")
            continue
        yield workflow.field_fact(pointer, [action, version])


def compare_actions(sets: CollectedSets, _options: dict) -> Iterator[SetFinding]:
    """Report each version that isn't the most common one for its action."""
    sets.declare_dependencies({})
    uses = defaultdict(list)
    for fact in sets["workflows"].facts:
        action, _ = fact.value
        uses[action].append(fact)
    for action, facts in uses.items():
        # Files come in path order, so the first path breaks a tie.
        common = Counter(fact.value[1] for fact in facts).most_common(1)[0][0]
        example = next(fact for fact in facts if fact.value[1] == common)
        for fact in facts:
            if fact.value[1] != common:
                yield fact.finding(
                    f"{action} is at {fact.value[1]} here and at {common} elsewhere",
                    related=[example],
                )


def collect_flags(member: Member, _options: dict) -> Iterator[Fact]:
    """Collect each flag that the code checks, or each flag in the registry."""
    member.declare_dependencies({})
    if member.set == "registry":
        registry = member.data
        if not isinstance(registry, dict):
            raise ValueError("expected a flag registry mapping")
        for name in registry:
            yield member.file_fact(name)
        return
    for match in FLAG.finditer(member.source):
        yield member.source_fact(*match.span(1), match[1])


def compare_flags(sets: CollectedSets, _options: dict) -> Iterator[SetFinding]:
    """Report each flag that the registry doesn't have."""
    sets.declare_dependencies({})
    known = {fact.value for fact in sets["registry"].facts}
    for fact in sets["usages"].facts:
        if fact.value not in known:
            # Another source file can't make this finding wrong, so it holds even when
            # the host couldn't read one of them.
            yield fact.finding(
                f"flag {fact.value!r} isn't in the registry",
                requires_complete=["registry"],
            )


if __name__ == "__main__":
    Worker(
        "project",
        "1.0.0",
        {
            "one-action-version": FileSetRule(collect_actions, compare_actions),
            "flag-has-entry": FileSetRule(collect_flags, compare_flags),
        },
    ).serve()
