import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from omnicaliber import Document, Finding, NoEmDash, _native, lint


class PocTests(unittest.TestCase):
    def findings(self, source):
        return lint(Document(source), [NoEmDash()])

    def test_native_binding_and_tree(self):
        nodes = _native.parse("# Hello **world**\n")
        self.assertEqual(nodes[0].kind, "document")
        self.assertEqual(nodes[1].kind, "heading")
        strong = next(node for node in nodes if node.kind == "strong")
        self.assertEqual(strong.parent, 1)
        with self.assertRaises(AttributeError):
            # Verify the native property is read-only at runtime.
            strong.start = 4  # ty: ignore[invalid-assignment]

    def test_unicode_and_surrounding_markdown(self):
        source = "# Title\r\n\r\nCafé **word**—aside.\r\n"
        (finding,) = self.findings(source)
        loc = finding.location
        self.assertEqual((loc.line, loc.column), (3, 15))
        self.assertEqual(loc.context, "Café **word**—aside.")
        self.assertEqual(source.encode()[loc.start : loc.end], "—".encode())
        self.assertEqual(loc.prefix, "Café **word**")

    def test_number_ranges(self):
        self.assertEqual(self.findings("10—20; 10 — 20; 1.5—2.5; 2020&mdash;2026"), [])
        self.assertEqual(len(self.findings("word—2; 2—word; 2—\n3")), 3)

    def test_range_whitespace_must_be_horizontal(self):
        for space in ("\t", " ", "\u00a0", "\u2003", "\u202f", "\u3000"):
            self.assertEqual(self.findings(f"1{space}—{space}2"), [])
        for space in ("\v", "\f", "\x85", "\u2028", "\u2029", "\x1c"):
            with self.subTest(space=repr(space)):
                self.assertEqual(len(self.findings(f"1{space}—2")), 1)
                self.assertEqual(len(self.findings(f"1—{space}2")), 1)

    def test_entities_preserve_spelling_and_offsets(self):
        source = "Café &amp; tea &mdash; prose &#8212; more &#x2014; done."
        findings = self.findings(source)
        self.assertEqual(
            [f.location.source_text for f in findings],
            ["&mdash;", "&#8212;", "&#x2014;"],
        )
        for finding in findings:
            loc = finding.location
            self.assertEqual(
                source.encode()[loc.start : loc.end].decode(), loc.source_text
            )
        self.assertEqual(self.findings(r"Escaped \&mdash; and &amp;mdash;"), [])

        findings = self.findings(r"Escaped \&mdash; followed by —")
        self.assertEqual([f.location.source_text for f in findings], ["—"])

    def test_skip_code_html_and_destinations(self):
        source = (
            "`a—b`\n\n```text\na—b\n```\n\n    a—b\n\n"
            "<div>a—b</div>\n\n[plain](https://example.com/a—b)\n\n"
            "[ref]: https://example.com/a—b\n"
        )
        self.assertEqual(self.findings(source), [])
        self.assertEqual(len(self.findings("[a—b](url)\n\n> c—d\n\n- e—f")), 3)

    def test_multiple_findings_and_line_endings(self):
        for ending in ("\n", "\r\n", "\r"):
            with self.subTest(ending=ending):
                findings = self.findings(f"intro{ending}one—two—three")
                self.assertEqual([f.location.line for f in findings], [2, 2])
                self.assertEqual([f.location.column for f in findings], [4, 10])
        self.assertEqual(self.findings(""), [])

    def test_invalid_spans_and_eof(self):
        document = Document("é\r\n")
        for start, end in [(-1, 0), (2, 1), (0, 99), (1, 1), (0, 1)]:
            with self.assertRaises(ValueError):
                document.location(start, end)
        loc = document.location(4, 4)
        self.assertEqual((loc.line, loc.column, loc.context), (2, 1, ""))

    def test_custom_python_rule(self):
        class BanHello:
            def check(self, document):
                for node in document.nodes:
                    if node.kind == "text" and node.text == "hello":
                        yield Finding(
                            "ban-hello",
                            "Say hi",
                            document.location(node.start, node.end),
                        )

        findings = lint(Document("**hello**"), [BanHello()])
        self.assertEqual(findings[0].location.source_text, "hello")

    def test_cli_exit_codes_and_original_crlf_offsets(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "input.md"
            path.write_bytes("hi\r\na—b".encode())
            command = [
                sys.executable,
                "-c",
                "from omnicaliber.cli import main; raise SystemExit(main())",
                str(path),
            ]
            result = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn(":2:2: omnicaliber/no-em-dash", result.stdout)
            self.assertIn("UTF-8 bytes [5, 8)", result.stdout)
            path.write_text("10—20")
            self.assertEqual(subprocess.run(command, capture_output=True).returncode, 0)
            path.unlink()
            self.assertEqual(subprocess.run(command, capture_output=True).returncode, 2)


if __name__ == "__main__":
    unittest.main()
