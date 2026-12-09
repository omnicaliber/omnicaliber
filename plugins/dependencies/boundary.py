"""Reject reachable forbidden modules using validated dependency facts."""

import sys
from collections import deque
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))
from omnicaliber_worker import Finding, InputRule, Invocation, Worker


def check(invocation: Invocation, options: dict) -> Iterable[Finding]:
    graph = invocation.inputs["dependencies"]
    nodes = {node["id"]: node for node in graph["nodes"]}
    adjacency: dict[str, list[dict]] = {}
    for edge in graph["edges"]:
        if edge["kind"] == "runtime":
            adjacency.setdefault(edge["source"], []).append(edge)
    roots = options["roots"]
    if not roots:
        raise ValueError("at least one dependency root is required")
    for root in roots:
        starts = [name for name in nodes if name == root or name.startswith(root + ".")]
        if not starts:
            raise ValueError(f"dependency root is absent: {root}")
        queue = deque((name, []) for name in starts)
        seen: set[str] = set()
        while queue:
            current, path = queue.popleft()
            if current in seen:
                continue
            seen.add(current)
            if path and any(
                current == banned or current.startswith((banned + ".", banned + "/"))
                for banned in options["forbidden"]
            ):
                chain = " -> ".join(
                    [path[0]["source"], *(edge["target"] for edge in path)]
                )
                yield invocation.finding(
                    f"standalone SDK depends on forbidden module: {chain}",
                    *(
                        invocation.evidence("dependencies", edge["evidence"])
                        for edge in path
                    ),
                )
            for edge in adjacency.get(current, []):
                queue.append((edge["target"], [*path, edge]))


if __name__ == "__main__":
    Worker("dependency-boundary", "1.0.0", {"standalone": InputRule(check)}).serve()
