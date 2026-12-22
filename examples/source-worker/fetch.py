"""Read one ticket from the example loopback server."""

import json
import sys
from http.client import HTTPConnection, HTTPException
from urllib.parse import urlsplit


def fetch(url: str) -> dict[str, object]:
    target = urlsplit(url)
    if (
        target.scheme != "http"
        or target.hostname != "127.0.0.1"
        or target.path != "/ticket.json"
    ):
        raise ValueError("Expected the local ticket server")
    connection = HTTPConnection("127.0.0.1", target.port, timeout=3)
    try:
        connection.request("GET", "/ticket.json")
        response = connection.getresponse()
        data = response.read(65537)
        if response.status != 200 or len(data) > 65536:
            raise ValueError("Cannot read ticket")
        ticket = json.loads(data)
    finally:
        connection.close()
    if not isinstance(ticket, dict) or not isinstance(ticket.get("id"), str):
        raise ValueError("Invalid ticket identity")
    fields = ("title", "kind", "body")
    missing = [key for key in fields if not isinstance(ticket.get(key), str)]
    metadata = {key: ticket[key] for key in ("title", "kind") if key not in missing}
    artifacts = [
        {"name": "metadata", "format": "json", "content": json.dumps(metadata)}
    ]
    if "body" not in missing:
        artifacts.append({"name": "body", "format": "md", "content": ticket["body"]})
    return {
        "id": ticket["id"],
        "scope": "Ticket kind, title and Markdown body, excluding comments",
        "artifacts": artifacts,
        "errors": [f"Missing or invalid ticket {key}" for key in missing],
    }


FETCH_ERRORS = (ValueError, KeyError, TypeError, OSError, HTTPException)
for line in sys.stdin.buffer:
    request = json.loads(line)
    reply = {
        "protocol": 2,
        "id": "sample",
        "version": "1.0.0",
        "export": "ticket",
        "request": request["request"],
    }
    try:
        if request["operation"] != "fetch" or request["export"] != "ticket":
            raise ValueError("Unknown operation")
        reply["result"] = fetch(request["url"])
    except FETCH_ERRORS:
        reply["error"] = "Could not read the example ticket"
    sys.stdout.write(json.dumps(reply) + "\n")
    sys.stdout.flush()
