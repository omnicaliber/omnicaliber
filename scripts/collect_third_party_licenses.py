"""Collect the license texts of every third-party crate linked into a package.

A crate's main license file is not enough. Some crates embed fonts, character
maps, or Unicode tables under other licenses and keep those texts in
subdirectories, so this copies every license, copyright, and notice file that a
crate ships, except those for its tests and examples.

It fails when a license is not in ACCEPTED, or when a crate ships no text and
nothing below supplies one. Terms that appear only in source-code comments are
not found automatically; SOURCE_NOTICES lists the known ones.

The list covers every release platform, so all archives carry the same file.
Procedural macros and build scripts run only at build time and are left out.
"""

import argparse
import json
import re
import subprocess
import sys
from collections import defaultdict
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SUPPLIED = Path(__file__).with_name("third_party_licenses")

TARGETS = (
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
)

# Permissive licenses whose only duty for a binary is to pass on the notices.
# Review a license's terms before you add it.
ACCEPTED = frozenset(
    {
        "0BSD",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "BSL-1.0",
        "CC0-1.0",
        "CDLA-Permissive-2.0",
        "ISC",
        "MIT",
        "MIT-0",
        "Unicode-3.0",
        "Unlicense",
        "Zlib",
    }
)

# Crates that omit their license file, with the text from the repository commit
# that each was published from. Crates that offer Apache-2.0 need no entry: its
# text names no copyright holder, so the standard text serves.
SUPPLIED_TEXTS = {
    "alloc-stdlib": "alloc-stdlib.txt",
    "jsonschema-regex": "jsonschema.txt",
    "jsonschema-value": "jsonschema.txt",
    # oxc-project/oxc at 69b2dfc1810e6ad9d5508ae9a20bc773ba5aa18d
    "oxc_allocator": "oxc.txt",
    "oxc_ast": "oxc.txt",
    "oxc_ast_visit": "oxc.txt",
    "oxc_data_structures": "oxc.txt",
    "oxc_diagnostics": "oxc.txt",
    "oxc_ecmascript": "oxc.txt",
    "oxc_estree": "oxc.txt",
    "oxc_parser": "oxc.txt",
    "oxc_regular_expression": "oxc.txt",
    "oxc_span": "oxc.txt",
    "oxc_str": "oxc.txt",
    "oxc_syntax": "oxc.txt",
    "uuid-simd": "simd.txt",
    "vsimd": "simd.txt",
    # bytecodealliance/wasmtime has identical LICENSE files at
    # 32656dc4873fcec5c8662aa937bd01acda3b2e85 and
    # af889753ac9218cb98eb0ed3ffd5e26ee8650c3e.
    "cranelift-assembler-x64": "wasmtime.txt",
    "cranelift-bitset": "wasmtime.txt",
    "pulley-interpreter": "wasmtime.txt",
    "wasmtime-internal-component-util": "wasmtime.txt",
    "wasmtime-internal-core": "wasmtime.txt",
    "wasmtime-internal-jit-icache-coherence": "wasmtime.txt",
    "wasmtime-wasi-io": "wasmtime.txt",
}

# Notices that appear only in a source file's leading comment, with a phrase that
# the comment must contain.
SOURCE_NOTICES = {
    "image": ("src/codecs/jpeg/transform.rs", "Independent JPEG Group"),
}

# License files for material that the crate's code does not embed.
UNUSED_FILES = {("petgraph", "assets/images/LICENSE.md")}  # The project's logo.

# A phrase that identifies each license's text, in lower case.
LICENSE_PHRASES = {
    "0BSD": "permission to use, copy, modify, and/or distribute this software",
    "Apache-2.0": "apache license version 2.0, january 2004",
    "Apache-2.0 WITH LLVM-exception": "llvm exceptions to the apache 2.0 license",
    "BSD-2-Clause": "redistribution and use in source and binary forms",
    "BSD-3-Clause": "endorse or promote products derived from this software",
    "BSL-1.0": "boost software license - version 1.0",
    "CC0-1.0": "cc0 1.0 universal",
    "CDLA-Permissive-2.0": "community data license agreement - permissive",
    "ISC": "permission to use, copy, modify, and/or distribute this software",
    "MIT": "permission is hereby granted, free of charge, to any person",
    "MIT-0": "permission is hereby granted, free of charge, to any person",
    "Unicode-3.0": "unicode license v3",
    "Unlicense": "this is free and unencumbered software",
    "Zlib": "this software is provided 'as-is', without any express or implied",
}

LICENSE_NAME = re.compile(r"licen[sc]e|copying|copyright|notice", re.IGNORECASE)
# Not a list of text suffixes, because names such as LICENSE.BSD-3-Clause exist.
CODE_SUFFIXES = {
    *(".c", ".h", ".js", ".json", ".py", ".rs", ".sh", ".toml", ".ts", ".yaml", ".yml"),
}
NOT_LINKED = {".github", "benches", "examples", "fuzz", "test", "tests"}
RULE = "=" * 78


@dataclass(frozen=True, order=True)
class Crate:
    name: str
    version: str
    license: str
    repository: str
    directory: Path

    def __str__(self) -> str:
        return f"{self.name} {self.version}"


class LicenseError(Exception):
    """A crate whose notices cannot be collected without a review."""


def accepts(expression: str, accepted: frozenset[str] = ACCEPTED) -> bool:
    """Whether an SPDX expression can be met with accepted licenses alone."""
    # Older crates write "MIT/Apache-2.0" for OR.
    tokens = re.findall(r"[()]|[^\s()]+", expression.replace("/", " OR "))

    def take() -> str:
        if not tokens:
            raise LicenseError(f"Cannot parse license expression {expression!r}")
        return tokens.pop(0)

    def operand() -> bool:
        name = take()
        if name == "(":
            result = either()
            if take() != ")":
                raise LicenseError(f"Cannot parse license expression {expression!r}")
            return result
        if tokens and tokens[0] == "WITH":
            name = f"{name} {take()} {take()}"
        return name in accepted

    def both() -> bool:
        result = operand()
        while tokens and tokens[0] == "AND":
            take()
            result = operand() and result
        return result

    def either() -> bool:
        result = both()
        while tokens and tokens[0] == "OR":
            take()
            result = both() or result
        return result

    result = either()
    if tokens:
        raise LicenseError(f"Cannot parse license expression {expression!r}")
    return result


def recognized(texts: Iterable[str]) -> frozenset[str]:
    """The licenses whose texts appear among these."""
    joined = " ".join(" ".join(texts).lower().split())
    return frozenset(name for name, words in LICENSE_PHRASES.items() if words in joined)


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace").strip()


def source_notice(crate: Crate, name: str, phrase: str) -> str:
    """The leading block comment of a crate's source file."""
    path = crate.directory / name
    source = read(path) if path.is_file() else ""
    comment = re.match(r"/\*(.*?)\*/", source, re.DOTALL)
    if comment is None or phrase not in comment[1]:
        raise LicenseError(f"{crate}: {name} no longer starts with its notice")
    return comment[1].strip()


def cargo(*arguments: str) -> str:
    return subprocess.run(  # noqa: S603
        ["cargo", *arguments],  # noqa: S607
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout


def linked_crates(package: str) -> list[Crate]:
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    linked = set()
    for target in TARGETS:
        tree = cargo(
            *("tree", "--locked", "--package", package, "--target", target),
            *("--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"),
        )
        for line in filter(None, tree.splitlines()):
            name, version = line.split()[:2]
            linked.add((name, version.removeprefix("v")))
    crates = []
    for key in linked:
        found = packages[key]
        # Workspace crates have no source; the project's own LICENSE covers them.
        if found["source"] is not None:
            crates.append(
                Crate(
                    name=found["name"],
                    version=found["version"],
                    license=found["license"] or "",
                    repository=found["repository"] or "",
                    directory=Path(found["manifest_path"]).parent,
                )
            )
    return sorted(crates)


def license_texts(crate: Crate) -> list[str]:
    """Every distinct license text for a crate, or an error if there is none."""
    if not crate.license or not accepts(crate.license):
        raise LicenseError(
            f"{crate}: license {crate.license or 'not declared'!r} is not accepted"
        )
    files = [
        path
        for path in sorted(crate.directory.rglob("*"))
        # Match directories too: some crates keep texts in licenses/<author>.
        if LICENSE_NAME.search(str(path.relative_to(crate.directory)))
        and path.suffix.lower() not in CODE_SUFFIXES
        and NOT_LINKED.isdisjoint(path.relative_to(crate.directory).parts[:-1])
        and (crate.name, path.relative_to(crate.directory).as_posix())
        not in UNUSED_FILES
        and path.is_file()
    ]
    own = [
        path
        for path in files
        if path.parent == crate.directory
        or (
            path.parent.parent == crate.directory
            and LICENSE_NAME.search(path.parent.name)
        )
    ]
    # Texts elsewhere cover embedded material, so they prove nothing here.
    if not accepts(crate.license, recognized(map(read, own))):
        if crate.name in SUPPLIED_TEXTS:
            files.append(SUPPLIED / SUPPLIED_TEXTS[crate.name])
        elif accepts(crate.license, frozenset({"Apache-2.0"})):
            files.append(ROOT / "LICENSE")
        else:
            raise LicenseError(
                f"{crate}: its files lack the text for {crate.license}. Copy it from "
                f"{crate.repository} to {SUPPLIED.name}/ and add it to SUPPLIED_TEXTS."
            )
    texts = list(map(read, files))
    if crate.name in SOURCE_NOTICES:
        texts.append(source_notice(crate, *SOURCE_NOTICES[crate.name]))
    return list(dict.fromkeys(filter(None, texts)))


def render(package: str, crates: list[Crate]) -> str:
    users: defaultdict[str, list[Crate]] = defaultdict(list)
    problems = []
    for crate in crates:
        try:
            for text in license_texts(crate):
                users[text].append(crate)
        except LicenseError as error:
            problems.append(str(error))
    if problems:
        raise LicenseError("\n".join(problems))
    lines = [
        f"Third-party software in {package}",
        "",
        "This program contains the Rust crates listed below. Their license,",
        "copyright, and notice texts follow. Where a crate offers a choice of",
        "licenses, every text that it ships is included.",
        "",
        *(
            # The IJG terms require this exact statement.
            [
                "This software is based in part on the work of the Independent JPEG",
                "Group.",
                "",
            ]
            if any(crate.name == "image" for crate in crates)
            else []
        ),
        *(f"{crate} ({crate.license}) {crate.repository}".rstrip() for crate in crates),
    ]
    for text, sharing in users.items():
        lines += ["", RULE, *map(str, sharing), RULE, "", text]
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Collect third-party license texts.")
    parser.add_argument("--package", default="omnicaliber-cli")
    parser.add_argument("--output", type=Path, help="omit to check without writing")
    arguments = parser.parse_args()
    crates = linked_crates(arguments.package)
    try:
        notices = render(arguments.package, crates)
    except LicenseError as error:
        sys.stderr.write(f"{error}\n")
        return 1
    if arguments.output:
        arguments.output.write_text(notices, encoding="utf-8", newline="\n")
    sys.stdout.write(f"Collected license texts for {len(crates)} third-party crates\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
