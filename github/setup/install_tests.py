import os
import tempfile
import unittest
import urllib.error
from importlib import import_module
from pathlib import Path
from unittest.mock import patch

install = import_module("install")


class SetupTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "path"
        self.enterContext(
            patch.dict(os.environ, RUNNER_TEMP=temp.name, GITHUB_PATH=str(self.path))
        )

    def test_platforms_and_bad_digest(self) -> None:
        for system, arch, suffix in (
            ("Linux", "X64", "x86_64-unknown-linux-gnu.tar.gz"),
            ("Linux", "ARM64", "aarch64-unknown-linux-gnu.tar.gz"),
            ("macOS", "ARM64", "aarch64-apple-darwin.tar.gz"),
            ("Windows", "X64", "x86_64-pc-windows-msvc.zip"),
        ):
            name = f"omnicaliber-1.2.3-{suffix}"
            sums = ("0" * 64 + f"  {name}\n").encode()
            with (
                self.subTest(name=name),
                patch.object(install, "download", side_effect=[sums, b"bad"]) as fetch,
            ):
                with self.assertRaisesRegex(SystemExit, "Checksum mismatch"):
                    install.install("1.2.3", system, arch)
                fetch.assert_called_with("1.2.3", name)
                self.assertFalse(self.path.exists())

    def test_wrong_or_duplicate_entry(self) -> None:
        entry = b"0" * 64 + b"  omnicaliber-1.2.3-x86_64-unknown-linux-gnu.tar.gz"
        for sums in (b"", entry + b".sig", entry + b"\n" + entry):
            with patch.object(install, "download", return_value=sums) as fetch:
                with self.assertRaisesRegex(SystemExit, "one checksum"):
                    install.install("1.2.3", "Linux", "X64")
                fetch.assert_called_once_with("1.2.3", "SHA256SUMS")
                self.assertFalse(self.path.exists())

    def test_invalid_inputs(self) -> None:
        with patch.object(install, "download") as fetch:
            with self.assertRaisesRegex(SystemExit, "exact CLI version"):
                install.install("latest", "Linux", "X64")
            with self.assertRaisesRegex(SystemExit, "Unsupported runner"):
                install.install("1.2.3", "macOS", "X64")
            fetch.assert_not_called()

    def test_unavailable_release(self) -> None:
        with (
            patch("urllib.request.urlopen", side_effect=urllib.error.URLError("404")),
            self.assertRaisesRegex(SystemExit, "releases/download/v1.2.3/SHA256SUMS"),
        ):
            install.install("1.2.3", "Linux", "X64")
        self.assertFalse(self.path.exists())
