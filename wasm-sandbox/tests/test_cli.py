"""Run after building the CLI and guest. Only GitHub's verifier is simulated."""

import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / "target/debug/omnicaliber"
DIST = ROOT / "wasm-sandbox/guest/dist"


def checksum(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Replay(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.host = Path(temp.name)
        self.project = self.host / "checkout"
        self.project.mkdir()
        self.assets = self.host / "assets"
        shutil.copytree(DIST, self.assets)
        shutil.copy(ROOT / "examples/plugins/sample.notes", self.project)
        self.lock = self.project / "omnicaliber.plugins.lock"
        self.policy = self.host / "policy.json"
        manifest = self.assets / "manifest.json"
        release = {
            "repository": "example/notes",
            "workflow": "example/notes/.github/workflows/release.yml",
            "tag": "v1",
            "release_id": 1,
            "manifest_id": 2,
            "component_id": 3,
            "published_at": "2026-01-01T00:00:00Z",
            "manifest_updated_at": "2026-01-01T00:00:00Z",
            "component_updated_at": "2026-01-01T00:00:00Z",
        }
        pin = {
            "source": release,
            "manifest_sha256": checksum(manifest),
            "manifest": json.loads(manifest.read_bytes()),
            "approved": ["avoid", "text"],
        }
        # Serde emits the internally tagged enum's discriminator first.
        for export in pin["manifest"]["exports"]:
            role = export.pop("role")
            fields = dict(export)
            export.clear()
            export.update(role=role, **fields)
        self.lock.write_text(json.dumps(pin, indent=2))
        self.cache = self.host / "cache"
        root = self.host / "root.jsonl"
        root.write_text("fixture")
        self.settings = {
            "repository": release["repository"],
            "workflow": release["workflow"],
            "lock_sha256": checksum(self.lock),
            "trusted_root": str(root),
            "cache": str(self.cache),
        }
        self.policy.write_text(json.dumps(self.settings))
        verifier = self.host / "gh"
        verifier.write_text(
            """#!/bin/sh
set -eu
test "$1 $2" = "attestation verify"
test "$4 $5" = "--repo example/notes"
test "$6 $7" = "--signer-workflow example/notes/.github/workflows/release.yml"
test "$8 $9 ${10}" = "--deny-self-hosted-runners --source-ref refs/tags/v1"
test "${11} ${13}" = "--bundle --custom-trusted-root"
test "$(cat "${12}")" = "$3 signed"
"""
        )
        verifier.chmod(0o700)
        for name in ("guest.wasm", "manifest.json"):
            (self.assets / f"{name}.jsonl").write_text(f"{name} signed")

    def invoke(self, status: int, *args: str, error: str | None = None) -> str:
        result = subprocess.run(  # noqa: S603 - run this checkout's CLI.
            [CLI, *args],
            env={
                **os.environ,
                "OMNICALIBER_PLUGIN_POLICY": str(self.policy),
                "PATH": f"{self.host}:/usr/bin:/bin",
            },
            cwd=self.project,
            capture_output=True,
            text=True,
            timeout=270,
            check=False,
        )
        self.assertEqual(result.returncode, status, result.stderr + result.stdout)
        if error:
            self.assertIn(error, result.stderr)
        return result.stdout

    def test_attestation_failure_and_tampering(self) -> None:
        fetch = ("plugin", "fetch", "--locked", "--from", str(self.assets))
        evidence = self.assets / "guest.wasm.jsonl"
        evidence.write_text("wrong signer")
        self.invoke(2, *fetch)
        self.assertFalse(self.cache.exists())
        evidence.write_text("guest.wasm signed")
        self.invoke(0, *fetch)
        self.invoke(0, "plugin", "inspect")
        cached = self.cache / checksum(self.lock) / "guest.wasm"
        cached.write_bytes(b"stale")
        args = ("--output-format", "json", "sample.notes")
        failed = json.loads(self.invoke(2, "check", *args))["artifacts"]
        self.assertTrue(failed[0]["failures"])
        self.assertEqual(
            json.loads(self.invoke(2, "check", *args))["artifacts"], failed
        )
        (self.assets / "guest.wasm").write_bytes(b"tampered")
        self.invoke(2, *fetch)
        self.lock.write_text(self.lock.read_text().replace('"text"', '"glyph"'))
        self.invoke(2, "plugin", "inspect")

    def test_sandbox_only_rejects_host_plugins(self) -> None:
        for args in (
            ("test-suite", "cases.json"),
            ("browser-plan", "--config", "rules.json", "capture.html"),
        ):
            with self.subTest(command=args[0]):
                self.invoke(2, "plugin", *args, error="sandbox-only policy")

    def test_private_cache_survives_fresh_components(self) -> None:
        self.invoke(0, "plugin", "fetch", "--locked", "--from", str(self.assets))
        store = self.host / "observations"
        for index in range(12):
            (self.project / f"{index}.notes").write_text(
                f"text: cache probe {index} tea"
            )
        (self.project / "big.notes").write_text("text: cache probe oversized tea")
        args = ("check", "--worker-cache", str(store), "--worker-cache-scope")
        files = [f"{index}.notes" for index in range(12)]
        output = self.invoke(1, *args, "local", "big.notes", *files)
        self.assertIn("miss, oversized", output)
        self.assertEqual(output.count("miss, stored"), len(files))
        size = (store / "entries").stat().st_size
        for _ in range(2):
            output = self.invoke(1, *args, "local", *files)
            self.assertEqual(output.count("hit, stored"), len(files))
            self.assertEqual((store / "entries").stat().st_size, size)
        self.assertIn("miss, stored", self.invoke(1, *args, "ci", "0.notes"))
        self.assertNotIn("stored", self.invoke(1, "check", "0.notes"))

    def test_offline_and_development_agree(self) -> None:
        manifest = str(self.assets / "manifest.json")
        args = ("--output-format", "json")
        override = ("--plugin-override", f"notes-phrases={manifest}")
        self.invoke(2, "check", "sample.notes")
        self.invoke(0, "plugin", "fetch", "--locked", "--from", str(self.assets))
        self.invoke(2, "check", *override, "sample.notes")
        self.settings["allow_development"] = True
        self.policy.write_text(json.dumps(self.settings))
        (self.host / "gh").unlink()
        local = json.loads(
            self.invoke(
                1, "plugin", "test-component", manifest, *args, "--", "sample.notes"
            )
        )
        self.assertIn("unverified", local["component"]["verification"])
        self.assertIn("Avoid this phrase", json.dumps(local["artifacts"]))
        # Compare the override and two fresh offline processes with the local run.
        for flags in (override, (), ()):
            report = json.loads(self.invoke(1, "check", *flags, *args, "sample.notes"))
            self.assertEqual(report["artifacts"], local["artifacts"])
            self.assertEqual(
                report["component"]["sha256"], checksum(self.assets / "guest.wasm")
            )
            self.assertEqual(
                report["component"]["verification"] == "verified", not flags
            )
            self.assertEqual(checksum(self.lock), self.settings["lock_sha256"])
        self.assertFalse((self.project / "guest.wasm").exists())
        (finding,) = local["artifacts"][0]["findings"]
        span = finding["fragments"][0]["span"]
        source = (self.project / "sample.notes").read_bytes()
        self.assertEqual(source[span["start"] : span["end"]], b"tea")

        self.settings["workflow"] = "example/notes/.github/workflows/new.yml"
        self.policy.write_text(json.dumps(self.settings))
        self.invoke(2, "check", *args, "sample.notes")

    def test_rebuild_keeps_the_release_intact(self) -> None:
        self.settings["allow_development"] = True
        self.policy.write_text(json.dumps(self.settings))
        self.invoke(0, "plugin", "fetch", "--locked", "--from", str(self.assets))
        source = ROOT / "wasm-sandbox"
        shutil.copytree(source / "wit", self.host / "wit")
        guest = self.host / "guest"
        guest.mkdir()
        code = (source / "guest/guest.py").read_text()
        (guest / "guest.py").write_text(
            code.replace("Avoid this phrase", "Rebuilt locally")
        )
        build = self.host / "build-guest.sh"
        shutil.copy(source / build.name, build)
        subprocess.run([build], cwd=self.host, check=True, timeout=120)  # noqa: S603
        override = f"notes-phrases={guest}/dist/manifest.json"
        report = self.invoke(1, "check", "--plugin-override", override, "sample.notes")
        self.assertIn("Rebuilt locally", report)
        self.assertIn("Avoid this phrase", self.invoke(1, "check", "sample.notes"))
        self.assertEqual(checksum(self.lock), self.settings["lock_sha256"])
        self.assertEqual(
            checksum(self.cache / checksum(self.lock) / "guest.wasm"),
            checksum(self.assets / "guest.wasm"),
        )


if __name__ == "__main__":
    unittest.main()
