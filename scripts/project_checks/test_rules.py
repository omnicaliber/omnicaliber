"""Supply a temporary site and local decision endpoint to OmniCaliber's case runner."""

import json
import os
import shutil
import subprocess
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread

from project_checks import cli, cli_examples, configuration, report


class Decisions(BaseHTTPRequestHandler):
    def do_POST(self) -> None:
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if b"Run the check." in body:
            score = 0.95
        elif b"Expect a spelling warning." in body:
            score = 0.02
        else:
            self.send_error(400)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(
            json.dumps(
                {"answers": {"missing": {"type": "noul", "noul": score}}}
            ).encode()
        )


class Fixture:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.plugin = self.root / "scripts/project_checks"
        shutil.copytree(
            Path(__file__).parent,
            self.plugin,
            ignore=shutil.ignore_patterns("__pycache__"),
        )
        manifest = json.loads((self.plugin / "plugin.json").read_text())
        for rule in manifest["rules"].values():
            for name in rule["implementation_files"]:
                if name.startswith("../"):
                    dest = (self.plugin / name).resolve()
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(Path(__file__).parent / name, dest)
        self.data = self.root / "target/project-checks"
        self.data.mkdir(parents=True)
        (self.data / "commands.txt").write_text(
            json.dumps(
                {
                    "name": "jobs",
                    "command": "check",
                    "help": "Use --jobs for parallel checks.",
                    "values": ["N"],
                    "conflicts": [],
                }
            )
        )

    def invoke(self, *args: str) -> str:
        result = subprocess.run(  # noqa: S603 - local CLI and synthetic fixtures
            [str(report.BINARY), *args],
            cwd=self.root,
            env={
                **os.environ,
                "PYTHONPATH": os.pathsep.join(
                    (str(self.root / "scripts"), str(report.ROOT / "python"))
                ),
            },
            text=True,
            stdout=subprocess.PIPE,
            timeout=60,
            check=False,
        )
        if result.returncode:
            sys.stdout.write(result.stdout)
            raise SystemExit(result.returncode)
        return result.stdout

    def run_cases(self, server: HTTPServer) -> None:
        suite = self.plugin / "cases.json"
        shutil.copyfile(suite, self.root / "cases.json")
        texts = [case["text"] for case in json.loads(suite.read_text())["cases"]]
        args = [args for text in texts for _, args in cli_examples.commands(text)]
        errors = cli.inspect_cli(args)["errors"]
        (self.data / "parsed.json").write_text(
            json.dumps(
                {
                    json.dumps(argv): error
                    for argv, error in zip(args, errors, strict=True)
                }
            )
        )
        blocks = [block for text in texts for _, block in configuration.configs(text)]
        (self.data / "configs.json").write_text(
            json.dumps(dict(zip(blocks, configuration.validate(blocks), strict=True)))
        )
        for route, html in {
            "": '<nav aria-label="Main"><a href="/valid/">Try</a></nav>',
            "guide": '<h2 id="résult">Result</h2>',
            "valid": '<a href="/guide/#r%C3%A9sult">Link</a>',
            "invalid": '<a href="/guide/#old">Link</a>',
        }.items():
            page = self.root / "docs-site/dist" / route
            page.mkdir(parents=True)
            (page / "index.html").write_text(html)
        policy = json.loads((self.plugin / "policy.json").read_text())
        policy["plugins"][0]["manifest"] = "scripts/project_checks/plugin.json"
        model = json.loads((self.plugin / "tutorial.json").read_text())
        policy["rules"].update(model["rules"])
        policy["decisions"] = dict(
            model["decisions"],
            provider="system-one",
            endpoint=f"http://127.0.0.1:{server.server_port}/v1/systemone",
            timeout_seconds=5,
            max_retries=0,
        )
        (self.root / "policy.json").write_text(json.dumps(policy))
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            sys.stdout.write(
                self.invoke(
                    "test",
                    "cases.json",
                    "--verbose",
                    "--budget",
                    str(report.ROOT / "examples/plugins/review-budget.json5"),
                    *sys.argv[1:],
                )
            )
        finally:
            server.shutdown()

    def verify_fingerprints(self) -> None:
        def identities() -> dict[str, str]:
            output = self.invoke(
                "check",
                "--no-env-file",
                "--config",
                "scripts/project_checks/policy.json",
                "--output-format",
                "json",
                "--rule",
                "project-checks/cli-design,project-checks/option-reference",
                "target/project-checks/commands.txt",
            )
            artifact = json.loads(output)["artifacts"][0]
            if len(artifact["completed"]) != 2:
                raise ValueError(
                    "Both rules must complete before comparing fingerprints"
                )
            return artifact["evaluation_identities"]

        before = identities()
        with (self.plugin / "cli_design.py").open("a") as output:
            output.write("\n# Change the design rule alone.\n")
        after = identities()
        changed = {key for key in before if before[key] != after[key]}
        if changed != {"project-checks/cli-design"}:
            raise ValueError(f"Unexpected fingerprint changes: {changed}")


def verify_runner() -> None:
    row = {
        "completed": 1,
        "skipped": 0,
        "incomplete": 0,
        "worker_targets": {"examined": 1},
    }
    report.verify_coverage({"rule": row}, ["rule"], 1)
    for change in (
        {"skipped": 1},
        {"incomplete": 1},
        {"worker_targets": {"examined": 0}},
        {"worker_targets": None},
    ):
        try:
            report.verify_coverage({"rule": row | change}, ["rule"], 1)
        except ValueError:
            continue
        raise ValueError(f"Accepted incomplete coverage: {change}")


if __name__ == "__main__":
    verify_runner()
    with (
        TemporaryDirectory() as directory,
        HTTPServer(("127.0.0.1", 0), Decisions) as provider,
    ):
        fixture = Fixture(Path(directory))
        fixture.run_cases(provider)
        fixture.verify_fingerprints()
