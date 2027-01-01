from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding
from project_checks import pages


def navigation(doc: Document, _options: dict) -> Iterator[DocumentFinding]:
    path = pages.route(doc)
    sidebar = pages.rendered("/").navigation
    if not sidebar:
        raise ValueError("Missing Main navigation")
    if path != "/" and path not in sidebar:
        yield doc.source_finding(0, 3, f"Add {path} to the Starlight sidebar.")
    doc.report_targets(1)
