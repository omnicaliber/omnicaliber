"""Report each TODO in a document's prose."""

import json
import sys

from omnicaliber_worker.prose import LocatedText

request = json.load(sys.stdin)
text = request["prose"]["text"]
located = LocatedText(text)
findings = []
start = text.find("TODO")
while start >= 0:
    span = located.span(start, start + len("TODO"))
    findings.append({"span": span, "message": "Resolve the TODO."})
    start = text.find("TODO", start + 1)

response = {
    "protocol": 1,
    "id": "project",
    "version": "1.0.0",
    "result": {"findings": findings},
}
print(json.dumps(response))
