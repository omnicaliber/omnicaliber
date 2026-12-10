"""Require each marked documentation code block to match its tested example file.

Mark a block with `<!-- example: examples/docs/... -->` on the line before its
fence. Tests run the example files and compare their output with the output
files; this check keeps the copies in the docs identical, so a reader sees code
and output that CI checked. Pass `--write` to copy each file into its block.
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs-site/src/content/docs"
EXAMPLES = "examples/docs/"
MARKER = re.compile(r"^<!-- example: (\S+) -->$")
FENCE = re.compile(r"^(\s*)(`{3,}|~{3,})")


def closes(line: str, fence: str) -> bool:
    """A closing fence repeats the opening character at least as many times."""
    stripped = line.strip()
    return len(stripped) >= len(fence) and set(stripped) == {fence[0]}


def check(path: Path, *, write: bool) -> tuple[int, list[str]]:
    """Return the marker count and failures; with `write`, update the blocks."""
    original = path.read_text(encoding="utf-8")
    lines = original.splitlines(keepends=True)
    relative = path.relative_to(ROOT)
    failures = []
    count = 0
    index = 0
    open_fence = None
    while index < len(lines):
        line = lines[index]
        index += 1
        if open_fence is not None:
            if closes(line, open_fence):
                open_fence = None
            continue
        if fence := FENCE.match(line):
            open_fence = fence[2]
            continue
        marker = MARKER.match(line.strip())
        if marker is None:
            continue
        count += 1
        location = f"{relative}:{index}"
        example = marker[1]
        while index < len(lines) and not lines[index].strip():
            index += 1
        opening = FENCE.match(lines[index]) if index < len(lines) else None
        if opening is None:
            failures.append(f"{location}: no code block follows the marker")
            continue
        indent, fence = opening.groups()
        start = index + 1
        end = start
        while end < len(lines) and not closes(lines[end], fence):
            end += 1
        if end == len(lines):
            failures.append(f"{location}: the code block is not closed")
            break
        index = end + 1
        source = ROOT / example
        if not example.startswith(EXAMPLES) or ".." in Path(example).parts:
            failures.append(f"{location}: {example} is not in {EXAMPLES}")
            continue
        if not source.is_file():
            failures.append(f"{location}: {example} does not exist")
            continue
        content = source.read_text(encoding="utf-8")
        if any(closes(line, fence) for line in content.splitlines()):
            failures.append(
                f"{location}: {example} contains {fence}; use a longer fence"
            )
            continue
        expected = [
            f"{indent}{line}" if line.strip() else "\n"
            for line in content.splitlines(keepends=True)
        ]
        if lines[start:end] != expected:
            if write:
                lines[start:end] = expected
                index = start + len(expected) + 1
            else:
                failures.append(f"{location}: the block differs from {example}")
    if write and "".join(lines) != original:
        path.write_text("".join(lines), encoding="utf-8")
    return count, failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--write", action="store_true", help="copy each example file into its block"
    )
    arguments = parser.parse_args()
    total = 0
    failures = []
    for path in sorted(DOCS.rglob("*.md")):
        count, found = check(path, write=arguments.write)
        total += count
        failures += found
    for failure in failures:
        print(failure, file=sys.stderr)  # noqa: T201 - command-line diagnostics.
    if total == 0:
        print("no example markers found", file=sys.stderr)  # noqa: T201
        return 1
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
