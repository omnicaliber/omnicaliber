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


MARKER = "<!-- omnicaliber-run-diff-v1 -->"


def comparison(base: str, head: str) -> str:
    """Use CLI counts and retain examples from both sides regardless of patch lines."""
    executable = shutil.which("omnicaliber")
    if not executable or not head:
        raise ValueError("comparison requires omnicaliber and a head run")
    # With no base, use the same CLI reader to validate the head and discard totals.
    result = subprocess.run(  # noqa: S603
        [executable, "run-diff", "--output-format", "json", "--", base or head, head],
        capture_output=True,
        check=False,
        timeout=120,
    )
    if result.returncode:
        raise ValueError("cannot compare saved runs, check paths and versions")
    if not base:
        return (
            "## OmniCaliber comparison\n\nNo base run supplied. Changes are unknown.\n"
        )
    diff = json.loads(result.stdout)
    if diff["version"] != 1:
        raise ValueError("unsupported comparison version")
    counts = diff["counts"]
    states = ("new", "resolved", "changed", "unchanged", "uncertain")
    totals = ", ".join(f"{int(counts[key])} {key}" for key in states)
    lines = ["## OmniCaliber comparison", "", f"Base → head · **{totals}**", ""]
    for side in ("old", "new"):
        status = diff[side]
        lines.append(
            f"{side} command {status['command']['outcome']}, "
            f"{status['completion']}, gate {status['gate']}  "
        )
    if diff["old"]["tool_version"] != diff["new"]["tool_version"]:
        lines.append("Tool versions differ. Resolution is uncertain.")
    for title, entries in (
        ("Coverage", diff["coverage"]),
        ("Findings", diff["findings"]),
    ):
        if not entries:
            continue
        lines.extend(["", f"### {title}", ""])
        for item in entries[:15]:
            if title == "Coverage":
                details = item.get("reasons")
                if details is None:
                    details = f"{item['old']} → {item['new']}"
                text = (
                    f"{item['kind']} {item.get('path', '')} {item.get('rule', '')} "
                    f"{details}"
                )
            else:
                finding = (item["new"] or item["old"])[0]
                fragment = finding["fragments"][0]
                text = (
                    f"{item['state']} {item['path']}:{fragment['line']} "
                    f"{finding['rule_id']} [{finding['severity']}] {finding['message']}"
                )
            short = text[:240] + ("…" if len(text) > 240 else "")
            lines.append(f"<pre>{html.escape(short)}</pre>")
        if len(entries) > 15:
            lines.append(f"{len(entries) - 15} more groups in run-diff output.")
    return "\n".join(lines) + "\n"


def comment(body: str) -> None:
    """Only edit this Action's marked github-actions bot comment on the event PR."""
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
    number = int(event["pull_request"]["number"])
    repo = os.environ["GITHUB_REPOSITORY"]
    gh = shutil.which("gh")
    if not gh:
        raise ValueError("summary comments require gh")
    env = {**os.environ, "GH_TOKEN": os.environ["REVIEWDOG_GITHUB_API_TOKEN"]}

    def api(*args: str, data: bytes | None = None) -> bytes:
        return subprocess.run(  # noqa: S603
            [gh, "api", *args],
            input=data,
            env=env,
            capture_output=True,
            timeout=60,
            check=True,
        ).stdout

    endpoint = f"repos/{repo}/issues/{number}/comments"
    pages = json.loads(api(endpoint, "--paginate", "--slurp"))
    method = "POST"
    for page in pages:
        for entry in page:
            if entry["user"]["login"] == "github-actions[bot]" and entry[
                "body"
            ].startswith(MARKER):
                endpoint = f"repos/{repo}/issues/comments/{int(entry['id'])}"
                method = "PATCH"
                break
        if method == "PATCH":
            break
    payload = json.dumps({"body": MARKER + "\n" + body}).encode()
    api(endpoint, "--method", method, "--input", "-", data=payload)


def write_summary(text: str) -> None:
    """Keep comparison evidence available even if SARIF is missing."""
    if summary_path := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(summary_path).open("a", encoding="utf-8") as output:
            output.write(text)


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
    parser.add_argument("--base-run", default="")
    parser.add_argument("--head-run", default="")
    parser.add_argument("--summary-comment", choices=("true", "false"), default="false")
    args = parser.parse_args()
    status = args.lint_exit_code
    delta = ""
    if args.head_run or args.base_run or args.summary_comment == "true":
        try:
            delta = comparison(args.base_run, args.head_run) + "\n"
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            sys.stderr.write(f"omnicaliber comparison: {error!r}\n")
            delta = "Comparison failed. Changes are unknown.\n\n"
            status = 2
    results = []
    try:
        document = json.loads(args.report.read_text(encoding="utf-8"))
        results = findings(document)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        sys.stderr.write(f"omnicaliber adapter: {error!r}\n")
        document = None
        delta += "SARIF publication failed. Check the lint step.\n"
        status = 2
    if args.summary_comment == "true":
        try:
            comment(delta)
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            sys.stderr.write(f"omnicaliber comment: {error!r}\n")
            status = 2
    try:
        if document is None:
            write_summary(delta)
            return 2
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
        write_summary(delta + report_summary)
        # A clean report needs no API calls and must not create an empty review.
        if args.reporter == "github-annotations":
            annotate(results)
            return status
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
    return status


if __name__ == "__main__":
    sys.exit(main())
