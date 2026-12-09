"""Emit a transient JSONL inventory for collection checks over ADR filenames."""

import argparse
import json
import re
import sys
from pathlib import Path


def inventory(directory: Path) -> list[dict[str, str | int]]:
    """Include numbered Markdown files on disk, including untracked ADRs."""
    records: list[dict[str, str | int]] = []
    for path in sorted(directory.iterdir()):
        match = re.fullmatch(r"([0-9]+)-.+\.md", path.name)
        if path.is_file() and match:
            records.append({"path": path.as_posix(), "number": int(match[1])})
    if not records:
        msg = f"no numbered ADR files found in {directory}"
        raise ValueError(msg)
    return records


def main() -> int:
    """Write the complete inventory only after directory traversal succeeds."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "directory", type=Path, nargs="?", default=Path("docs/decisions")
    )
    args = parser.parse_args()
    try:
        records = inventory(args.directory)
    except (OSError, ValueError) as error:
        sys.stderr.write(f"ADR inventory: {error}\n")
        return 2
    for record in records:
        sys.stdout.write(json.dumps(record, ensure_ascii=False) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
