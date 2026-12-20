"""Run with a built debug CLI. Build the Wasm guest for locked replay."""

import hashlib
import json
import os
import re
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DOCS = HERE / "docs.json"
EXTENDED = HERE / "extended.json"
HEADING = "omnicaliber/heading-increment"


class Presets(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.project = Path(temp.name)
        self.env = {**os.environ, "PATH": f"{ROOT}/target/debug:{os.environ['PATH']}"}
        self.env.pop("OMNICALIBER_PLUGIN_POLICY", None)
        self.file = self.project / "AGENTS.md"
        self.file.write_text("# Guide\n\n### Setup\n\nDrink tea.\n")
        self.base = json.loads(DOCS.read_text())[0]
        self.local = self.project / "local.json"

    def call(self, status: int, *args: str | Path) -> str:
        result = subprocess.run(  # noqa: S603 - invoke this example
            [sys.executable, "-I", HERE / "preset.py", *args],
            cwd=self.project,
            env=self.env,
            capture_output=True,
            text=True,
            check=False,
            timeout=330,
        )
        self.assertEqual(status, result.returncode, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def inspect(self, *args: str | Path) -> str:
        report = self.call(0, "inspect", *args, "--file", self.file)
        return re.findall(r'^  "sha256": "([a-f0-9]{64})"', report, re.M)[0]

    def test_upgrade(self) -> None:
        self.assertIn(HEADING, self.call(1, "try", DOCS, "--file", self.file))
        self.file.write_text("# Guide\n\n## Setup\n")
        self.call(0, "try", DOCS, "--file", self.file)
        digest = self.inspect(DOCS)
        self.call(0, "adopt", DOCS, "--approve", digest)
        self.local.write_text(
            json.dumps(
                [
                    {
                        **self.base,
                        "id": "docs@2",
                        "rules": {
                            "omnicaliber/em-dash-frequency": {
                                "options": {"max_per_1000_words": 2}
                            },
                            HEADING: {"severity": "warning"},
                        },
                    }
                ]
            )
        )
        diff = self.call(0, "inspect", self.local)
        self.assertIn('-      "id": "docs@1"', diff)
        self.assertIn("max_per_1000_words", diff)
        self.call(2, "adopt", self.local, "--approve", digest)
        self.call(0, "check", "--pin", digest, "--file", self.file)
        updated = self.inspect(self.local)
        self.call(0, "adopt", self.local, "--approve", updated)
        self.call(2, "check", "--pin", digest, "--file", self.file)
        self.call(0, "check", "--pin", updated, "--file", self.file)

    def test_derived(self) -> None:
        self.local.write_text(
            json.dumps(
                [
                    {
                        **self.base,
                        "id": "local@1",
                        "extends": ["docs@1"],
                        "rules": {},
                        "overrides": [
                            {
                                "files": ["AGENTS.md"],
                                "rules": {HEADING: {"severity": "info"}},
                            }
                        ],
                    }
                ]
            )
        )
        bundle = self.project / "bundle.json"
        bundle.write_text(self.call(0, "pack", self.local, DOCS, DOCS))
        self.assertEqual(
            [x["id"] for x in json.loads(bundle.read_text())], ["docs@1", "local@1"]
        )
        self.assertIn(
            "overrides[0]", self.call(0, "inspect", bundle, "--file", self.file)
        )
        self.call(0, "try", bundle, "--file", self.file)

    def test_pack_rejects_unusable_bundles(self) -> None:
        malformed = {**self.base, "overrides": [{"rules": {}}]}
        self.local.write_text(json.dumps([malformed]))
        self.assertIn("files", self.call(2, "pack", self.local))
        large = {**self.base, "description": "x" * 530000}
        self.local.write_text(json.dumps([large]))
        extra = self.project / "extra.json"
        extra.write_text(json.dumps([{**large, "id": "extra@1"}]))
        self.assertIn("1 MiB", self.call(2, "pack", self.local, extra))
        self.assertIn("editorial@1", self.call(0, "pack", DOCS, EXTENDED))

    def test_invalid(self) -> None:
        for patch in (
            {"extends": ["docs@1"]},
            {"plugins": {}},
            {"rules": {HEADING: {"command": "echo"}}},
            {"id": "docs@2", "extends": ["docs@1"]},
            {"author": "other"},
        ):
            self.local.write_text(json.dumps([{**self.base, **patch}, self.base]))
            self.call(2, "inspect", self.local)
        self.local.write_text('{"rules":{},"rules":{}}')
        self.assertIn("duplicate", self.call(2, "inspect", self.local))

    def test_checkout_cannot_supply_trust(self) -> None:
        with tempfile.TemporaryDirectory() as host:
            policy = Path(host) / "policy.json"
            for field in ("policy", "cache", "trusted_root"):
                settings = {"cache": host, "trusted_root": host}
                if field == "policy":
                    source = self.local
                else:
                    source = policy
                    settings[field] = str(self.project)
                source.write_text(json.dumps(settings))
                self.env["OMNICALIBER_PLUGIN_POLICY"] = str(source)
                report = self.call(2, "inspect", DOCS)
                self.assertIn("outside the checkout", report)

    def test_partial(self) -> None:
        for patch in (
            {"extends": ["missing@1"]},
            {"engine": "9"},
            {"rules": {"unknown": {}}},
        ):
            self.local.write_text(json.dumps([{**self.base, "id": "extra@1", **patch}]))
            self.assertIn(
                HEADING, self.call(2, "try", DOCS, self.local, "--file", self.file)
            )
        self.assertIn(HEADING, self.call(2, "try", DOCS, EXTENDED, "--file", self.file))

    @unittest.skipUnless(
        (ROOT / "wasm-sandbox/guest/dist/guest.wasm").exists(), "build guest first"
    )
    def test_plugin(self) -> None:
        fixture = runpy.run_path(str(ROOT / "wasm-sandbox/tests/test_cli.py"))[
            "Replay"
        ]()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        pin = json.loads(fixture.lock.read_text())
        pin["approved"] = ["avoid"]
        fixture.lock.write_text(json.dumps(pin, indent=2))
        fixture.settings["lock_sha256"] = hashlib.sha256(
            fixture.lock.read_bytes()
        ).hexdigest()
        fixture.policy.write_text(json.dumps(fixture.settings))
        fixture.invoke(0, "plugin", "fetch", "--locked", "--from", str(fixture.assets))
        self.env["OMNICALIBER_PLUGIN_POLICY"] = str(fixture.policy)
        args = (DOCS, EXTENDED, "--plugin-lock", fixture.lock)
        digest = self.inspect(*args)
        self.call(0, "adopt", *args, "--approve", digest)
        check = ("check", "--pin", digest, "--file", self.file)
        self.assertIn("notes-phrases/avoid", self.call(1, *check))
        fixture.cache.rename(fixture.host / "moved")
        self.assertIn(HEADING, self.call(2, *check))


if __name__ == "__main__":
    unittest.main()
