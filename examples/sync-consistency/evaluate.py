"""Compare live omnicaliber/sync-consistency judgments with labeled cases."""

import argparse
import json
import subprocess
from pathlib import Path

ROOT = Path("examples/sync-consistency")


def outcome(artifact: dict) -> str:
    """Classify one case: an undecided judgment or other error is incomplete."""
    if artifact["failures"]:
        return "incomplete"
    checks = {finding.get("finding_code") for finding in artifact["findings"]}
    return "finding" if "inconsistent" in checks else "clean"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=ROOT / "policy.json")
    args = parser.parse_args()
    labels = json.loads((ROOT / "labels.json").read_text())
    output = Path("target/sync-consistency-calibration.json")
    accounting = Path("target/sync-consistency-calibration-accounting.json")
    output.parent.mkdir(exist_ok=True)
    command = [
        "cargo",
        "run",
        "--locked",
        "--quiet",
        "-p",
        "omnicaliber-cli",
        "--bin",
        "omnicaliber",
        "--",
        "check",
        "--config",
        str(args.config),
        "--budget",
        str(ROOT / "budget.json"),
        "--accounting-report",
        str(accounting),
        "--output-format",
        "json",
        *[str(ROOT / case["file"]) for case in labels],
    ]
    result = subprocess.run(
        command, capture_output=True, text=True, timeout=600, check=False
    )
    if result.stderr:
        print(result.stderr, end="")
    if not result.stdout:
        return result.returncode or 2
    output.write_text(result.stdout)
    report = json.loads(result.stdout)
    artifacts = {artifact["path"]: artifact for artifact in report["artifacts"]}
    matches = 0
    for case in labels:
        artifact = artifacts[str(ROOT / case["file"])]
        actual = outcome(artifact)
        matches += actual == case["expected"]
        scores = [
            f.get("detail") or f["message"]
            for f in artifact["findings"] + artifact["failures"]
        ]
        print(f"{case['file']}: {actual}; expected {case['expected']} {scores}")
    print(f"{matches}/{len(labels)} labels matched")
    print(f"Evidence: {output}; spending: {accounting}")
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
