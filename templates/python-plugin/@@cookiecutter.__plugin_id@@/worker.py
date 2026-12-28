import re
from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding, DocumentRule, Worker


def no_todo(document: Document, _options: dict) -> Iterator[DocumentFinding]:
    for match in re.finditer("TODO", document.prose):
        yield document.prose_finding(match.start(), match.end(), "Resolve the TODO.")


Worker(
    "@@cookiecutter.__plugin_id@@", "1.0.0", {"no-todo": DocumentRule(no_todo)}
).serve()
