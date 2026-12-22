"""Capture compiler-resolved documentation links for the project's Rust sources.

The code-comments example binds these declarations to source comments with the
first-party Rust grammar (`omnicaliber_syntax::rust_documentation`)."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path


def command(args: list[str]) -> bytes:
    return subprocess.check_output(args)  # noqa: S603 - fixed project commands


def sources() -> dict[str, str]:
    paths = (
        command(
            [
                "git",
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "--deduplicate",
                "-z",
                "--",
                "src/*.rs",
                "src/**/*.rs",
                "rules-unslop/src/*.rs",
                "syntax/src/*.rs",
                "rules-standard/src/*.rs",
                "rules-engineering/src/*.rs",
                "rules-contrib/src/*.rs",
                "rules-standard/src/**/*.rs",
                "rules-engineering/src/**/*.rs",
                "rules-contrib/src/**/*.rs",
                "tools/rule-codegen/src/*.rs",
                "omnicaliber-cli/src/*.rs",
            ]
        )
        .decode()
        .split("\0")
    )
    return {
        path: hashlib.sha256(Path(path).read_bytes()).hexdigest()
        for path in paths
        if path and Path(path).is_file()
    }


def compiler_span(span: dict, source: bytes) -> tuple[int, int] | None:
    lines = source.split(b"\n")
    positions = []
    for row, column in (span["begin"], span["end"]):
        if row < 1 or row > len(lines) or column < 1:
            return None
        prefix = lines[row - 1].decode()[: column - 1]
        # Rustdoc format 57 reports one-based Unicode scalar columns.
        if len(prefix) != column - 1:
            return None
        positions.append(
            sum(len(line) + 1 for line in lines[: row - 1]) + len(prefix.encode())
        )
    return positions[0], positions[1]


def rustdoc_environment() -> dict[str, str]:
    return {
        **{
            key: value
            for key, value in os.environ.items()
            if key != "CARGO_ENCODED_RUSTDOCFLAGS"
        },
        "RUSTDOCFLAGS": "-D warnings -F rustdoc::broken_intra_doc_links",
    }


def main() -> None:
    before = sources()
    metadata = json.loads(
        command(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"])
    )
    output = Path(metadata["target_directory"]) / "doc"
    compiled: dict[str, list[dict]] = {}
    contents = {path: Path(path).read_bytes() for path in before}
    for package, selector, name in [
        ("omnicaliber-core", ["--lib"], "omnicaliber_core"),
        ("rules-unslop", ["--lib"], "rules_unslop"),
        ("omnicaliber-syntax", ["--lib"], "omnicaliber_syntax"),
        ("rules-standard", ["--lib"], "rules_standard"),
        ("rules-engineering", ["--lib"], "rules_engineering"),
        ("rules-contrib", ["--lib"], "rules_contrib"),
        ("rule-codegen", ["--bin", "rule-codegen"], "rule_codegen"),
        ("omnicaliber-cli", ["--bin", "omnicaliber"], "omnicaliber"),
        ("omnicaliber-cli", ["--bin", "export-rules"], "export_rules"),
    ]:
        subprocess.run(  # noqa: S603 - pinned compiler and project packages
            [
                shutil.which("cargo") or "cargo",
                "+nightly-2026-01-22",
                "rustdoc",
                "--locked",
                "-p",
                package,
                # Wasmtime requires Rust 1.97. Keep CLI declarations available
                # to the inventory compiler without linking the execution engine.
                *(["--no-default-features"] if package == "omnicaliber-cli" else []),
                *selector,
                "--",
                "-Z",
                "unstable-options",
                "--output-format",
                "json",
                "--document-private-items",
            ],
            env=rustdoc_environment(),
            check=True,
        )
        data = json.loads((output / f"{name}.json").read_text())
        if data["format_version"] != 57 or not data["includes_private"]:
            raise ValueError(
                "unsupported Rustdoc inventory format or incomplete private coverage"
            )
        for item in data["index"].values():
            if not item.get("docs") or not item.get("span"):
                continue
            path = item["span"]["filename"]
            if path not in before:
                continue
            links = {}
            for spelling, identity in item["links"].items():
                if (
                    str(identity) not in data["index"]
                    and str(identity) not in data["paths"]
                ):
                    raise ValueError(f"Rustdoc target {identity} has no definition")
                links[spelling] = f"rustdoc/{name}/{identity}"
            span = compiler_span(item["span"], contents[path])
            if span is not None:
                compiled.setdefault(path, []).append(
                    {
                        "body": item["docs"],
                        "links": links,
                        "span": {"start": span[0], "end": span[1]},
                        "module": "module" in item["inner"],
                    }
                )
    if sources() != before:
        raise ValueError("project sources changed while Rustdoc was running")
    Path(sys.argv[1]).write_text(
        json.dumps({"sources": before, "declarations": compiled}) + "\n"
    )


if __name__ == "__main__":
    main()
