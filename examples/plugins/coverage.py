"""Count distinct approved reviewers using bounded graph facts."""

from collections.abc import Iterable

from omnicaliber_worker import Finding, InputRule, Invocation, Outcome, Worker


def check(invocation: Invocation, options: dict) -> Iterable[Finding | Outcome]:
    graph = invocation.relationships("coverage")
    minimum = options.get("minimum_reviewers", 2)
    nodes = {node.id: node for node in graph.nodes}
    for requirement in graph.nodes:
        if requirement.role != "requirement":
            continue
        reviewers = set()
        support = [requirement.evidence]
        for edge in graph.edges:
            if edge.target == requirement.id:
                verification = nodes[edge.source]
                attributes = verification.attributes
                if attributes["approved"] and attributes["reviewer"]:
                    reviewers.add(attributes["reviewer"])
                    support.extend([edge.evidence, verification.evidence])
        if len(reviewers) >= minimum:
            continue
        reason = f"{requirement.id}: needs {minimum} distinct approved reviewers"
        if requirement.absence_complete:
            yield invocation.finding(reason, *support)
        else:
            yield invocation.outcome("coverage", requirement.id, reason)


if __name__ == "__main__":
    Worker("coverage", "1.0.0", {"reviewers": InputRule(check)}).serve()
