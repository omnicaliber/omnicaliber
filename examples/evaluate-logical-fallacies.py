"""Run the synthetic fallacy corpus through the compiled Rust example."""

import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def main() -> int:
    """Report false positives, missed detector labels, and execution failures."""
    root = Path(__file__).resolve().parent.parent
    binary = root / "target/debug/examples/logical-fallacies"
    cases = root / "examples/logical-fallacies-cases.jsonl"
    false_positives = missed = errors = total = 0
    with tempfile.TemporaryDirectory() as directory:
        for line in cases.read_text().splitlines():
            case = json.loads(line)
            total += 1
            path = Path(directory) / "argument.md"
            path.write_text(case["text"])
            result = subprocess.run(  # noqa: S603 - fixed local binary, no shell
                [str(binary), str(path), "--scores"],
                capture_output=True,
                text=True,
                check=False,
            )
            failed = result.returncode not in (0, 1)
            if failed:
                errors += 1
                sys.stdout.write(f"ERROR {case['name']}: {result.stderr.strip()}\n")
            found = set(re.findall(r"Review document for (\w+)", result.stdout))
            expected = set(case["expected"])
            false_positives += len(found - expected)
            completed = (
                set(re.findall(r"^(\w+): score=", result.stderr, re.MULTILINE))
                if failed
                else expected
            )
            missed += len((expected & completed) - found)
            if failed:
                unknown = expected - completed - found
                sys.stdout.write(f"Unevaluated expected labels: {sorted(unknown)}\n")
            sys.stdout.write(
                f"{case['name']}: expected={sorted(expected)}, found={sorted(found)}\n"
            )
            sys.stdout.write(result.stderr)
    sys.stdout.write(
        f"cases={total}, false_positives={false_positives}, "
        f"missed={missed}, errors={errors}\n"
    )
    return int(bool(false_positives or missed or errors))


if __name__ == "__main__":
    raise SystemExit(main())
