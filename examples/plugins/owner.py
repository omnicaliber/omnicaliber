"""Report a retired key and an empty value in a YAML or JSON file."""

import sys
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

from omnicaliber_worker import Document, DocumentFinding, DocumentRule, Worker


def check(document: Document, _options: dict) -> Iterator[DocumentFinding]:
    data = document.data
    if data == {}:
        yield document.file_finding("Give the team a name in this empty mapping.")
    if isinstance(data, dict) and "owner" in data:
        yield document.key_finding("/owner", "Rename owner to team.")
        if data["owner"] == "":
            yield document.field_finding("/owner", "Give the team name.")


if __name__ == "__main__":
    Worker("python-owner", "1.0.0", {"check": DocumentRule(check)}).serve()
