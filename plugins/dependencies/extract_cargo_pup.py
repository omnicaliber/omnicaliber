"""Adapt Cargo-pup diagnostics over a captured Cargo project."""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def extract(request: dict) -> dict:
    version = subprocess.run(
        ["cargo", "pup", "--version"],  # noqa: S607
        check=True,
        capture_output=True,
        text=True,
        timeout=10,
    )
    version_text = re.sub(r"\x1b\[[0-9;]*m", "", version.stdout).strip()
    if version_text != "cargo-pup version 0.1.9":
        raise ValueError(f"unsupported Cargo-pup version: {version_text}")
    files = request["files"]
    if not {"Cargo.toml", "Cargo.lock", "pup.ron"}.issubset(files):
        raise ValueError(
            "Cargo-pup requires captured Cargo.toml, Cargo.lock, and pup.ron"
        )
    diagnostics: list[dict] = []
    outcomes: list[dict] = []
    timeout = request["options"].get("timeout_seconds", 240)
    command = [
        "cargo",
        "+nightly-2026-01-22",
        "pup",
        "--offline",
        "--locked",
        "--lib",
        "--message-format=json",
    ]
    package = request["options"].get("package")
    if package:
        command.extend(["--package", package])
    with tempfile.TemporaryDirectory(prefix="omnicaliber-pup-") as directory:
        root = Path(directory).resolve()
        for name, capture in files.items():
            destination = root / name
            if not destination.is_relative_to(root) or ".." in Path(name).parts:
                raise ValueError("invalid captured Cargo path")
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text(capture["source"], encoding="utf-8")
        environment = dict(os.environ)
        # Cargo-pup forces its target directory; build-dir controls intermediates.
        environment.setdefault("CARGO_BUILD_BUILD_DIR", str(root / "target"))
        try:
            result = subprocess.run(  # noqa: S603
                command,
                cwd=root,
                env=environment,
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
            output = result.stdout
            failed = result.returncode != 0
            failure = result.stderr[-2000:]
        except subprocess.TimeoutExpired as error:
            output = error.stdout or b""
            if isinstance(output, bytes):
                output = output.decode("utf-8", errors="replace")
            failed = True
            failure = "Cargo-pup deadline exceeded"
        finished = False
        unknown_errors = False
        for line in output.splitlines():
            if not line.startswith("{"):
                continue
            try:
                event = json.loads(line)
            except json.JSONDecodeError:
                unknown_errors = True
                continue
            if event.get("reason") == "build-finished":
                finished = True
            if event.get("reason") != "compiler-message":
                continue
            message = event["message"]
            code = (message.get("code") or {}).get("code", "")
            pup = code.startswith("pup::") or any(
                "Applied by cargo-pup rule" in child.get("message", "")
                for child in message.get("children", [])
            )
            if not pup:
                if message["level"] == "error":
                    unknown_errors = True
                continue
            spans = [span for span in message["spans"] if span["is_primary"]]
            if not spans:
                unknown_errors = True
            for span in spans:
                name = span["file_name"]
                if Path(name).is_absolute():
                    try:
                        name = str(Path(name).relative_to(root))
                    except ValueError:
                        unknown_errors = True
                        continue
                if name not in files:
                    unknown_errors = True
                    continue
                details = [
                    child["message"]
                    for child in message.get("children", [])
                    if "Applied by cargo-pup rule" in child["message"]
                ]
                diagnostics.append(
                    {
                        "file": name,
                        "span": {"start": span["byte_start"], "end": span["byte_end"]},
                        "message": "; ".join([message["message"], *details]),
                    }
                )
        if not finished or unknown_errors or (failed and not diagnostics):
            outcomes.append(
                {
                    "target": "Cargo.toml",
                    "status": "failed",
                    "reason": (
                        "Cargo-pup evaluation incomplete: "
                        + (failure or "compiler or diagnostic coverage failure")
                    ),
                }
            )
    return {
        "request_identity": request["request_identity"],
        "producer": "cargo-pup/0.1.9;nightly-2026-01-22",
        "coverage": (
            "selected library and Cargo feature configuration; "
            "named pup.ron import checks, not a resolved dependency graph"
        ),
        "scanned": sorted(files),
        "diagnostics": diagnostics,
        "outcomes": outcomes,
    }


def main() -> None:
    for line in sys.stdin:
        request = json.loads(line)
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": request["export"],
            "id": "cargo-pup",
            "version": "1.0.0",
        }
        try:
            if request["operation"] != "extract-code-diagnostics@1":
                raise ValueError("unsupported Cargo-pup operation")
            response["result"] = extract(request)
        except Exception as error:
            response["error"] = str(error)
        sys.stdout.write(json.dumps(response) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
