"""Capture compiler-resolved documentation links for the project's Rust sources."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

from extractor import COMMENT_TYPES, extract, parser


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
                "rules-standard/src/*.rs",
                "rules-standard/src/**/*.rs",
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


def normalize(body: str) -> str:
    lines = []
    blank = False
    for line in body.strip().splitlines():
        if line.strip() or not blank:
            lines.append(line)
        blank = not line.strip()
    return "\n".join(lines)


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


def bind_documents(source: bytes, compiled: list[dict]) -> list[dict]:
    extraction = extract(source.decode(), "rust")
    if extraction["errors"]:
        raise ValueError("source parse failed while binding Rustdoc declarations")
    tree = parser("rust").parse(source)
    bound = []
    for comment in extraction["comments"]:
        if not comment["documentation"]:
            continue
        start, end = comment["span"]["start"], comment["span"]["end"]
        node = tree.root_node.named_descendant_for_byte_range(start, start + 1)
        while node is not None and node.type not in COMMENT_TYPES:
            node = node.parent
        if node is None:
            continue
        inner = source[start:end].startswith((b"//!", b"/*!"))
        file_docs = (
            inner and node.parent is not None and node.parent.type == "source_file"
        )
        if inner:
            owner = node.parent
            if owner is not None and owner.type == "declaration_list":
                owner = owner.parent
            if owner is None or owner.type not in {"source_file", "mod_item"}:
                continue
        else:
            owner = node.next_named_sibling
            while owner is not None and owner.type in COMMENT_TYPES | {
                "attribute_item"
            }:
                owner = owner.next_named_sibling
            if owner is None:
                continue
        body = "\n".join(fragment["text"] for fragment in comment["fragments"])
        matches = []
        for document in compiled:
            first, last = document["span"]
            owns = (
                document["module"] and first == 0 and not source[last:].strip()
                if file_docs
                else (first, last) == (owner.start_byte, owner.end_byte)
            )
            if owns and normalize(document["body"]) == normalize(body):
                matches.append(document)
        if len(matches) == 1:
            document = matches[0]
            bound.append(
                {
                    "body": document["body"],
                    "links": document["links"],
                    "comment": {"start": start, "end": end},
                    "declaration": {
                        "start": document["span"][0],
                        "end": document["span"][1],
                    },
                }
            )
    return bound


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
        ("rules-standard", ["--lib"], "rules_standard"),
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
                        "span": span,
                        "module": "module" in item["inner"],
                    }
                )
    documents = {
        path: bind_documents(source, compiled.get(path, []))
        for path, source in contents.items()
    }
    if sources() != before:
        raise ValueError("project sources changed while Rustdoc was running")
    Path(sys.argv[1]).write_text(
        json.dumps({"sources": before, "documents": documents}) + "\n"
    )


if __name__ == "__main__":
    main()
