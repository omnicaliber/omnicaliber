"""GitHub publishing must preserve lint failures and findings outside the diff."""

import copy
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import quote

SCRIPT = Path(__file__).resolve().parents[2] / "github" / "report.py"
SPEC = importlib.util.spec_from_file_location("github_report", SCRIPT)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("cannot load GitHub adapter")
adapter = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(adapter)


def report():
    return {
        "version": "2.1.0",
        "runs": [
            {
                "tool": {"driver": {"name": "omnicaliber"}},
                "results": [
                    {
                        "ruleId": "omnicaliber/no-em-dash",
                        "kind": "fail",
                        "level": "warning",
                        "message": {"text": "Use punctuation <not HTML>."},
                        "locations": [
                            {
                                "physicalLocation": {
                                    "artifactLocation": {"uri": "docs/a b.md"},
                                    "region": {"startLine": 4},
                                }
                            }
                        ],
                    }
                ],
            }
        ],
    }


def published_report(document):
    expected = copy.deepcopy(document)
    for finding in expected["runs"][0]["results"]:
        artifact = finding["locations"][0]["physicalLocation"]["artifactLocation"]
        artifact["uri"] = quote(artifact["uri"], safe="/")
    return expected


class GitHubAdapterTests(unittest.TestCase):
    def invoke(
        self, document, lint_status, publish_status=0, reporter="github-pr-review"
    ):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "findings.sarif"
            path.write_text(json.dumps(document), encoding="utf-8")
            summary_path = Path(directory) / "summary.md"
            with (
                patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(summary_path)}),
                patch.object(adapter.shutil, "which", return_value="/bin/reviewdog"),
                patch.object(
                    sys,
                    "argv",
                    [
                        str(SCRIPT),
                        "--report",
                        str(path),
                        "--lint-exit-code",
                        str(lint_status),
                        "--reporter",
                        reporter,
                    ],
                ),
                patch.object(
                    adapter.subprocess,
                    "run",
                    return_value=subprocess.CompletedProcess([], publish_status),
                ) as publish,
            ):
                status = adapter.main()
            summary = summary_path.read_text() if summary_path.exists() else ""
            return status, summary, publish

    def test_publishes_partial_results_and_preserves_each_lint_status(self):
        for lint_status in (0, 1, 2):
            with self.subTest(lint_status=lint_status):
                status, summary, publish = self.invoke(report(), lint_status)
                self.assertEqual(status, lint_status)
                self.assertIn("docs/a b.md:4", summary)
                self.assertIn("&lt;not HTML&gt;", summary)
                self.assertIn("-filter-mode=added", publish.call_args.args[0])
                self.assertIn("-fail-level=none", publish.call_args.args[0])
                self.assertEqual(
                    json.loads(publish.call_args.kwargs["input"]),
                    published_report(report()),
                )
                if lint_status == 2:
                    self.assertIn("incomplete: lint failed", summary)

    def test_clean_or_failed_empty_report_never_posts_an_empty_review(self):
        document = report()
        document["runs"][0]["results"] = []
        for lint_status in (0, 2):
            status, summary, publish = self.invoke(document, lint_status)
            self.assertEqual(status, lint_status)
            self.assertIn("Reported findings: 0", summary)
            publish.assert_not_called()

    def test_whole_artifact_stays_in_summary_without_fabricated_line(self):
        document = report()
        del document["runs"][0]["results"][0]["locations"][0]["physicalLocation"][
            "region"
        ]
        status, summary, publish = self.invoke(document, 1)
        self.assertEqual(status, 1)
        self.assertIn("docs/a b.md (whole artifact)", summary)
        self.assertEqual(
            json.loads(publish.call_args.kwargs["input"]), published_report(document)
        )

    def test_publish_failure_fails_even_if_lint_succeeded(self):
        status, summary, _ = self.invoke(report(), 0, publish_status=1)
        self.assertEqual(status, 2)
        self.assertIn("Reported findings: 1", summary)

    def test_annotations_do_not_need_reviewdog_or_filter_by_diff(self):
        output = io.StringIO()
        with patch.object(sys, "stdout", output):
            status, _, publish = self.invoke(report(), 0, reporter="github-annotations")
        self.assertEqual(status, 0)
        publish.assert_not_called()
        self.assertIn(
            "::warning file=docs/a b.md,title=omnicaliber/no-em-dash,line=4::",
            output.getvalue(),
        )

    def test_annotation_text_cannot_inject_runner_commands(self):
        document = report()
        finding = document["runs"][0]["results"][0]
        finding["message"]["text"] = "first\n::error::fake\r%0A"
        finding["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] = (
            "docs/a,b%25\n.md"
        )
        output = io.StringIO()
        with patch.object(sys, "stdout", output):
            status, _, _ = self.invoke(document, 2, reporter="github-annotations")
        self.assertEqual(status, 2)
        self.assertEqual(len(output.getvalue().splitlines()), 1)
        self.assertIn("file=docs/a%2Cb%2525%0A.md", output.getvalue())
        self.assertIn("first%0A::error::fake%0D%250A", output.getvalue())

    def test_summary_limit_names_omissions_without_truncating_published_report(self):
        document = report()
        document["runs"][0]["results"][0]["message"]["text"] = "x" * 1_000_000
        status, summary, publish = self.invoke(document, 1)
        self.assertEqual(status, 1)
        self.assertIn("1 findings omitted", summary)
        self.assertLess(len(summary.encode()), 1_000_000)
        self.assertEqual(
            json.loads(publish.call_args.kwargs["input"]), published_report(document)
        )

    def test_pr_mode_routes_delimiter_paths_to_safe_annotations_before_fallback(self):
        document = report()
        unsafe = copy.deepcopy(document["runs"][0]["results"][0])
        unsafe["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] = (
            "docs/a%25,b\n.md"
        )
        document["runs"][0]["results"].append(unsafe)
        output = io.StringIO()
        with patch.object(sys, "stdout", output):
            status, summary, publish = self.invoke(document, 1)
        self.assertEqual(status, 1)
        self.assertIn("1 findings have filenames containing runner", summary)
        self.assertIn("file=docs/a%2525%2Cb%0A.md", output.getvalue())
        self.assertEqual(len(output.getvalue().splitlines()), 1)
        self.assertEqual(
            json.loads(publish.call_args.kwargs["input"]), published_report(report())
        )

    def test_pr_with_only_delimiter_paths_needs_no_reviewdog_call(self):
        document = report()
        document["runs"][0]["results"][0]["locations"][0]["physicalLocation"][
            "artifactLocation"
        ]["uri"] = "100%.md"
        with patch.object(sys, "stdout", io.StringIO()):
            status, _, publish = self.invoke(document, 2)
        self.assertEqual(status, 2)
        publish.assert_not_called()

    def test_invalid_or_wrong_format_report_cannot_become_a_clean_run(self):
        for document in ({}, {"version": "1", "findings": []}, None):
            status, _, publish = self.invoke(document, 0)
            self.assertEqual(status, 2)
            publish.assert_not_called()

    def test_rejects_unsupported_locations_before_posting_any_findings(self):
        for path in (
            "../a.md",
            "/absolute/a.md",
            "https://example.org",
            "a\\b.md",
            "-",
        ):
            document = report()
            invalid = copy.deepcopy(document["runs"][0]["results"][0])
            invalid["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] = (
                path
            )
            document["runs"][0]["results"].append(invalid)
            status, _, publish = self.invoke(document, 0)
            self.assertEqual(status, 2, path)
            publish.assert_not_called()

    def test_missing_report_fails_from_command_line(self):
        result = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--report",
                "/missing.sarif",
                "--lint-exit-code",
                "0",
            ],
            capture_output=True,
            check=False,
            timeout=30,
        )
        self.assertEqual(result.returncode, 2)


if __name__ == "__main__":
    unittest.main()
