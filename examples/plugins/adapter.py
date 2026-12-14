"""Expose the value after 'text: ' on each line of a .notes file as prose."""

import json
import sys


def fragments(source: str) -> list[dict | None]:
    """Locate each value; `None` separates the values into blocks."""
    located: list[dict | None] = []
    offset = 0
    for line in source.splitlines(keepends=True):
        raw = line.encode("utf-8")
        if line.startswith("text: "):
            text = line[6:].rstrip("\r\n")
            if text:
                start = offset + 6
                end = start + len(text.encode("utf-8"))
                located += [None, {"text": text, "span": {"start": start, "end": end}}]
        offset += len(raw)
    return located


# The host sends one request on each line, and closes the pipe when it's done.
for message in sys.stdin:
    request = json.loads(message)
    response = {
        "protocol": 2,
        "request": request["request"],
        "export": request["export"],
        "id": "notes",
        "version": "1.0.0",
        "result": {
            "snapshot": request["snapshot"],
            "fragments": fragments(request["source"]),
        },
    }
    print(json.dumps(response), flush=True)  # noqa: T201 - worker protocol.
