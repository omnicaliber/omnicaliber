"""Exercise real host extraction, worker failures, and original-source evidence."""
# ruff: noqa: S603

import json
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

BINARY = str(Path(sys.argv.pop(1)).resolve())
ROOT = Path(__file__).resolve().parents[2]
EXAMPLE = ROOT / "examples/spec-driven"


class ExampleTests(unittest.TestCase):
    """Behavioral checks through the CLI rather than the worker's internals."""

    def run_plugin(self, path: Path) -> tuple[int, dict]:
        result = subprocess.run(
            [BINARY, "plugins", "--config", str(EXAMPLE / "policy.json"), str(path)],
            capture_output=True,
            text=True,
            check=False,
        )
        return result.returncode, json.loads(result.stdout)

    def test_clean_including_draft_placeholder_and_fenced_record(self) -> None:
        code, report = self.run_plugin(EXAMPLE / "clean.md")
        self.assertEqual(code, 0, report)
        self.assertEqual(report["completion"], "complete")
        self.assertEqual(report["gate"], "clean")

    def test_broken_checks_and_unicode_evidence(self) -> None:
        path = EXAMPLE / "broken.md"
        code, report = self.run_plugin(path)
        self.assertEqual(code, 1, report)
        findings = report["artifacts"][0]["findings"]
        self.assertEqual(
            Counter(f["message"].split(":")[0] for f in findings),
            Counter(
                {
                    "duplicate-id": 2,
                    "unfinished-requirement": 1,
                    "verification-required": 1,
                    "github-reference": 1,
                    "verification-target": 1,
                    "draft-needs-issue": 1,
                    "scenario-shape": 1,
                }
            ),
        )
        # Located concepts report at their own token, not the whole record.
        token_level = {
            "unfinished-requirement": "TBD",
            "github-reference": "GH-84",
            "verification-target": "AC-404",
        }
        # A multibyte prefix must not shift the original source locations.
        source = path.read_bytes()
        for finding in findings:
            self.assertTrue(finding["fragments"])
            for fragment in finding["fragments"]:
                span = fragment["span"]
                excerpt = source[span["start"] : span["end"]].decode("utf-8")
                self.assertEqual(excerpt, fragment["excerpt"])
                line_start = source.rfind(b"\n", 0, span["start"]) + 1
                self.assertEqual(
                    fragment["line"], source.count(b"\n", 0, span["start"]) + 1
                )
                self.assertEqual(fragment["column"], span["start"] - line_start + 1)
            prefix = finding["message"].split(":")[0]
            if prefix in token_level:
                self.assertEqual(
                    [f["excerpt"] for f in finding["fragments"]], [token_level[prefix]]
                )
            else:
                for fragment in finding["fragments"]:
                    self.assertEqual(fragment["column"], 1)
                    self.assertTrue(
                        fragment["excerpt"].startswith(("Requirement:", "Acceptance:"))
                    )

    def test_malformed_is_incomplete(self) -> None:
        code, report = self.run_plugin(EXAMPLE / "malformed.md")
        self.assertEqual(code, 2, report)
        self.assertEqual(report["completion"], "partial")
        self.assertEqual(report["gate"], "error")

    def test_missing_terminator_and_empty_profile_fail(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "invalid.md"
            for source in (
                "# No records\n",
                "Requirement: REQ-001 | current | - | - :: Unfinished\n",
            ):
                path.write_text(source)
                code, report = self.run_plugin(path)
                self.assertEqual(code, 2, report)

    def test_ambiguous_verification_is_not_coverage(self) -> None:
        source = (EXAMPLE / "clean.md").read_text()
        source += "\nAcceptance: AC-001 :: Given x When y Then z. End.\n"
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "ambiguous.md"
            path.write_text(source)
            code, report = self.run_plugin(path)
            self.assertEqual(code, 1, report)
            messages = [f["message"] for f in report["artifacts"][0]["findings"]]
            self.assertIn(
                "verification-target: AC-001 has 2 acceptance definitions", messages
            )

    def test_scenario_clauses_require_content(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "scenario.md"
            for body, empty in (
                ("Given   When event Then outcome.", ["Given"]),
                ("Given context When   Then outcome.", ["When"]),
                ("Given context When event Then   ", ["Then"]),
                ("Given   When   Then outcome.", ["Given", "When"]),
            ):
                with self.subTest(body=body):
                    path.write_text(
                        "Requirement: REQ-001 | current | - | AC-001 :: "
                        "The reader shall retain the source. End.\n\n"
                        f"Acceptance: AC-001 :: {body} End.\n"
                    )
                    code, report = self.run_plugin(path)
                    self.assertEqual(code, 1, report)
                    findings = report["artifacts"][0]["findings"]
                    messages = [f["message"] for f in findings]
                    # A well-formed shape fires per empty clause, not scenario-shape.
                    prefixes = {m.split(":")[0] for m in messages}
                    self.assertEqual(prefixes, {"scenario-clause"})
                    self.assertEqual(
                        [m.split(":")[1].split()[0] for m in messages], empty
                    )
                    # An empty clause reports at its own keyword, not the record.
                    source = path.read_bytes()
                    for finding, keyword in zip(findings, empty, strict=True):
                        fragment = finding["fragments"][0]
                        span = fragment["span"]
                        excerpt = source[span["start"] : span["end"]].decode("utf-8")
                        self.assertEqual(excerpt, fragment["excerpt"])
                        self.assertEqual(excerpt.strip(), keyword)

    def test_architecture_references(self) -> None:
        for filename, expected in (("clean.md", 0), ("broken.md", 1)):
            result = subprocess.run(
                [
                    BINARY,
                    "--rule",
                    "omnicaliber/no-em-dash",
                    "--references",
                    str(EXAMPLE / "references.json"),
                    str(EXAMPLE / filename),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, expected, result.stderr + result.stdout)
            if expected:
                self.assertIn("9999", result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
