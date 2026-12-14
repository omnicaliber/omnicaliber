"""Serialize the completed whole-run contract without recomputing policy."""

import json
import sys

# The host sends one request on each line, and closes the pipe when it's done.
for message in sys.stdin:
    request = json.loads(message)
    response = {
        "protocol": 2,
        "request": request["request"],
        "export": request["export"],
        "id": "reports",
        "version": "1.0.0",
        "result": {"text": json.dumps(request["report"], indent=2) + "\n"},
    }
    print(json.dumps(response), flush=True)  # noqa: T201 - worker protocol.
