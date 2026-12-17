"""List repeated path pairs in recent single-parent commits. Run at repo root."""

import json
import os
import subprocess
from collections import Counter
from itertools import combinations


def git(*args: str) -> bytes:
    return subprocess.check_output(  # noqa: S603 - arguments are fixed or Git object IDs
        ["git", *args],  # noqa: S607 - use Git on PATH
        timeout=30,
    )


def main() -> None:
    commits = git(
        "rev-list", "--max-count=100", "--min-parents=1", "--no-merges", "HEAD"
    )
    totals: Counter[str] = Counter()
    pairs: Counter[tuple[str, str]] = Counter()
    skipped = []
    revisions = commits.decode("ascii").splitlines()
    for revision in revisions:
        raw = git(
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--name-only",
            "--no-renames",
            "-z",
            revision,
        )
        paths = sorted({os.fsdecode(path) for path in raw.split(b"\0") if path})
        if len(paths) > 30:
            skipped.append(revision)
            continue
        totals.update(paths)
        pairs.update(combinations(paths, 2))

    repeated = [(pair, count) for pair, count in pairs.most_common() if count >= 2]
    report = {
        "included": len(revisions) - len(skipped),
        "skipped_bulk": skipped,
        "repeated_pairs": len(repeated),
        "top_pairs": [
            {
                "a": a,
                "b": b,
                "both": n,
                "a_only": totals[a] - n,
                "b_only": totals[b] - n,
            }
            for (a, b), n in repeated[:20]
        ],
    }
    print(json.dumps(report, indent=2))  # noqa: T201 - emit the report


if __name__ == "__main__":
    main()
