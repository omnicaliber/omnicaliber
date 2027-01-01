"""Check an ordinary CLI release's guides before tagging or deploying Pages."""

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

VERSION = r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}"
MARKER = re.compile(rf"<!--\s*TODO\(release:({VERSION})\):\s*\S.+?-->")
INSTALLER = "https://github.com/omnicaliber/omnicaliber-pre-commit"


def check_availability(path: Path, source: str, version: str) -> None:
    pending = False
    for number, line in enumerate(source.splitlines(), 1):
        line = line.strip()
        if not line:
            continue
        location = f"{path}:{number}"
        if pending:
            if not re.match(r"\*\*Unreleased\.?\*\*", line):
                raise ValueError(f"{location}: expected a future feature notice")
            pending = False
        elif "TODO(release" in line:
            marker = MARKER.fullmatch(line)
            if not marker or tuple(map(int, marker[1].split("."))) <= tuple(
                map(int, version.split("."))
            ):
                raise ValueError(f"{location}: malformed or due release marker")
            pending = True
        elif re.search(r"\bunreleased\b|built from main", line, re.I) and not (
            path.name == "build-cli.md" and "try an unreleased feature" in line
        ):
            raise ValueError(f"{location}: unmarked availability notice")
    if pending:
        raise ValueError(f"{path}: missing future feature notice")


def check_tag_links(path: Path, source: str, version: str) -> None:
    """A version PR has to pass URL checks before either tag exists."""
    target = re.compile(
        r"https://(?:github\.com/omnicaliber/omnicaliber(?:-pre-commit)?/"
        r"(?:tree|blob|raw|releases/tag|releases/download|archive)"
        r"|raw\.githubusercontent\.com/omnicaliber/omnicaliber(?:-pre-commit)?)"
        r"(?:/refs/tags)?"
        rf'/v{re.escape(version)}(?=$|[/#?\s)>"\x27]|\.(?:zip|tar\.gz))'
    )
    for number, line in enumerate(source.splitlines(), 1):
        if target.search(line):
            raise ValueError(
                f"{path}:{number}: link requires unpublished tag v{version}. "
                f"Use git clone --branch v{version} --depth 1 "
                "https://github.com/omnicaliber/omnicaliber.git and a relative path, "
                "or give the installer revision as text."
            )


def check_guides(
    root: Path, version: str, installer: str, *, before_tag: bool = False
) -> None:
    site = root / "docs-site/src/content/docs"
    readme = root / "scripts/publication/README.public.md"
    if not readme.exists():
        readme = root / "README.md"
    guides = site / "how-to"
    required = {
        readme: [f"omnicaliber-worker=={version}", f"For CLI {version},"],
        guides / "python-rule.md": [
            f"omnicaliber-worker=={version}",
            f"omnicaliber-worker[msgpack]=={version}",
            f"CLI {version} and `omnicaliber-worker` {version}.",
        ],
        guides / "pre-commit.md": [
            f"rev: {installer}",
            f"hook above uses `{installer}`",
            f"second prints `omnicaliber {version}`",
            f'`"{version}"` as the value',
            f"If you want {version},",
            f"hook at version {version}.",
            f"{INSTALLER}@{installer}",
            f"omnicaliber-worker=={version}",
        ],
        guides / "github-pull-requests.md": [f'version: "{version}"'],
        site / "reference/command-line.md": [
            f"git clone --branch v{version} --depth 1 https://github.com/omnicaliber/omnicaliber.git",
            "cd omnicaliber/examples/file-sets",
        ],
    }
    paths = {readme, *site.rglob("*.md"), *site.rglob("*.mdx"), *required}
    if before_tag:
        for path in sorted(paths | {root / "README.md"}):
            check_tag_links(path, path.read_text(encoding="utf-8"), version)
    for path in sorted(paths):
        source = path.read_text(encoding="utf-8")
        check_availability(path, source, version)
        for pin in required.get(path, []):
            minimum = 2 if pin.startswith("version:") else 1
            if source.count(pin) < minimum:
                raise ValueError(f"{path}: expected {pin}")
        for line in source.splitlines():
            if path.name == "pre-commit.md" and line in {
                'dependencies = ["omnicaliber-worker==0.13.0"]',
                (
                    "To test a stale lock, start with a script that "
                    "requires `omnicaliber-worker==0.17.0`."
                ),
            }:
                continue
            for pin in re.findall(
                r"(?:omnicaliber-worker(?:\[\w+\])?==|"
                r"\b(?:For|Use|use|with) CLI )"
                r"(\d+\.\d+\.\d+(?:-rc\.\d+)?)(?!\d| or later| and earlier)",
                line,
            ):
                if pin != version:
                    raise ValueError(f"{path}: stale pin {pin}")
            if path.name in {"python-rule.md", "command-line.md"}:
                for tag in re.findall(
                    r"(?:/(?:tree|blob)/v|git clone --branch v)([^/)\s]+)", line
                ):
                    if tag != version:
                        raise ValueError(f"{path}: stale checkout {tag}")
            if path.name == "pre-commit.md":
                for revision in re.findall(r"(?:^\s*rev:\s*|pre-commit@)(\S+)", line):
                    if revision != installer and line.strip() != "rev: vVERSION":
                        raise ValueError(f"{path}: expected installer {installer}")
            if (
                path.name == "github-pull-requests.md"
                and line.strip().startswith("version:")
                and line.strip() != f'version: "{version}"'
            ):
                raise ValueError(f"{path}: expected CLI {version}")


def verified_installer(version: str, releases: list[dict]) -> str | None:
    tag = f"v{version}"
    for release in releases:
        if (
            release["tag_name"] != tag
            or release["draft"] is not False
            or not release["published_at"]
        ):
            continue
        matches = re.findall(
            rf"^Installer \[({re.escape(tag)}(?:\.\d+)?)\]"
            rf"\({re.escape(INSTALLER)}/tree/\1\)"
            r"\. Verified the CLI, worker and hook\.$",
            release["body"].replace("\r\n", "\n"),
            re.MULTILINE,
        )
        if len(matches) == 1:
            return matches[0]
    return None


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "tag", nargs="?", help="Omit to check Pages against published releases on stdin"
    )
    args = parser.parse_args()
    with Path("Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["workspace"]["package"]["version"]
    if args.tag and args.tag != f"v{version}":
        parser.error("Tag differs from workspace version")
    if re.fullmatch(rf"{VERSION}-rc\.\d+", version):
        sys.stdout.write("Candidate. Pages deployment skipped.\n")
        return
    if not re.fullmatch(VERSION, version):
        parser.error("Expected a numeric CLI version")
    installer = args.tag or verified_installer(
        version, [json.loads(line) for line in sys.stdin]
    )
    if not installer:
        sys.stdout.write(f"Pages pending publication and verification of v{version}\n")
        return
    check_guides(Path("."), version, installer, before_tag=bool(args.tag))
    if not args.tag:
        sys.stdout.write("verified\n")


if __name__ == "__main__":
    main()
