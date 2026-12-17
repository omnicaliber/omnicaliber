"""Check the warehouse label in guide.md#bin-digits."""

import json
import re
import sys
from collections.abc import Iterator


def findings(text: str) -> Iterator[dict[str, object]]:
    for match in re.finditer(r"\bBIN-([0-9]{3})-([0-9])\b", text):
        digit = sum(map(int, match[1])) % 10
        if digit != int(match[2]):
            start = len(text[: match.start()].encode())
            yield {
                "location": {
                    "kind": "prose",
                    "span": {"start": start, "end": start + len(match[0])},
                },
                "message": f"Expected digit {digit}. See guide.md#bin-digits.",
            }


for line in sys.stdin:
    request = json.loads(line)
    for check in request["checks"]:
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": check["export"],
            "id": "warehouse",
            "version": "1.0.0",
            "result": {"findings": list(findings(request["prose"]["text"]))},
        }
        sys.stdout.write(json.dumps(response) + "\n")
        sys.stdout.flush()
