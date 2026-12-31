"""Compare live semantic judgments with project labels; retain incomplete results."""

import argparse
import json
import os
import subprocess
from pathlib import Path


def compare(artifact, rule, expected):
    qualified = f"comment-policy/{rule}"
    findings = [f for f in artifact["findings"] if f["rule_id"] == qualified]
    failures = [f for f in artifact["failures"] if f.get("extension") == qualified]
    if failures:
        actual = (
            "incomplete"
            if all(f.get("status") == "inconclusive" for f in failures)
            else "failed"
        )
    elif qualified not in artifact["completed"]:
        actual = "failed"
    else:
        actual = "finding" if findings else "clean"
    return {
        "rule": rule,
        "expected": expected,
        "actual": actual,
        "findings": findings,
        "failures": failures,
    }


def labeled_rules(config, labels):
    rules = config["rules"]
    enabled = [
        rule for rule in ("what-not-why", "consistent-with-code")
        if f"comment-policy/{rule}" in rules
        and rules[f"comment-policy/{rule}"].get("enabled", True) is True
    ]
    if not enabled or not labels:
        raise ValueError("Provide enabled comment rules and labeled files")
    for row in labels:
        if set(row) != {"file", *enabled} or any(
            row[rule] not in ("clean", "finding", "incomplete") for rule in enabled
        ):
            raise ValueError("Label every enabled comment rule for each file")
    return enabled


def main() -> int:
    root = Path("plugins/code-comments")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=root / "semantic-policy.json")
    args = parser.parse_args()
    labels = json.loads((root / "cases/labels.json").read_text())
    enabled = labeled_rules(json.loads(args.config.read_text()), labels)
    output = Path("target/comment-calibration.json")
    accounting = Path("target/comment-calibration-accounting.json")
    command = [
        "cargo", "run", "--locked", "--quiet", "-p", "omnicaliber-cli", "--bin",
        "omnicaliber", "--", "check", "--config", str(args.config),
        "--budget", str(root / "budget.json"), "--accounting-report", str(accounting),
        "--output-format", "json", *[str(root / "cases" / case["file"]) for case in labels],
    ]
    environment = dict(os.environ)
    environment["PYTHONPATH"] = str(Path("python").resolve()) + os.pathsep + environment.get("PYTHONPATH", "")
    result = subprocess.run(command, capture_output=True, text=True, timeout=600, check=False, env=environment)
    if result.stderr:
        print(result.stderr, end="")
    if not result.stdout:
        return result.returncode or 2
    report = json.loads(result.stdout)
    output.write_text(result.stdout)
    artifacts = {Path(artifact["path"]).name: artifact for artifact in report["artifacts"]}
    comparisons = []
    for case in labels:
        artifact = artifacts[case["file"]]
        for rule in enabled:
            comparison = compare(artifact, rule, case[rule])
            comparisons.append({"file": case["file"], **comparison})
            print(f"{case['file']} {rule}: {comparison['actual']}; expected {case[rule]}")
    matches = sum(case["actual"] == case["expected"] for case in comparisons)
    print(f"{matches}/{len(comparisons)} labels matched; engine gate: {report['gate']}")
    print(f"Full evidence: {output}; spending: {accounting}")
    Path("target/comment-calibration-comparison.json").write_text(
        json.dumps(comparisons, indent=2) + "\n"
    )
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
