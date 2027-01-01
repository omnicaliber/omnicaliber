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
from typing import ClassVar

from project_checks import cli, cli_examples, configuration, report


class Decisions(BaseHTTPRequestHandler):
    requests: ClassVar[list[dict]] = []

    def do_POST(self) -> None:
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.requests.append(json.loads(body))
        if b"Run the check." in body:
            score = 0.95
        elif self.requests[-1]["state"] == (
            "---\ntitle: Try it\n---\n[Run](guide.md)\n```console\n"
            "$ omnicaliber check README.md\nExpect a spelling warning.\n```\n"
        ):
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

    def invoke(self, *args: str, expected_status: int = 0) -> str:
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
        if result.returncode != expected_status:
            sys.stdout.write(result.stdout)
            raise ValueError(
                f"Expected exit {expected_status}, got {result.returncode}"
            )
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
        model = json.loads((report.ROOT / "tutorial-checks.json").read_text())
        # The case suite exercises the worker on formats outside the project policy.
        policy["rules"].update(model["overrides"][0]["rules"])
        policy["decisions"] = dict(
            model["decisions"],
            provider="system-one",
            endpoint=f"http://127.0.0.1:{server.server_port}/v1/systemone",
            timeout_seconds=5,
            max_retries=0,
        )
        model["decisions"] = policy["decisions"]
        (self.root / "tutorial-checks.json").write_text(json.dumps(model))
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
            self.verify_tutorial_scope()
            self.verify_decisions()
        finally:
            server.shutdown()

    def verify_tutorial_scope(self) -> None:
        directory = self.root / report.DOCS.relative_to(report.ROOT) / "tutorials"
        directory.mkdir(parents=True)
        page = directory / "guide.md"
        table = directory / "results.csv"
        page.write_text("Run the check. Verify the output.")
        table.write_text("action,result\nRun the check.,ok\n")
        rule = "project-checks/tutorial-outcome"
        start = len(Decisions.requests)
        result = json.loads(
            self.invoke(
                "check",
                "--no-env-file",
                "--config",
                "tutorial-checks.json",
                "--budget",
                str(report.ROOT / "examples/plugins/review-budget.json5"),
                "--rule-coverage",
                "--output-format",
                "json",
                str(page.relative_to(self.root)),
                str(table.relative_to(self.root)),
            )
        )
        completed = [
            item["path"] for item in result["artifacts"] if rule in item["completed"]
        ]
        states = [request["state"] for request in Decisions.requests[start:]]
        if completed != [str(page.relative_to(self.root))] or states != [
            page.read_text()
        ]:
            raise ValueError(
                f"Expected only the Markdown tutorial, got {completed} and {states}"
            )

    def verify_decisions(self) -> None:
        rule = "project-checks/tutorial-outcome"
        page = self.root / "guide.md"
        source = "Run the check.\n"
        page.write_text(source)
        budget = self.root / "budget.json"
        prices = json.loads(
            (report.ROOT / "examples/plugins/review-budget.json5").read_text()
        )
        budget.write_text(json.dumps(prices))
        args = (
            "check",
            "--no-env-file",
            "--config",
            "policy.json",
            "--budget",
            budget.name,
            "--cache-dir",
            "cache",
            "--output-format",
            "json",
        )
        start = len(Decisions.requests)
        image = self.root / "chart.png"
        shutil.copyfile(report.ROOT / "examples/embedded-images/pie-chart.png", image)
        skipped = json.loads(self.invoke(*args, "--rule-coverage", image.name))
        if (
            skipped["rule_coverage"][rule]["skipped"] != 1
            or len(Decisions.requests) != start
        ):
            raise ValueError("Expected a skipped image without a provider call")
        self.invoke(*args, "--rule", rule, image.name, expected_status=2)
        args += ("--rule", rule, page.name)
        self.invoke(*args, "--plan")
        if len(Decisions.requests) != start:
            raise ValueError("Planning contacted the provider")

        args += ("--require-complete", rule, "--min-worker-targets", f"{rule}=1")

        def check(calls: int) -> None:
            result = json.loads(self.invoke(*args, "--rule-coverage"))
            (artifact,) = result["artifacts"]
            if artifact["path"] != page.name or not artifact["findings"]:
                raise ValueError("Expected a finding on the original tutorial")
            if result["rule_coverage"][rule]["worker_targets"]["examined"] != 1:
                raise ValueError("Expected one tutorial target for each check")
            if (
                len(Decisions.requests) != start + calls
                or Decisions.requests[-1]["state"] != source
            ):
                raise ValueError(f"Expected {calls} requests and exact tutorial text")

        check(1)
        check(1)
        source += "See [résult](guide.md).\n"
        page.write_text(source)
        check(2)
        worker = self.plugin / "tutorial_outcome.py"
        worker.write_text(worker.read_text().replace("observable", "visible"))
        check(3)

        budget.write_text(json.dumps(prices | {"budget_usd": 0}))
        page.write_text(source + "Another step.")
        result = json.loads(
            self.invoke(
                *args,
                "--rule-coverage",
                "--accounting-report",
                "ledger.json",
                expected_status=2,
            )
        )
        ledger = json.loads((self.root / "ledger.json").read_text())
        if (
            len(Decisions.requests) != start + 3
            or ledger["budget_skipped"] != 1
            or result["rule_coverage"][rule]["incomplete"] != 1
        ):
            raise ValueError("Expected one incomplete check without a provider call")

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


def verify_runner(directory: Path) -> None:
    inventory = directory / "inventory.txt"
    inventory.write_text("")
    if report.check(["cli-design"], [inventory]) != 2:
        raise ValueError("An empty inventory must fail the worker target minimum")
    inventory.write_text(json.dumps({"command": "check", "about": "Check files."}))
    if report.check(["cli-design"], [inventory]):
        raise ValueError("The worker must complete and report one command")


if __name__ == "__main__":
    with TemporaryDirectory(dir=report.ROOT / "target") as inputs:
        verify_runner(Path(inputs))
    with (
        TemporaryDirectory() as directory,
        HTTPServer(("127.0.0.1", 0), Decisions) as provider,
    ):
        fixture = Fixture(Path(directory))
        fixture.run_cases(provider)
        fixture.verify_fingerprints()
