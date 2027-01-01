import json
import re
from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding
from project_checks.paths import DATA


def reference(doc: Document, _options: dict) -> Iterator[DocumentFinding]:
    flags = set(re.findall(r"--[a-z][a-z0-9-]*", doc.source))
    rows = (DATA / "commands.txt").read_text().splitlines()
    names = {f"--{row['name']}" for row in map(json.loads, rows) if "name" in row}
    if not names:
        raise ValueError("Empty CLI option inventory")
    doc.report_targets(len(names))
    for flag in sorted(names - flags):
        yield doc.source_finding(0, 3, f"Document {flag} in the command reference.")
