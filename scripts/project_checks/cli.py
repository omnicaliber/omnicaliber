"""Collect literal example arguments and query the project's Clap parser."""

import json
import os
import subprocess

from project_checks.cli_examples import commands
from project_checks.configuration import configs, validate
from project_checks.fences import fences
from project_checks.paths import DATA, DOCS, ROOT


def inspect_cli(arguments: list[list[str]]) -> dict:
    DATA.mkdir(exist_ok=True, parents=True)
    path = DATA / "arguments.json"
    path.write_text(json.dumps(arguments))
    result = subprocess.run(
        [  # noqa: S607
            "cargo",
            "test",
            "--quiet",
            "--locked",
            "-p",
            "omnicaliber-cli",
            "--bin",
            "omnicaliber",
            "project_checks::inspect_examples",
            "--",
            "--ignored",
            "--nocapture",
        ],
        env={**os.environ, "OMNICALIBER_EXAMPLES": str(path)},
        check=True,
        stdout=subprocess.PIPE,
        text=True,
        timeout=900,
    )
    return json.loads(
        next(
            line.removeprefix("PROJECT_CHECKS ")
            for line in result.stdout.splitlines()
            if line.startswith("PROJECT_CHECKS ")
        )
    )


def prepare() -> list[str]:
    rows = inspect_cli([])["rows"]
    help_text = "\n".join(row["help"] for row in rows if "name" not in row)
    pages = sorted(DOCS.rglob("*.md")) + sorted(DOCS.rglob("*.mdx"))
    blocks = [block for page in pages for _, block in configs(page.read_text())]
    if not blocks:
        raise ValueError("Expected complete configuration examples")
    (DATA / "configs.json").write_text(
        json.dumps(dict(zip(blocks, validate(blocks), strict=True)))
    )
    skipped = []
    examples = []
    for page in [*pages, DATA / "help.txt"]:
        help_page = page == DATA / "help.txt"
        source = help_text if help_page else page.read_text()
        if not help_page:
            for offset, _ in fences(source, {"json5"}):
                line = source.count(chr(10), 0, offset) + 1
                skipped.append(f"{page.relative_to(ROOT)}:{line} JSON5 fence")
        for offset, args in commands(source, help_page):
            if args:
                examples.append(args)
            else:
                line = source.count(chr(10), 0, offset) + 1
                skipped.append(
                    f"{page.relative_to(ROOT)}:{line} unsupported shell syntax"
                )
    if not rows or not examples:
        raise ValueError("Expected public commands and shell examples")
    parsed = inspect_cli(examples)["errors"]
    (DATA / "parsed.json").write_text(
        json.dumps(
            {
                json.dumps(args): error
                for args, error in zip(examples, parsed, strict=True)
            }
        )
    )
    (DATA / "help.txt").write_text(help_text)
    (DATA / "commands.txt").write_text("".join(json.dumps(row) + "\n" for row in rows))
    return skipped
