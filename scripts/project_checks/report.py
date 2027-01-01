"""Run the project policy and share the CLI's coverage and savings report."""

import html
import json
import os
import subprocess
import sys
from pathlib import Path

from project_checks.cli import prepare
from project_checks.paths import DATA, DOCS, ROOT
from project_checks.tutorial_outcome import QUESTION

BINARY = ROOT / "target/debug/omnicaliber"


def publish(text: str) -> None:
    sys.stdout.write(text + "\n")
    if summary := os.getenv("GITHUB_STEP_SUMMARY"):
        with Path(summary).open("a") as output:
            output.write(f"<pre>{html.escape(text)}</pre>\n")


def check(rules: list[str], files: list[Path], model: bool = False) -> int:
    if not files:
        raise ValueError(f"No inputs for {rules}")
    policy = "tutorial-checks.json" if model else "scripts/project_checks/policy.json"
    names = [f"project-checks/{rule}" for rule in rules]
    extra = (
        [
            "--budget",
            "examples/plugins/review-budget.json5",
            "--accounting-report",
            str(DATA / "ledger.json"),
            "--cache-dir",
            "target/project-checks-cache",
        ]
        if model
        else ["--format", "text"]
    )
    result = subprocess.run(  # noqa: S603 - fixed workspace CLI
        [
            str(BINARY),
            "check",
            "--no-env-file",
            "--rule-coverage",
            "--output-format",
            "json",
            "--config",
            policy,
            "--rule",
            ",".join(names),
            "--require-complete",
            ",".join(names),
            *(f"--min-worker-targets={name}=1" for name in names),
            *extra,
            *(str(path.relative_to(ROOT)) for path in files),
        ],
        capture_output=True,
        text=True,
        timeout=240,
        check=False,
    )
    if result.stderr:
        publish(result.stderr)
    if not result.stdout and result.returncode:
        return result.returncode
    if not result.stdout:
        raise ValueError(f"Missing report for {names}")
    report = json.loads(result.stdout)
    for artifact in report["artifacts"]:
        if model and names[0] in artifact["completed"] and not artifact["findings"]:
            publish(f"{artifact['path']}:1 No missing outcome flagged.")
        for finding in artifact["findings"]:
            line = finding["fragments"][0]["line"]
            publish(
                f"{artifact['path']}:{line} {finding['severity']} "
                f"{finding['rule_id']} {finding['message']}"
            )
        for failure in artifact["failures"] + artifact["execution_errors"]:
            publish(f"{artifact['path']} {failure}")
    coverage = report["rule_coverage"]
    for name in names:
        row = coverage[name]
        summary = (
            f"{name} | {row['completed']} completed, {row['skipped']} skipped, "
            f"{row['incomplete']} incomplete"
        )
        if targets := row.get("worker_targets"):
            summary += f" | {targets['examined']} targets reported by worker"
        if row["reasons"]:
            summary += f" | {row['reasons']}"
        if row.get("advice"):
            summary += f" | {row['advice']}"
        publish(summary)
    return result.returncode


def model_check() -> int:
    DATA.mkdir(exist_ok=True, parents=True)
    inputs = sorted((DOCS / "tutorials").glob("*.md"))
    publish(QUESTION)
    status = check(["tutorial-outcome"], inputs, model=True)
    if not status:
        report = json.loads((DATA / "ledger.json").read_text())
        savings = report["cache_savings"]
        if report["budget_skipped"] or savings["hits"] + savings["misses"] < len(
            inputs
        ):
            raise ValueError("Incomplete tutorial decisions")
    return status


def deterministic() -> int:
    for skip in prepare():
        publish(f"Skipped {skip}")
    pages = sorted(DOCS.rglob("*.md")) + sorted(DOCS.rglob("*.mdx"))
    return max(
        check(["cli-examples", "configuration", "navigation", "fragments"], pages),
        check(["cli-examples"], [DATA / "help.txt"]),
        check(["cli-design"], [DATA / "commands.txt"]),
        check(["option-reference"], [DOCS / "reference/command-line.md"]),
    )


if __name__ == "__main__":
    sys.exit(model_check() if sys.argv[1:] == ["model"] else deterministic())
