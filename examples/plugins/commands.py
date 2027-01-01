"""Check JSON-quoted commands embedded in a runbook."""

import hashlib
import json
import re
import sys
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

from omnicaliber_worker import Document, DocumentFinding, DocumentRule, Worker

FLAG = "--force"
REVISION = "json-command-v1"
# The host accepts 1,024 callbacks per answer. Reserve a read and write per row.
CACHE_ROWS = 1024 // 2
# Consume a surrogate pair together so it takes one Python character index.
CHARACTER = re.compile(r'\\u[dD][89abAB]..\\u[dD][c-fC-F]..|\\u....|\\.|[^"\\]')


def locate(literal: str, command: str, index: int) -> tuple[int, int]:
    """Map the decoded match to its complete spelling inside the quotes."""
    if type(index) is not int or index < 0 or not command.startswith(FLAG, index):
        raise ValueError("Invalid command match")
    boundaries = [1]
    for token in CHARACTER.finditer(literal, 1, len(literal) - 1):
        if token.start() != boundaries[-1]:
            raise ValueError("Missing command mapping")
        boundaries.append(token.end())
    if len(boundaries) != len(command) + 1 or json.loads(literal) != command:
        raise ValueError("Stale command mapping")
    return boundaries[index], boundaries[index + len(FLAG)]


def first_match(
    document: Document, command: str, digest: str, errors: list[str]
) -> int:
    """Cache only a positive analysis offset. Rebuild the map on every hit."""
    reply = document.cache("get", digest, REVISION, ttl_seconds=300)
    if reply["status"] == "hit":
        value = reply["value"]
        if value.isascii() and value.isdecimal() and len(value) <= 16:
            index = int(value)
            if command.startswith(FLAG, index) and FLAG not in command[:index]:
                return index
        errors.append("Invalid cached command match")
        return command.find(FLAG)
    if reply["status"] not in {"miss", "expired", "disabled"}:
        errors.append("Command cache lookup failed")
        return command.find(FLAG)
    index = command.find(FLAG)
    if index >= 0 and reply["status"] != "disabled":
        write = document.cache(
            "put", digest, REVISION, ttl_seconds=300, value=str(index)
        )
        if write["status"] != "stored":
            errors.append("Command cache write failed")
    return index


def check(document: Document, _options: dict) -> Iterator[DocumentFinding]:
    errors: list[str] = []
    count = 0
    for row in re.finditer(r"(?:^|[\r\n])run:([^\r\n]*)", document.source):
        count += 1
        raw = row[1].lstrip(" \t")
        start = row.end() - len(raw)
        literal = raw.rstrip(" \t")
        try:
            if not literal.startswith('"'):
                raise ValueError("Expected a JSON string")
            command = json.loads(literal)
            digest = hashlib.sha256(command.encode()).hexdigest()
            index = (
                first_match(document, command, digest, errors)
                if count <= CACHE_ROWS
                else command.find(FLAG)
            )
            if index == -1:
                continue
            left, right = locate(literal, command, index)
            yield document.source_finding(
                start + left,
                start + right,
                f"Remove --force ({REVISION}, decoded SHA-256 {digest}, "
                f"character {index}).",
            )
        except ValueError as error:
            errors.append(f"Command {count}: {error}")
    if not count:
        yield document.file_finding("Add a run command.")
    if errors:
        raise ValueError(". ".join(errors))
    document.report_targets(count)
    document.declare_dependencies({})


if __name__ == "__main__":
    Worker("commands", "1.0.0", {"check": DocumentRule(check)}).serve()
