"""Compiler-backed regressions, run by the reference gate after installing nightly."""

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from rustdoc_inventory import compiler_span, rustdoc_environment


def compile_docs(source: str) -> tuple[subprocess.CompletedProcess, dict | None]:
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        (root / "Cargo.toml").write_text(
            '[package]\nname="doc_probe"\nversion="0.1.0"\nedition="2024"\n'
            '[lib]\npath="lib.rs"\n[workspace]\n'
        )
        (root / "lib.rs").write_text(source)
        result = subprocess.run(
            [
                "cargo",
                "+nightly-2026-01-22",
                "rustdoc",
                "--manifest-path",
                str(root / "Cargo.toml"),
                "--lib",
                "--",
                "-Z",
                "unstable-options",
                "--output-format",
                "json",
                "--document-private-items",
            ],
            env={**rustdoc_environment(), "CARGO_TARGET_DIR": str(root / "target")},
            capture_output=True,
            text=True,
            check=False,
        )
        data = (
            None
            if result.returncode
            else json.loads((root / "target/doc/doc_probe.json").read_text())
        )
        return result, data


class CompilerCoverageTests(unittest.TestCase):
    def test_source_allowance_cannot_hide_unresolved_shortcuts(self) -> None:
        source = (
            "#[allow(rustdoc::broken_intra_doc_links)]\n"
            "/// See [`Missing`].\npub struct Probe;\n"
        )
        result, _ = compile_docs(source)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("forbid", result.stderr)

    def test_encoded_flags_cannot_disable_required_resolution(self) -> None:
        with patch.dict(
            os.environ, {"CARGO_ENCODED_RUSTDOCFLAGS": "--cap-lints\x1fallow"}
        ):
            result, _ = compile_docs("/// See [`Missing`].\npub struct Probe;\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unresolved link", result.stderr)

    def test_doc_attribute_cannot_cover_a_disabled_comment(self) -> None:
        source = (
            "pub mod enabled {\n pub struct Secret;\n"
            ' #[doc = "See [`Secret`]."]\n pub struct Item;\n}\n'
            "#[cfg(any())]\npub mod disabled {\n"
            " /// See [`Secret`].\n pub struct Item;\n}\n"
        )
        result, data = compile_docs(source)
        self.assertEqual(result.returncode, 0, result.stderr)
        if data is None:
            self.fail("successful rustdoc run must produce inventory")
        spans = []
        for item in data["index"].values():
            if not item.get("docs") or not item.get("span"):
                continue
            span = compiler_span(item["span"], source.encode())
            if span is None:
                self.fail("compiler span must map to source bytes")
            spans.append(span)
        self.assertTrue(spans)
        # The disabled item has no compiler declaration, so binding (tested in
        # examples/code_comment_docs) leaves its comment uncovered.
        disabled = source.encode().rindex(b"pub struct Item;")
        self.assertNotIn(disabled, [start for start, _ in spans])


if __name__ == "__main__":
    unittest.main()
