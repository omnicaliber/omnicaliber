"""Publish an OmniCaliber SARIF report through reviewdog."""

import argparse
import html
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any
from urllib.parse import quote

SUMMARY_BYTES = 900_000


def findings(document: Any) -> list[dict[str, Any]]:  # noqa: ANN401
    """Validate the OmniCaliber SARIF shape before reviewdog can omit records."""
    if not isinstance(document, dict) or document.get("version") != "2.1.0":
        raise ValueError("expected a SARIF 2.1.0 report")
    runs = document.get("runs")
    if not isinstance(runs, list) or len(runs) != 1:
        raise ValueError("expected one OmniCaliber run")
    run = runs[0]
    if run["tool"]["driver"]["name"] != "omnicaliber":
        raise ValueError("expected an OmniCaliber report")
    results = run["results"]
    if not isinstance(results, list):
        raise ValueError("expected a results array")
    for result in results:
        if result.get("kind") != "fail" or result.get("suppressions"):
            raise ValueError("expected unsuppressed OmniCaliber findings")
        if result["level"] not in ("error", "warning", "note"):
            raise ValueError("invalid finding severity")
        if not isinstance(result["ruleId"], str) or not isinstance(
            result["message"]["text"], str
        ):
            raise ValueError("expected a rule ID and message")
        locations = result["locations"]
        if not isinstance(locations, list) or len(locations) != 1:
            raise ValueError("expected one physical location per finding")
        physical = locations[0]["physicalLocation"]
        path = physical["artifactLocation"]["uri"]
        if (
            not isinstance(path, str)
            or not path
            or path == "-"
            or path.startswith("/")
            or "\\" in path
            or ":" in path
            or any(part in ("", ".", "..") for part in path.split("/"))
        ):
            raise ValueError("finding paths must be repository-relative POSIX paths")
        line = physical.get("region", {}).get("startLine")
        if line is not None and (type(line) is not int or line < 1):
            raise ValueError("finding lines must be positive integers")
    return results


def summary(results: list[dict[str, Any]], lint_status: int) -> str:
    """Keep off-diff and whole-artifact findings visible alongside inline comments."""
    state = {0: "completed", 1: "blocking findings", 2: "incomplete: lint failed"}
    lines = [
        "## OmniCaliber",
        "",
        f"Lint status: **{state[lint_status]}**. Reported findings: {len(results)}.",
        "",
        (
            "PR comments cover added lines only. Findings are listed below; "
            "a missing comment does not mean a check passed. "
            "For lint failures, see the lint step's stderr."
        ),
        "",
    ]
    size = len("\n".join(lines).encode("utf-8"))
    for index, result in enumerate(results):
        physical = result["locations"][0]["physicalLocation"]
        location = physical["artifactLocation"]["uri"]
        line = physical.get("region", {}).get("startLine")
        location += f":{line}" if line is not None else " (whole artifact)"
        text = (
            f"{location} [{result['level']}] {result['ruleId']}\n"
            f"{result['message']['text']}"
        )
        entry = f"<pre>{html.escape(text)}</pre>\n"
        size += len(entry.encode("utf-8")) + 1
        if size > SUMMARY_BYTES:
            lines.append(
                f"Summary size limit reached: {len(results) - index} findings omitted "
                "from this summary. The complete findings remain in the input SARIF "
                "report; retain it as a workflow artifact."
            )
            break
        lines.append(entry)
    return "\n".join(lines) + "\n"


def escape_command(value: str, *, property_value: bool = False) -> str:
    """Encode runner command delimiters before writing untrusted finding text."""
    value = value.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    if property_value:
        value = value.replace(":", "%3A").replace(",", "%2C")
    return value


def annotate(results: list[dict[str, Any]]) -> None:
    """Emit runner annotations without a token or a GitHub API request."""
    for result in results:
        physical = result["locations"][0]["physicalLocation"]
        path = escape_command(physical["artifactLocation"]["uri"], property_value=True)
        title = escape_command(result["ruleId"], property_value=True)
        properties = f"file={path},title={title}"
        if line := physical.get("region", {}).get("startLine"):
            properties += f",line={line}"
        level = {"error": "error", "warning": "warning", "note": "notice"}[
            result["level"]
        ]
        message = escape_command(result["message"]["text"])
        sys.stdout.write(f"::{level} {properties}::{message}\n")


def main() -> int:
    """Publish completed findings even when the linter also reported failures."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--lint-exit-code", required=True, type=int, choices=(0, 1, 2))
    parser.add_argument(
        "--reporter",
        choices=("github-pr-review", "github-annotations"),
        default="github-pr-review",
    )
    args = parser.parse_args()
    try:
        document = json.loads(args.report.read_text(encoding="utf-8"))
        results = findings(document)
        review_results = []
        annotation_results = []
        for finding in results:
            path = finding["locations"][0]["physicalLocation"]["artifactLocation"][
                "uri"
            ]
            # reviewdog can fall back to runner commands on permission errors;
            # v0.21.3 does not escape delimiters in annotation file properties.
            if any(character in path for character in ("%", ",", "\r", "\n")):
                annotation_results.append(finding)
            else:
                review_results.append(finding)
        report_summary = summary(results, args.lint_exit_code)
        if args.reporter == "github-pr-review" and annotation_results:
            report_summary += (
                f"\n{len(annotation_results)} findings have filenames containing "
                "runner command delimiters. They are emitted as escaped annotations "
                "without a diff filter instead of PR comments.\n"
            )
        if summary_path := os.environ.get("GITHUB_STEP_SUMMARY"):
            with Path(summary_path).open("a", encoding="utf-8") as output:
                output.write(report_summary)
        # A clean report needs no API calls and must not create an empty review.
        if args.reporter == "github-annotations":
            annotate(results)
            return args.lint_exit_code
        annotate(annotation_results)
        if review_results:
            # The CLI emits literal input paths; reviewdog interprets SARIF URIs.
            document["runs"][0]["results"] = review_results
            for finding in review_results:
                artifact = finding["locations"][0]["physicalLocation"][
                    "artifactLocation"
                ]
                artifact["uri"] = quote(artifact["uri"], safe="/")
            executable = shutil.which("reviewdog")
            if executable is None:
                raise ValueError("reviewdog is not installed")
            result = subprocess.run(  # noqa: S603
                [
                    executable,
                    "-f=sarif",
                    "-name=omnicaliber",
                    f"-reporter={args.reporter}",
                    "-filter-mode=added",
                    "-fail-level=none",
                ],
                input=json.dumps(document),
                text=True,
                check=False,
            )
            if result.returncode:
                sys.stderr.write("omnicaliber: reviewdog publishing failed\n")
                return 2
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        # repr keeps untrusted report text from becoming runner workflow commands.
        sys.stderr.write(f"omnicaliber adapter: {error!r}\n")
        return 2
    return args.lint_exit_code


if __name__ == "__main__":
    sys.exit(main())
