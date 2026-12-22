"""Check the five newest GitHub pull requests with read-only requests."""

import json
import os
import re
import sys
from http.client import HTTPException, HTTPSConnection
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

from omnicaliber_worker import (
    Enumerated,
    Fetched,
    FetchedArtifact,
    Fetcher,
    ListedResource,
    Worker,
)

Record = dict[str, Any]

HOST = "https://github.com"
REPOSITORY = r"([a-zA-Z0-9_-]+/[a-zA-Z0-9_.-]+)"
FAILURES = (OSError, HTTPException, ValueError, KeyError, TypeError)


def api(endpoint: str) -> object:
    headers = {
        "User-Agent": "omnicaliber-pull-example",
        "Accept": "application/vnd.github+json",
    }
    if token := os.getenv("GITHUB_TOKEN"):
        headers["Authorization"] = "Bearer " + token
    connection = HTTPSConnection("api.github.com", timeout=10)
    try:
        connection.request("GET", "/" + endpoint, headers=headers)
        response = connection.getresponse()
        data = response.read(8_388_609)
        if response.status != 200 or len(data) > 8_388_608:
            raise ValueError("Cannot read GitHub response")
        return json.loads(data)
    finally:
        connection.close()


def target(url: str, suffix: str) -> re.Match[str]:
    match = re.fullmatch(re.escape(HOST) + "/" + REPOSITORY + suffix, url)
    if not match or match[1].split("/")[1] in {".", ".."}:
        raise ValueError("Invalid GitHub URL")
    return match


def identity(record: Record) -> str:
    if not isinstance(record, dict):
        raise ValueError("Missing pull request")
    node = record["node_id"]
    if not isinstance(node, str) or not node.strip():
        raise ValueError("Invalid pull request ID")
    return node


def needs_files(record: Record) -> bool:
    if type(record["draft"]) is not bool or record["state"] not in ("open", "closed"):
        raise ValueError("Missing review status")
    return not record["draft"] and (
        record["state"] == "open" or bool(record["merged_at"])
    )


def capture(record: Record, endpoint: str | None = None) -> Fetched:
    metadata: Record = {}
    errors = []
    artifacts: list[FetchedArtifact] = []
    if isinstance(record.get("title"), str):
        metadata["title"] = record["title"]
    else:
        errors.append("Missing title")
    if "body" in record and isinstance(record["body"], (str, type(None))):
        artifacts.append(
            {"name": "body", "format": "md", "content": record["body"] or ""}
        )
    else:
        errors.append("Missing body")
    if not needs_files(record):
        metadata["requires_verification"] = False
    else:
        try:
            if not endpoint:
                raise ValueError("Missing detail URL")
            files = api(f"{endpoint}/files?per_page=100")
            if not isinstance(files, list) or len(files) != record["changed_files"]:
                raise ValueError("Incomplete file list")
            paths = []
            for item in files:
                if not isinstance(item, dict):
                    raise ValueError("Invalid file")
                paths.append(item["filename"])
                if item.get("status") == "renamed" or "previous_filename" in item:
                    paths.append(item["previous_filename"])
            if not all(isinstance(name, str) and name for name in paths):
                raise ValueError("Invalid filename")
            metadata["files"] = paths
            metadata["requires_verification"] = any(
                name.endswith((".rs", ".py", ".ts", ".js", ".mjs")) for name in paths
            )
        except FAILURES:
            errors.append("Changed files unavailable or incomplete")
    artifacts.append(
        {"name": "metadata", "format": "json", "content": json.dumps(metadata)}
    )
    return {
        "id": identity(record),
        "scope": "Title, description and applicable changed paths, excluding comments",
        "artifacts": artifacts,
        "errors": errors,
    }


def discover(url: str) -> Enumerated:
    repo = target(url, "/pulls")[1]
    records = api(
        f"repos/{repo}/pulls?state=all&sort=created&direction=desc&per_page=5"
    )
    if not isinstance(records, list):
        raise ValueError("Missing pull request list")
    items: list[ListedResource] = []
    errors = []
    for position, record in enumerate(records, 1):
        try:
            node = identity(record)
            number = record["number"]
            if type(number) is not int or number < 1:
                raise ValueError("Invalid pull request number")
            item: ListedResource = {
                "id": node,
                "url": f"{HOST}/{repo}/pull/{number}",
                "revision": record["updated_at"],
            }
            if not needs_files(record):
                item["evidence"] = capture(record)
            items.append(item)
        except FAILURES:
            errors.append(f"Invalid pull request at position {position}")
    return {
        "scope": "Five newest pull requests by creation time, all states",
        "items": items,
        "errors": errors,
    }


def fetch(url: str) -> Fetched:
    match = target(url, "/pull/([1-9][0-9]*)")
    endpoint = f"repos/{match[1]}/pulls/{match[2]}"
    record = api(endpoint)
    if not isinstance(record, dict) or record["number"] != int(match[2]):
        raise ValueError("Unexpected pull request")
    return capture(record, endpoint)


if __name__ == "__main__":
    Worker("review", "1.0.0", {"pull": Fetcher(fetch, enumerate=discover)}).serve()
