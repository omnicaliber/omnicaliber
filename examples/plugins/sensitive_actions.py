"""Check SENSITIVE_ACTIONS against a small, ordered Python catalog."""

from collections import defaultdict
from collections.abc import Iterator

from omnicaliber_worker import (
    Declaration,
    Finding,
    InputRule,
    Invocation,
    LiteralPart,
    Outcome,
    Worker,
)

EXPECTED = (("refund", "Return money."), ("waive", "Remove a fee."))


def check(invocation: Invocation, _options: dict) -> Iterator[Finding | Outcome]:
    view = invocation.declarations("document")
    names: dict[str, list[Declaration]] = defaultdict(list)
    children: dict[str, list[LiteralPart]] = defaultdict(list)
    for declaration in view.declarations:
        names[declaration.name].append(declaration)
        for part in declaration.parts:
            if part.parent is not None:
                children[part.parent].append(part)

    def constant(name: str) -> Declaration | None:
        matches = names[name]
        if len(matches) == 1 and matches[0].kind == "constant":
            return matches[0]
        return None

    actions = constant("SENSITIVE_ACTIONS")
    if not actions or not actions.parts or actions.parts[0].kind != "array":
        raise ValueError("Expected one SENSITIVE_ACTIONS array constant")
    root = actions.parts[0]
    elements = children[root.id]
    positions_known = view.complete
    for index, element in enumerate(elements):
        obj = element
        if element.reference:
            named = constant(element.reference)
            if named and named.parts:
                obj = named.parts[0]
        if element.kind == "spread":
            positions_known = False
            yield invocation.outcome("document", element.id, "Unknown array spread")
            continue
        extra = positions_known and index >= len(EXPECTED)
        if extra:
            yield invocation.finding("Extra action", element.evidence)
        if obj.kind != "object":
            yield invocation.outcome("document", element.id, "Unknown action")
            continue
        fields: dict[str, LiteralPart] = {}
        for field in children[obj.id]:
            if field.key is None:
                # A dynamic property may overwrite any preceding field.
                fields.clear()
            else:
                fields[field.key] = field
        unknown = []
        for column, key in enumerate(("label", "description")):
            field = fields.get(key)
            value = field.value if field else None
            if field and field.reference:
                binding = constant(field.reference)
                value = binding.value if binding else None
            if not value or value.kind != "string":
                unknown.append(key)
                continue
            # A spread can shift every later position.
            if not extra and (
                value.value not in {row[column] for row in EXPECTED}
                or (positions_known and value.value != EXPECTED[index][column])
            ):
                yield invocation.finding(f"Unexpected action {key}", element.evidence)
        if unknown:
            yield invocation.outcome(
                "document", element.id, "Unknown " + ", ".join(unknown)
            )
    if positions_known and len(elements) < len(EXPECTED):
        yield invocation.finding("Missing action", root.evidence)


if __name__ == "__main__":
    Worker("sensitive-actions", "1.0.0", {"check": InputRule(check)}).serve()
