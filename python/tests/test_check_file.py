"""Python checks file bytes through core's view entry point with a configuration."""

import json
import os
import stat
import tempfile
import unittest
from pathlib import Path

from omnicaliber import check_file

ROOT = Path(__file__).resolve().parents[2]
DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"


def failures(report):
    return [
        failure["message"]
        for artifact in report["artifacts"]
        for failure in artifact["failures"]
    ]


class CheckFileTests(unittest.TestCase):
    def test_text_file_applies_overrides_and_baselines(self):
        config = {
            "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
            "overrides": [
                {
                    "files": ["drafts/**"],
                    "rules": {"omnicaliber/no-em-dash": {"enabled": False}},
                }
            ],
        }
        data = "An aside—here.".encode()
        result = check_file(data, config=config, config_dir=".", path="notes.md")
        report = result["report"]
        self.assertEqual(report["artifacts"][0]["path"], "notes.md")
        findings = report["artifacts"][0]["findings"]
        self.assertEqual([f["rule_id"] for f in findings], ["omnicaliber/no-em-dash"])
        self.assertEqual(findings[0]["producer"], {"runner": "builtin"})
        self.assertEqual(findings[0]["severity"], "error")
        self.assertEqual(report["gate"], "findings")
        draft = check_file(data, config=config, config_dir=".", path="drafts/a.md")
        self.assertEqual(draft["report"]["artifacts"][0]["findings"], [])
        generated = check_file(
            data,
            config=config,
            config_dir=".",
            path="notes.md",
            generate_baseline=True,
        )
        accepted = check_file(
            data,
            config=config,
            config_dir=".",
            path="notes.md",
            baseline=json.dumps(generated["baseline"]),
        )
        self.assertEqual(accepted["report"]["gate"], "clean")

    def test_missing_extractor_fails_only_its_route(self):
        data = (ROOT / "examples/pdf/release-draft.pdf").read_bytes()
        config = {
            "rules": {
                "omnicaliber/pdf-title-required": {},
                "omnicaliber/no-em-dash": {},
                "omnicaliber/unused-suppression": {"enabled": False},
            },
            "extractors": {"pdf-text": None},
        }
        report = check_file(data, config=config, config_dir=ROOT, path="draft.pdf")[
            "report"
        ]
        routes = {a["selected"][0]: a for a in report["artifacts"]}
        structure = routes["omnicaliber/pdf-title-required"]
        text = routes["omnicaliber/no-em-dash"]
        self.assertEqual(structure["completed"], ["omnicaliber/pdf-title-required"])
        self.assertEqual(
            failures({"artifacts": [text]}),
            [
                (
                    "pdf -[pdf-text]-> text: mapped-prose unavailable: "
                    "no extractor is configured for pdf-text"
                )
            ],
        )
        self.assertEqual(report["gate"], "error")

    @unittest.skipIf(os.name != "posix", "uses a shell-script extractor")
    def test_docx_text_runs_the_configured_extractor(self):
        output = json.dumps(
            {
                "result": {
                    "content": "ignored",
                    "mime_type": DOCX,
                    "document": {
                        "nodes": [
                            {
                                "id": "one",
                                "content_layer": "body",
                                "content": {
                                    "node_type": "paragraph",
                                    "text": "Ship it—now.",
                                },
                            }
                        ]
                    },
                }
            }
        )
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory, "xberg")
            script.write_text(
                "#!/bin/sh\n"
                "if [ \"$1\" = --version ]; then echo 'xberg 1.5.5'; exit; fi\n"
                "cat >/dev/null\n"
                f"printf '%s' '{output}'\n"
            )
            script.chmod(stat.S_IRWXU)
            config = {
                "rules": {
                    "omnicaliber/no-em-dash": {},
                    "omnicaliber/unused-suppression": {"enabled": False},
                },
                "extractors": {"docx-text": {"backend": "xberg", "command": "./xberg"}},
            }
            marker = Path(directory, "ran")
            script.write_text(
                script.read_text().replace("#!/bin/sh\n", f"#!/bin/sh\n: >'{marker}'\n")
            )
            blocked = check_file(
                b"PK package", config=config, config_dir=directory, path="memo.docx"
            )["report"]
            self.assertFalse(marker.exists())
            report = check_file(
                b"PK package",
                config=config,
                config_dir=directory,
                path="memo.docx",
                allow_config_commands=True,
            )["report"]
            self.assertTrue(marker.exists())
        self.assertEqual(blocked["gate"], "error")
        [message] = failures(blocked)
        self.assertIn("allow_config_commands=True", message)
        [artifact] = report["artifacts"]
        [finding] = artifact["findings"]
        self.assertEqual(finding["derivations"], ["docx-text"])
        self.assertEqual([o["target"] for o in artifact["outcomes"]], ["coverage"])

    def test_unusable_baseline_on_a_pdf_keeps_the_report(self):
        data = (ROOT / "examples/pdf/release-draft.pdf").read_bytes()
        config = {
            "rules": {
                "omnicaliber/pdf-title-required": {},
                "omnicaliber/no-em-dash": {},
            },
            "extractors": {"pdf-text": None},
        }
        result = check_file(
            data,
            config=config,
            config_dir=ROOT,
            path=ROOT / "draft.pdf",
            baseline="not a baseline",
        )
        report = result["report"]
        self.assertEqual(len(report["artifacts"]), 2)
        baseline_failures = [
            f
            for a in report["artifacts"]
            for f in a["failures"]
            if f["extension"] == "baseline"
        ]
        self.assertTrue(baseline_failures, report)
        self.assertEqual(report["gate"], "error")
        with self.assertRaisesRegex(ValueError, "mutually exclusive"):
            check_file(
                data,
                config=config,
                config_dir=ROOT,
                path="draft.pdf",
                baseline="{}",
                generate_baseline=True,
            )

    def test_absolute_paths_select_overrides_and_bytes_like_data_is_accepted(self):
        config = {
            "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
            "overrides": [
                {
                    "files": ["drafts/**"],
                    "rules": {"omnicaliber/no-em-dash": {"enabled": False}},
                }
            ],
        }
        with tempfile.TemporaryDirectory() as directory:
            draft = Path(directory, "drafts", "a.md")
            result = check_file(
                bytearray("x\u2014y".encode()),
                config=config,
                config_dir=directory,
                path=draft,
            )
        self.assertEqual(result["report"]["artifacts"][0]["findings"], [])

    def test_unknown_extensions_need_a_format_like_the_cli(self):
        config = {"rules": {"omnicaliber/no-em-dash": {}}}
        source = "a\n\n    x\u2014y".encode()
        for path, message in (
            ("README", "no file extension"),
            ("a.tex", r"unknown file extension `\.tex`"),
        ):
            with self.assertRaisesRegex(ValueError, message):
                check_file(source, config=config, config_dir=".", path=path)
            # Markdown reads the indented line as code. Plain text has no code.
            for format, count in (("markdown", 0), ("text", 1)):
                report = check_file(
                    source, config=config, config_dir=".", path=path, format=format
                )["report"]
                self.assertEqual(len(report["artifacts"][0]["findings"]), count)

    def test_default_rules_that_cannot_check_a_file_are_skipped(self):
        schema = {"options": {"schema": {"required": ["name"]}}}
        config = {"rules": {"omnicaliber/json-schema": schema}}
        report = check_file(b"{}", config=config, config_dir=".", path="a.json")[
            "report"
        ]
        [artifact] = report["artifacts"]
        self.assertIn(
            "omnicaliber/front-matter-truncated-value",
            [skip["rule"] for skip in artifact["skipped"]],
        )
        self.assertEqual(len(artifact["findings"]), 1)
        self.assertEqual(report["completion"], "complete")

    def test_linked_source_rules_fail_by_name(self):
        config = {"rules": {"omnicaliber/todo-issue": {}}}
        report = check_file(b"# Notes\n", config=config, config_dir=".", path="a.md")[
            "report"
        ]
        self.assertEqual(failures(report), ["linked-source rules run only in the CLI"])
        self.assertEqual(report["gate"], "error")
        pdf = (ROOT / "examples/pdf/release-draft.pdf").read_bytes()
        config["rules"]["omnicaliber/pdf-title-required"] = {}
        report = check_file(pdf, config=config, config_dir=".", path="a.pdf")["report"]
        [linked] = [
            a for a in report["artifacts"] if "omnicaliber/todo-issue" in a["selected"]
        ]
        self.assertEqual(
            [f["message"] for f in linked["failures"]],
            ["linked-source rules run only in the CLI"],
        )

    def test_rejects_unknown_formats_and_invalid_configuration(self):
        with self.assertRaisesRegex(ValueError, "unknown format"):
            check_file(
                b"", config={"rules": {}}, config_dir=".", path="a", format="nope"
            )
        with self.assertRaisesRegex(ValueError, "configuration"):
            check_file(b"", config={"rules": 1}, config_dir=".", path="a.md")


if __name__ == "__main__":
    unittest.main()
