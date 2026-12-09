"""Serialize the completed whole-run contract without recomputing policy."""

import json
import sys

request = json.load(sys.stdin)
if request["protocol"] != 1 or request["operation"] != "report":
    raise ValueError("expected protocol-1 report request")
print(  # noqa: T201 - stdout carries the worker response.
    json.dumps(
        {
            "protocol": 1,
            "id": "reports",
            "version": "1.0.0",
            "result": {"text": json.dumps(request["report"], indent=2) + "\n"},
        }
    )
)
