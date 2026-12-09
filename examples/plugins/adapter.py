"""Expose the value after 'text: ' on each line of a .notes file as prose."""

import json
import sys

request = json.load(sys.stdin)
if request["protocol"] != 1 or request["operation"] != "adapt":
    raise ValueError("expected protocol-1 adapt request")
fragments = []
offset = 0
for line in request["source"].splitlines(keepends=True):
    raw = line.encode("utf-8")
    if line.startswith("text: "):
        text = line[6:].rstrip("\r\n")
        if text:
            fragments.extend(
                [
                    None,
                    {
                        "text": text,
                        "span": {
                            "start": offset + 6,
                            "end": offset + 6 + len(text.encode("utf-8")),
                        },
                    },
                ]
            )
    offset += len(raw)
print(  # noqa: T201 - stdout carries the worker response.
    json.dumps(
        {
            "protocol": 1,
            "id": "notes",
            "version": "1.0.0",
            "result": {"snapshot": request["snapshot"], "fragments": fragments},
        }
    )
)
