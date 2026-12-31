"""Compare skipped Markdown heading levels on pinned local source archives."""

import hashlib
import json
import platform
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from time import perf_counter_ns

PROJECTS = {
    "book": ("0dc9b6b273e51160f839868c1b8287a4e4221cec", "src"),
    "node": ("8dbf80d60e9a5bff29a0c535fd1a4112686454c9", "doc/api"),
}
RULES = {
    "omnicaliber": "omnicaliber/heading-increment",
    "worker": "facts/heading-increment",
}
ROOT = Path(__file__).resolve().parents[1]
PLUGINS = ROOT / "examples/plugins"
RESULTS = ROOT / "docs-site/public/benchmarks/heading.json"
COMMANDS = {
    **{
        tool: [
            "omnicaliber",
            "check",
            "--no-env-file",
            "--no-cache",
            "--config",
            f"{tool}.json",
            "--rule",
            rule,
            "--output-format",
            "json",
        ]
        for tool, rule in RULES.items()
    },
    "rumdl": [
        "rumdl",
        "check",
        "--no-cache",
        "--no-config",
        "--enable",
        "MD001",
        "--output-format",
        "json",
    ],
    "markdownlint": [
        "markdownlint",
        "--json",
        "--config",
        "md.json",
        "--configPointer",
        "/benchmark",
    ],
}


def sources(archive: Path, prefix: str) -> dict[str, bytes]:
    files = {}
    with tarfile.open(archive) as stream:
        for member in stream:
            path = Path(member.name)
            if (
                not member.isfile()
                or path.parent != Path(prefix)
                or path.suffix != ".md"
            ):
                continue
            reader = stream.extractfile(member)
            if reader is None or path.name in files:
                raise ValueError(member.name)
            data = reader.read()
            if not data.startswith((b"---", b"+++")):
                files[path.name] = data
    if not files:
        raise ValueError(archive)
    return files


def locations(tool: str, raw: bytes, names: list[str]) -> list[str]:
    if tool in RULES:
        artifacts = json.loads(raw)["artifacts"]
        if sorted(a["path"] for a in artifacts) != names:
            raise ValueError("Incomplete file list")
        hits = []
        for a in artifacts:
            if (
                a["completed"] != [RULES[tool]]
                or a["failures"]
                or a["execution_errors"]
            ):
                raise ValueError(a["path"])
            for finding in a["findings"]:
                if finding["rule_id"] != RULES[tool]:
                    raise ValueError(finding)
                hits.append(f"{a['path']}:{finding['fragments'][0]['line']}")
        return sorted(hits)
    if tool == "rumdl":
        rows = json.loads(raw)
        if any(row["rule"] != "MD001" for row in rows):
            raise ValueError(raw)
        return sorted(f"{row['file']}:{row['line']}" for row in rows)
    rows = json.loads(raw or b"[]")
    if any(row["ruleNames"][0] != "MD001" for row in rows):
        raise ValueError(raw)
    return sorted(f"{row['fileName']}:{row['lineNumber']}" for row in rows)


def run(
    root: Path, tool: str, names: list[str], *options: str
) -> tuple[list[str], float]:
    command = [*COMMANDS[tool], *options, *names]
    start = perf_counter_ns()
    result = subprocess.run(command, cwd=root, capture_output=True, timeout=90)  # noqa: S603
    elapsed = (perf_counter_ns() - start) / 1e6
    raw, errors = result.stdout, result.stderr
    if tool == "markdownlint":
        raw, errors = errors, raw
    if errors or result.returncode not in (0, 1):
        raise ValueError(tool, result.returncode, errors, raw[:500])
    hits = locations(tool, raw, names)
    if result.returncode != int(bool(hits)):
        raise ValueError(tool, result.returncode, hits)
    return hits, elapsed


def configure(root: Path) -> None:
    for file in ("facts.py", "facts.json"):
        shutil.copyfile(PLUGINS / file, root / file)
    for tool, rule in RULES.items():
        config: dict = {"rules": {rule: {"severity": "error"}}}
        if tool == "worker":
            config["plugins"] = [{"manifest": "facts.json", "version": "1.0.0"}]
        (root / f"{tool}.json").write_text(json.dumps(config))
    (root / "md.json").write_text(
        json.dumps(
            {"benchmark": {"default": False, "MD001": {"front_matter_title": ""}}}
        )
    )


def startup(root: Path, names: list[str], expected: list[str]) -> dict:
    """Count actual starts, then time separate launches up to the input loop."""
    worker = root / "facts.py"
    loop = "    for line in sys.stdin:"
    source = worker.read_text()
    if source.count(loop) != 1:
        raise ValueError("Cannot locate the worker input loop")
    hook = """    import time
    ready = time.perf_counter_ns()
    with open(__file__ + ".starts", "a") as log:
        print(ready, file=log)
"""
    marker = root / "facts.py.starts"
    worker.write_text(source.replace(loop, hook + loop))
    counts = []
    serial = []
    times = []
    for _ in range(8):
        marker.unlink(missing_ok=True)
        hits, _ = run(root, "worker", names)
        if hits != expected:
            raise ValueError("Probe changed findings", hits)
        counts.append(len(marker.read_text().splitlines()))
        marker.unlink()
        start = perf_counter_ns()
        subprocess.run(
            ["python3", "./facts.py"],  # noqa: S607
            cwd=root,
            input=b"",
            check=True,
            timeout=10,
        )
        times.append(round((int(marker.read_text()) - start) / 1e6, 3))
    for _ in range(8):
        marker.unlink(missing_ok=True)
        hits, _ = run(root, "worker", names, "--jobs", "1")
        if hits != expected:
            raise ValueError("Serial probe changed findings", hits)
        serial.append(len(marker.read_text().splitlines()))
    return {
        "starts_per_check": counts,
        "standalone_ready_ms": times,
        "starts_jobs_1": serial,
    }


def measure(root: Path, files: dict[str, bytes]) -> dict:
    names = sorted(files)
    configure(root)
    for name in names:
        (root / name).write_text("### First\n\n# Top\n\n### Skip\n\n#### Next\n")
    probe = {}
    for tool in COMMANDS:
        lines = [5, 7] if tool == "rumdl" else [5]
        if run(root, tool, names)[0] != sorted(
            f"{name}:{line}" for name in names for line in lines
        ):
            raise ValueError(tool, "Failed file coverage probe")
        probe[tool] = lines
    for name, data in files.items():
        (root / name).write_bytes(data)
    findings = {tool: run(root, tool, names)[0] for tool in COMMANDS}
    if any(hits != findings["omnicaliber"] for hits in findings.values()):
        raise ValueError("Heading locations disagree", findings)
    samples: dict[str, list[float]] = {tool: [] for tool in COMMANDS}
    tools = list(COMMANDS)
    for _ in range(8):
        for tool in tools:
            hits, elapsed = run(root, tool, names)
            if hits != findings[tool]:
                raise ValueError(tool, hits)
            samples[tool].append(round(elapsed, 3))
        tools.append(tools.pop(0))
    return {
        "probe_lines": probe,
        "files": len(names),
        "bytes": sum(map(len, files.values())),
        "findings": findings,
        "ms": samples,
        "startup": startup(root, names, findings["worker"]),
    }


def main() -> None:
    saved = json.loads(RESULTS.read_text())
    if len(sys.argv) == 1:
        data = saved
        for project in PROJECTS:
            findings = data[project]["findings"]
            if any(findings[t] != findings["omnicaliber"] for t in COMMANDS):
                sys.stdout.write(f"{project} findings differ: {findings}\n")
            for tool, times in data[project]["ms"].items():
                hits = data[project]["findings"][tool]
                sys.stdout.write(
                    f"{project} {tool} findings={len(hits)} {median(times):.1f} ms "
                    f"({min(times):.1f} to {max(times):.1f})\n"
                )
            probe = data[project]["startup"]
            ready = median(probe["standalone_ready_ms"])
            counts = probe["starts_per_check"]
            sys.stdout.write(
                f"{project} starts={counts}, jobs=1 {probe['starts_jobs_1']}, "
                f"standalone {ready:.1f} ms\n"
            )
        return
    data = {
        "host": platform.platform(),
        "versions": {
            tool: subprocess.check_output(  # noqa: S603
                [tool, "--version"], text=True, timeout=10
            ).strip()
            for tool in ["omnicaliber", "rumdl", "markdownlint", "node", "python3"]
        },
    }
    for project, (revision, directory) in PROJECTS.items():
        archive = Path(sys.argv[1]) / f"{revision}.tgz"
        files = sources(archive, f"{project}-{revision}/{directory}")
        hashes = [
            f"{hashlib.sha256(files[name]).hexdigest()}  {name}"
            for name in sorted(files)
        ]
        if hashes != saved[project]["sha256"]:
            raise ValueError(project, "Files differ from the recorded corpus")
        with TemporaryDirectory() as root:
            data[project] = {
                "sha256": hashes,
                **measure(Path(root), files),
            }
    sys.stdout.write(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    main()
