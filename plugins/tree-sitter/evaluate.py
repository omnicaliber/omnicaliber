"""Compare live semantic judgments with project labels; retain incomplete results."""

import json
import os
import subprocess
from pathlib import Path


def main() -> int:
    root = Path("plugins/tree-sitter")
    labels = json.loads((root / "cases/labels.json").read_text())
    output = Path("target/comment-calibration.json")
    accounting = Path("target/comment-calibration-accounting.json")
    command = [
        "cargo", "run", "--locked", "--quiet", "-p", "omnicaliber-cli", "--bin",
        "omnicaliber", "--", "plugins", "--config", str(root / "semantic-policy.json"),
        "--budget", str(root / "budget.json"), "--accounting-report", str(accounting),
        "--output-format", "json", *[str(root / "cases" / case["file"]) for case in labels],
    ]
    environment = dict(os.environ)
    environment["PYTHONPATH"] = str(Path("python").resolve()) + os.pathsep + environment.get("PYTHONPATH", "")
    result = subprocess.run(command, capture_output=True, text=True, check=False, env=environment)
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
        for rule in ("what-not-why", "consistent-with-code"):
            qualified = f"comment-policy/{rule}"
            findings = [f for f in artifact["findings"] if f["rule_id"] == qualified]
            failures = [f for f in artifact["failures"] if f["extension"] == qualified]
            actual = "incomplete" if failures else "finding" if findings else "clean"
            comparisons.append({"file": case["file"], "rule": rule,
                                "expected": case[rule], "actual": actual,
                                "findings": findings, "failures": failures})
            print(f"{case['file']} {rule}: {actual}; expected {case[rule]}")
    matches = sum(case["actual"] == case["expected"] for case in comparisons)
    print(f"{matches}/{len(comparisons)} labels matched; engine gate: {report['gate']}")
    print(f"Full evidence: {output}; spending: {accounting}")
    Path("target/comment-calibration-comparison.json").write_text(
        json.dumps(comparisons, indent=2) + "\n"
    )
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
