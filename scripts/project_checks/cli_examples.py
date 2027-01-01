import json
import re
import shlex
from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding
from project_checks.fences import fences
from project_checks.paths import DATA


def literal_args(text: str) -> list[str]:
    quote = ""
    escaped = False
    for index, char in enumerate(text):
        if escaped:
            escaped = False
        elif char == "\\" and quote != "'":
            escaped = True
        elif quote and char == quote:
            quote = ""
        elif not quote and char in "'\"":
            quote = char
        elif not quote and char == "#" and index and text[index - 1].isspace():
            text = text[:index]
            break
        elif (quote != "'" and char in "$`") or (not quote and char in ";&|<>"):
            return []
    try:
        return shlex.split(text)
    except ValueError:
        return []


def commands(source: str, help_text: bool = False) -> Iterator[tuple[int, list[str]]]:
    blocks = [(0, source)] if help_text else fences(source, {"sh", "bash", "shell"})
    for start, block in blocks:
        offset = start
        for line in block.splitlines(keepends=True):
            if line.strip().startswith(("omnicaliber ", "$ omnicaliber ")):
                first = source.index("omnicaliber", offset)
                raw = re.match(r"(?:[^\n]*\\\n)*[^\n]*", source[first:])
                if raw is None:
                    raise ValueError("Missing command")
                text = raw[0].replace("\\\n", " ")
                text = re.sub(
                    r"\s+>\s+[\w./-]+(?:\s+\|\|\s+\w+=\$\?)?$|\s+&&$", "", text
                )
                yield first, literal_args(text)
            offset = source.find("\n", offset) + 1


def examples(doc: Document, _options: dict) -> Iterator[DocumentFinding]:
    parsed = json.loads((DATA / "parsed.json").read_text())
    count = 0
    for start, args in commands(doc.source, doc.file == DATA / "help.txt"):
        if not args:
            continue
        count += 1
        error = parsed[json.dumps(args)]
        if error:
            yield doc.source_finding(start, start + 11, error.strip())
    doc.report_targets(count)
