"""Tests for the third-party license collector."""

import tempfile
import unittest
from pathlib import Path

import collect_third_party_licenses as collector


class AcceptsTests(unittest.TestCase):
    def test_expressions(self) -> None:
        for expression, expected in {
            "MIT": True,
            "GPL-3.0-only": False,
            "MIT/Apache-2.0": True,
            "GPL-3.0-only OR MIT": True,
            "MIT AND GPL-3.0-only": False,
            "(GPL-3.0-only OR MIT) AND ISC": True,
            # AND binds more tightly than OR.
            "MIT OR ISC AND GPL-3.0-only": True,
            "Apache-2.0 WITH LLVM-exception": True,
            "Apache-2.0 WITH Other-exception": False,
        }.items():
            with self.subTest(expression=expression):
                self.assertEqual(collector.accepts(expression), expected)

    def test_malformed_expression(self) -> None:
        for expression in ("(MIT", "MIT ISC", "MIT OR"):
            with (
                self.subTest(expression=expression),
                self.assertRaises(collector.LicenseError),
            ):
                collector.accepts(expression)


MIT = "Permission is hereby granted, free of charge,\nto any person obtaining a copy"
BSD = "endorse or promote products derived from this software"


class LicenseTextTests(unittest.TestCase):
    def texts(
        self, files: dict[str, str], expression: str = "MIT", name: str = "probe"
    ) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for file, text in files.items():
                path = root / file
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            return collector.license_texts(
                collector.Crate(name, "1.0.0", expression, "", root)
            )

    def test_includes_notices_and_embedded_material(self) -> None:
        texts = self.texts(
            {
                "LICENSE.MIT": MIT,
                "NOTICE": "notice",
                "assets/FONT_LICENSE.txt": "font",
                "src/license.rs": "code",
                "tests/fonts/LICENSE": "test only",
            }
        )
        self.assertEqual(sorted(texts), [MIT, "font", "notice"])

    def test_license_directory_covers_the_crate(self) -> None:
        texts = self.texts({"LICENSE": "See .licenses/", ".licenses/Author": MIT})
        self.assertEqual(sorted(texts), [MIT, "See .licenses/"])

    def test_missing_text(self) -> None:
        for files, expression in (
            ({}, "MIT"),
            ({"LICENSE": ""}, "MIT"),
            ({"NOTICE": "Copyright Somebody"}, "MIT"),
            ({"COPYRIGHT": "See LICENSE-BSD"}, "BSD-3-Clause"),
            ({"LICENSE-MIT": MIT}, "MIT AND BSD-3-Clause"),
            # An embedded font's license does not cover the crate.
            ({"assets/LICENSE": MIT}, "MIT"),
        ):
            with (
                self.subTest(files=files, expression=expression),
                self.assertRaisesRegex(collector.LicenseError, "lack the text"),
            ):
                self.texts(files, expression)

    def test_every_part_of_a_compound_license(self) -> None:
        texts = self.texts(
            {"LICENSE-MIT": MIT, "LICENSE-BSD": BSD}, "MIT AND BSD-3-Clause"
        )
        self.assertEqual(sorted(texts), sorted([MIT, BSD]))

    def test_apache_crate_without_a_file_gets_the_standard_text(self) -> None:
        (text,) = self.texts({}, "MIT OR Apache-2.0")
        self.assertIn("Apache License", text)

    def test_unaccepted_license(self) -> None:
        with self.assertRaisesRegex(collector.LicenseError, "not accepted"):
            self.texts({"LICENSE": "gpl"}, "GPL-3.0-only")

    def test_source_notice(self) -> None:
        path, phrase = collector.SOURCE_NOTICES["image"]
        texts = self.texts(
            {"LICENSE": MIT, path: f"/*\n{phrase} terms\n*/\nfn f() {{}}"}, name="image"
        )
        self.assertEqual(texts, [MIT, f"{phrase} terms"])
        for source in ("fn f() {}", "/* other */"):
            with self.assertRaisesRegex(collector.LicenseError, "no longer starts"):
                self.texts({"LICENSE": MIT, path: source}, name="image")

    def test_tables_are_complete(self) -> None:
        self.assertEqual(collector.ACCEPTED, collector.LICENSE_PHRASES.keys())
        for name in collector.SUPPLIED_TEXTS.values():
            self.assertTrue((collector.SUPPLIED / name).is_file(), name)


if __name__ == "__main__":
    unittest.main()
