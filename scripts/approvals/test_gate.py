"""Exercise the gate with fresh reports from the checkout CLI."""

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
CLI = HERE.parents[1] / "target/debug/omnicaliber"
RULE = "omnicaliber/references-exist"
DASH = "omnicaliber/no-em-dash"
EXAMPLE = HERE.parents[1] / "examples/docs/approvals"
TEXT = (EXAMPLE / "a.md.in").read_text().strip()
REVIEW = {
    "at": 1000,
    "actor": "reviewer",
    "reason": "Django resolves this route",
    "provenance": "review/42",
}


class GateTest(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve() / "guide"
        shutil.copytree(EXAMPLE, self.root)
        self.page = (self.root / "a.md.in").rename(self.root / "a.md")
        (self.root / "b.md").write_text("Other page.")
        self.project = self.root / "project.json"
        self.config = self.root / "config.json"
        self.source = self.root / "reviews.json"
        self.subject = self.gate(1)["findings"][0]["subject"]
        self.assertEqual(self.subject["destination"], "{{BASE_URL}}/terms/")
        self.record = {"id": "terms", "subject": self.subject, "approval": REVIEW}
        self.write([self.record])

    def write(self, entries: list[dict], scope: str = "guide") -> None:
        self.source.write_text(
            json.dumps({"scope": scope, "version": 1, "decisions": entries})
        )

    def invoke(self, status: int, *cmd: str | Path) -> str:
        result = subprocess.run(  # noqa: S603 - fixed checkout tools
            cmd, cwd=self.root, capture_output=True, text=True, timeout=20, check=False
        )
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        return result.stdout

    def gate(
        self,
        status: int,
        *args: str,
        files: tuple[str, ...] = ("a.md",),
        human: bool = False,
    ) -> dict[str, Any]:
        output = self.invoke(
            status,
            sys.executable,
            HERE / "gate.py",
            "--cli",
            CLI,
            "--config",
            "config.json",
            "--scope",
            "guide",
            "--decisions",
            self.source,
            *args,
            *([] if human else ["--json"]),
            *files,
        )
        return {"text": output} if human else json.loads(output)

    def test_inline_quote(self) -> None:
        command = (CLI, "check", "--config", "config.json", "quote.md")
        self.invoke(0, *command)
        quote = self.root / "quote.md"
        quote.write_text(quote.read_text().split("<!--", 1)[0])
        self.invoke(1, *command)

    def test_refresh_and_lifetime(self) -> None:
        self.gate(0)
        self.source = self.source.rename(self.root.parent / "policy.json")
        before = self.source.read_bytes()
        for name in ("old", "new"):
            self.invoke(
                0,
                CLI,
                "check",
                "--config",
                "config.json",
                "--write-baseline",
                name,
                "a.md",
            )
            self.page.write_text("Now " + TEXT)
        self.invoke(0, CLI, "baseline-diff", "old", "new")
        self.assertEqual(before, self.source.read_bytes())
        baseline = ("--baseline", "new")
        strict = (*baseline, "--require", RULE)
        row = self.gate(0, *strict)["findings"][0]
        self.assertTrue(row["baseline"])
        self.assertEqual(row["approval"], "terms")
        self.assertIn("baseline=True", self.gate(0, *strict, human=True)["text"])
        self.write([])
        self.assertEqual(
            self.gate(0, *baseline)["findings"][0]["outcome"], "grandfathered"
        )
        self.gate(1, *strict)
        for status, change in (
            ("expired", {"expires": 1001}),
            ("revoked", {"revocation": {**REVIEW, "at": 1002}}),
        ):
            self.write([{**self.record, **change}])
            self.assertEqual(self.gate(1, *strict)["decisions"][0]["status"], status)
        self.page.write_text(TEXT.replace("terms/", "privacy/"))
        self.gate(1, *baseline)

    def test_checkout_location(self) -> None:
        original = self.root
        self.root = original.rename(original.with_name("other"))
        self.source = self.root / "reviews.json"
        report = self.gate(1, "--require", RULE)
        self.assertEqual(report["decisions"][0]["usage"], "unassessed")
        self.root = self.root.rename(original)
        self.source = self.root / "reviews.json"
        self.gate(0, "--require", RULE)

    def test_scope_and_usage(self) -> None:
        self.page.write_text("\n\nNow " + TEXT)
        self.gate(0, "--require", RULE)
        (self.root / "b.md").write_text(TEXT)
        self.assertEqual(
            self.gate(1, files=("b.md",))["decisions"][0]["usage"], "unassessed"
        )
        self.page.write_text(TEXT + " " + TEXT)
        duplicate = self.gate(1)
        self.assertEqual(duplicate["decisions"][0]["usage"], "unassessed")
        self.assertEqual(len(duplicate["findings"]), 2)
        self.page.write_text(TEXT.replace("terms/", "privacy/"))
        self.assertEqual(self.gate(1)["findings"][0]["outcome"], "new violation")
        self.page.write_text("[terms](https://example.org/terms/)")
        self.assertEqual(self.gate(1)["decisions"][0]["usage"], "unused")
        self.project.write_text(self.project.read_text() + "\n")
        self.assertEqual(self.gate(0)["decisions"][0]["usage"], "unassessed")
        self.page.write_text(TEXT)
        self.gate(1)

    def test_incomplete_and_invalid(self) -> None:
        self.page.write_text(TEXT + " a—b")
        for entries in (
            [self.record, {**self.record, "id": "other"}],
            [{**self.record, "approval": {}}],
        ):
            self.write(entries)
            self.assertEqual(len(self.gate(2)["findings"]), 2)
        self.write([self.record], "other")
        self.gate(2)
        self.source.write_text(
            '{"scope":"other","scope":"guide","version":1,"decisions":[]}'
        )
        self.gate(2)
        self.source.unlink()
        self.assertEqual(len(self.gate(2)["findings"]), 2)
        self.write([self.record])
        self.assertIn(
            "new violation", [row["outcome"] for row in self.gate(1)["findings"]]
        )
        (self.root / "broken").symlink_to("missing")
        self.page.write_text("[link](broken) a—b")
        failed = self.gate(2)
        self.assertEqual(failed["decisions"][0]["usage"], "unassessed")
        self.assertIn(DASH, [r["finding"]["rule_id"] for r in failed["findings"]])

    def test_inline_and_changed_semantics(self) -> None:
        self.page.write_text(
            f"<!-- omnicaliber-disable-next-line {RULE}: route -->\n" + TEXT
        )
        self.gate(2, "--require", RULE)
        self.page.write_text(TEXT)
        self.config.write_text(
            json.dumps(
                {"project": "project.json", "rules": {RULE: {"severity": "warning"}}}
            )
        )
        self.gate(1, "--require", RULE)

    def test_missing_input_preserves_history(self) -> None:
        self.page.unlink()
        report = self.gate(2)
        self.assertEqual(report["decisions"][0]["usage"], "unassessed")
        self.assertTrue(report["errors"])

    def test_invalid_paths_preserve_independent_findings(self) -> None:
        (self.root / "-").write_text(TEXT)
        for name in ("-", "./-"):
            report = self.gate(2, files=(name, "missing.md", "a.md"))
            self.assertEqual(len(report["errors"]), 2)
            self.assertEqual(report["decisions"][0]["usage"], "unassessed")
            self.assertEqual([r["path"] for r in report["findings"]], ["a.md"])
            self.assertNotIn("approval", report["findings"][0])

    def test_multiple_routes(self) -> None:
        self.write([])
        routes = ["terms", "privacy", "login", "help"]
        self.page.write_text(
            "\n\n".join(TEXT.replace("terms", name) for name in routes)
        )
        rows = self.gate(1)["findings"]
        self.assertEqual(len(rows), 4)
        self.write(
            [
                {
                    "id": row["subject"]["destination"],
                    "subject": row["subject"],
                    "approval": REVIEW,
                }
                for row in rows
            ]
        )
        self.page.write_text("Now " + self.page.read_text())
        self.gate(0, "--require", RULE)
        self.page.write_text(
            self.page.read_text().replace("{{BASE_URL}}/help/", "https://example.org/")
        )
        report = self.gate(1, "--require", RULE)
        self.assertCountEqual(
            [d["usage"] for d in report["decisions"]], ["matched"] * 3 + ["unused"]
        )

    def test_image(self) -> None:
        image = self.root / "slide.png"
        image.write_bytes(b"\x89PNG\r\n\x1a\n")
        adapter = self.root / "ocr"
        recognition = {
            "width": 2,
            "height": 2,
            "words": [
                {
                    "text": "a—b",
                    "bounds": {"x": 0, "y": 0, "width": 2, "height": 2},
                    "confidence": None,
                    "line": 0,
                }
            ],
        }
        adapter.write_text(
            f"#!/bin/sh\ncat >/dev/null\necho '{json.dumps(recognition)}'\n"
        )
        adapter.chmod(0o700)
        self.config.write_text(
            json.dumps(
                {
                    "rules": {DASH: {"severity": "error"}},
                    "extractors": {
                        "image-ocr": {"backend": "command", "command": str(adapter)}
                    },
                }
            )
        )
        files = ("slide.png",)
        subject = self.gate(1, files=files)["findings"][0]["subject"]
        self.write(
            [
                {
                    "id": "slide",
                    "subject": subject,
                    "approval": {**REVIEW, "reason": "Quoted text"},
                }
            ]
        )
        self.gate(0, "--require", DASH, files=files)
        image.write_bytes(image.read_bytes() + b"changed")
        self.gate(1, "--require", DASH, files=files)
