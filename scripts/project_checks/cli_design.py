import json
import re
from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding


def design(doc: Document, options: dict) -> Iterator[DocumentFinding]:
    seen: dict[str, tuple] = {}
    offset = 0
    rows = doc.source.splitlines(keepends=True)
    doc.report_targets(len(rows))
    for line in rows:
        row = json.loads(line)
        start = offset
        offset += len(line)
        command = row["command"]
        name = row.get("name")
        if not name:
            if not row["about"]:
                yield doc.source_finding(start, offset - 1, f"Describe {command}.")
            continue
        label = f"{command} --{name}"
        help_text = row["help"] or ""
        if not help_text:
            yield doc.source_finding(start, offset - 1, f"Explain {label} in help.")
        unit = (
            re.search(r"\b(milliseconds?|seconds?|minutes?|bytes?)\b", help_text)
            if row["values"]
            else None
        )
        signature = (row["values"], unit[0].rstrip("s") if unit else None)
        if (
            label not in options.get("exceptions", [])
            and seen.setdefault(name, signature) != signature
        ):
            yield doc.source_finding(
                start,
                offset - 1,
                f"Align {label} with the shared value name and unit {seen[name]}.",
            )
        missing = [
            f"--{other}"
            for other in row["conflicts"]
            if f"--{other}" not in re.findall(r"--[a-z0-9-]+", help_text)
        ]
        if missing:
            yield doc.source_finding(
                start,
                offset - 1,
                f"Explain that {label} conflicts with {', '.join(missing)}.",
            )
