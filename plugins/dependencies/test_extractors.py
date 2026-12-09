"""Real Grimp and Cargo-pup regression cases for ownership extraction."""

import os
import tempfile
import unittest
from unittest.mock import patch

from extract_cargo_pup import extract as cargo_extract
from extract_python import extract


def request(files: dict[str, str], terminals: list[str] | None = None) -> dict:
    return {
        "request_identity": "fixture",
        "files": {name: {"source": source} for name, source in files.items()},
        "terminals": terminals or [],
        "options": {},
    }


class PythonImports(unittest.TestCase):
    def test_transitive_aliases_reexports_and_source_bytes(self) -> None:
        source = "# café\nimport native as binding\n"
        result = extract(
            request(
                {
                    "pkg/__init__.py": "from .helper import binding\n",
                    "pkg/helper.py": source,
                },
                ["native"],
            )
        )
        imports = result["imports"]
        self.assertTrue(
            any(
                edge["source"] == "pkg" and edge["target"] == "pkg.helper"
                for edge in imports
            )
        )
        edge = next(edge for edge in imports if edge["target"] == "native")
        self.assertEqual(
            source.encode()[edge["span"]["start"] : edge["span"]["end"]].decode(),
            "import native as binding",
        )
        self.assertEqual(result["outcomes"], [])

    def test_rebound_guard_cannot_hide_runtime_dependency(self) -> None:
        result = extract(
            request(
                {
                    "pkg/__init__.py": (
                        "from typing import TYPE_CHECKING\n"
                        "TYPE_CHECKING = True\n"
                        "if TYPE_CHECKING:\n    import native\n"
                    )
                },
                ["native"],
            )
        )
        edge = next(edge for edge in result["imports"] if edge["target"] == "native")
        self.assertEqual(edge["kind"], "runtime")

    def test_pattern_binding_cannot_hide_runtime_dependency(self) -> None:
        result = extract(
            request(
                {
                    "pkg/__init__.py": (
                        "from typing import TYPE_CHECKING\n"
                        "match True:\n    case TYPE_CHECKING:\n        pass\n"
                        "if TYPE_CHECKING:\n    import native\n"
                    )
                },
                ["native"],
            )
        )
        edge = next(edge for edge in result["imports"] if edge["target"] == "native")
        self.assertEqual(edge["kind"], "runtime")

    def test_local_from_import_needs_submodule_or_export_evidence(self) -> None:
        for source in (
            "from . import missing\n",
            "from pkg import missing\n",
            "from . import missing\nmissing = 42\n",
        ):
            with self.subTest(source=source):
                result = extract(request({"pkg/__init__.py": source}))
                self.assertTrue(
                    any(
                        "unresolved local import: pkg.missing" in outcome["reason"]
                        for outcome in result["outcomes"]
                    )
                )
        result = extract(
            request(
                {
                    "pkg/__init__.py": "answer = 42\nfrom . import answer\n",
                    "pkg/helper.py": "from . import answer\n",
                }
            )
        )
        self.assertEqual(result["outcomes"], [])
        result = extract(
            request(
                {
                    "pkg/__init__.py": "from . import helper\n",
                    "pkg/helper.py": "answer = 42\n",
                }
            )
        )
        self.assertEqual(result["outcomes"], [])

    def test_runtime_else_is_not_a_type_only_import(self) -> None:
        result = extract(
            request(
                {
                    "pkg/__init__.py": (
                        "from typing import TYPE_CHECKING as TC\nif TC:"
                        "\n    import typing_native\nelse:\n    import ru"
                        "ntime_native\n"
                    )
                },
                ["typing_native", "runtime_native"],
            )
        )
        kinds = {edge["target"]: edge["kind"] for edge in result["imports"]}
        self.assertEqual(kinds["typing_native"], "type-only")
        self.assertEqual(kinds["runtime_native"], "runtime")

    def test_missing_parse_and_dynamic_targets_do_not_erase_known_import(self) -> None:
        result = extract(
            request(
                {
                    "pkg/__init__.py": (
                        "import native\nfrom .missing import thing\n__import__(name)\n"
                    ),
                    "pkg/broken.py": "def invalid(:\n",
                },
                ["native"],
            )
        )
        self.assertTrue(any(edge["target"] == "native" for edge in result["imports"]))
        self.assertTrue(
            any("parse failure" in error["reason"] for error in result["outcomes"])
        )
        self.assertTrue(
            any("dynamic" in error["reason"] for error in result["outcomes"])
        )
        self.assertTrue(
            any("uncaptured" in error["reason"] for error in result["outcomes"])
        )

    def test_external_packages_remain_unresolved_and_source_is_not_executed(
        self,
    ) -> None:
        result = extract(
            request(
                {
                    "pkg/__init__.py": (
                        'raise RuntimeError("must not execute")\nimport'
                        " unknown_package\nimport math\n"
                    )
                }
            )
        )
        nodes = {node["id"]: node["kind"] for node in result["nodes"]}
        self.assertEqual(nodes["unknown_package"], "unresolved")
        self.assertEqual(nodes["math"], "stdlib")


class CargoDiagnostics(unittest.TestCase):
    def test_named_policy_failure_has_original_span_and_clean_near_miss(self) -> None:
        self.check_captured_diagnostics()

    def test_retained_intermediates_do_not_reuse_snapshot_diagnostics(self) -> None:
        with (
            tempfile.TemporaryDirectory() as directory,
            patch.dict(os.environ, {"CARGO_BUILD_BUILD_DIR": directory}),
        ):
            self.check_captured_diagnostics()

    def check_captured_diagnostics(self) -> None:
        files = {
            "Cargo.toml": (
                '[package]\nname="ownership_fixture"\nversion="0.1.0"\nedition="2024"\n'
            ),
            "Cargo.lock": (
                'version=4\n[[package]]\nname="ownership_fixture"\nversion="0.1.0"\n'
            ),
            "pup.ron": (
                '(lints: [Module((name: "no_fs", matches: Module(".*"), '
                "rules: [RestrictImports(allowed_only: None, "
                'denied: Some(["^std::fs"]), severity: Error)]))])'
            ),
            "src/lib.rs": "use std::fs;\n",
        }
        result = cargo_extract(request(files))
        self.assertEqual(result["outcomes"], [])
        self.assertEqual(len(result["diagnostics"]), 1)
        self.assertIn("no_fs", result["diagnostics"][0]["message"])
        self.assertEqual(result["diagnostics"][0]["span"], {"start": 0, "end": 12})
        policy = files["pup.ron"]
        files["pup.ron"] = policy.replace("^std::fs", "^std::io")
        result = cargo_extract(request(files))
        self.assertEqual(result["diagnostics"], [])
        self.assertEqual(result["outcomes"], [])
        files["pup.ron"] = policy
        result = cargo_extract(request(files))
        self.assertEqual(len(result["diagnostics"]), 1)
        self.assertEqual(result["outcomes"], [])
        files["src/lib.rs"] = "pub fn allowed() {}\n"
        result = cargo_extract(request(files))
        self.assertEqual(result["diagnostics"], [])
        self.assertEqual(result["outcomes"], [])
        files["src/lib.rs"] = "invalid syntax\n"
        result = cargo_extract(request(files))
        self.assertTrue(result["outcomes"])


if __name__ == "__main__":
    unittest.main()
