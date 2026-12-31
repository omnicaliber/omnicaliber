"""Compare CLI time to find TODO comments on pinned source files."""

import hashlib
import json
import platform
import re
import subprocess
import sys
import tarfile
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from time import perf_counter_ns

RESULTS = Path(__file__).resolve().parents[1] / "docs-site/public/benchmarks/code.json"
PROJECTS = {
    "express": ("2b40687138943154feb41dbf378b3c795db54c72", "lib", ".js"),
    "node": ("8dbf80d60e9a5bff29a0c535fd1a4112686454c9", "lib", ".js"),
    "requests": ("c184a0aa7339f34552864ca8adcd1b9b5191e9ea", "src/requests", ".py"),
    "flask": ("49943b5a94413a530761350f04e896f76e8d620e", "src/flask", ".py"),
}
RULES = {"omnicaliber": "omnicaliber/preferred-terms", "worker": "markers/todo"}
JS_RULE = "no-warning-comments"
COMMANDS = {
    **{
        tool: [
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
    "oxlint": ["--config", "ox.json", "--format", "json"],
    "eslint": [
        "--no-config-lookup",
        "--config",
        "eslint.config.mjs",
        "--no-inline-config",
        "--format",
        "json",
    ],
    "ruff": [
        "check",
        "--isolated",
        "--no-cache",
        "--select",
        "FIX002",
        "--output-format",
        "json",
    ],
}


def sources(directory: Path, project: str, expected: list[str]) -> dict[str, bytes]:
    revision, folder, suffix = PROJECTS[project]
    prefix = Path(f"{project}-{revision}") / folder
    files = {}
    with tarfile.open(directory / f"{revision}.tgz") as archive:
        for member in archive:
            path = Path(member.name)
            if not member.isfile() or path.parent != prefix or path.suffix != suffix:
                continue
            reader = archive.extractfile(member)
            if reader is None or path.name in files:
                raise ValueError(member.name)
            files[path.name] = reader.read()
    hashes = [f"{hashlib.sha256(files[n]).hexdigest()}  {n}" for n in sorted(files)]
    if not hashes or hashes != expected:
        raise ValueError(project, "Source files differ from the recorded inputs")
    return files


def configure(root: Path) -> None:
    terms = {"terms": {"TODO": "issue"}, "case_sensitive": False, "whole_words": True}
    oc = {"rules": {RULES["omnicaliber"]: {"severity": "error", "options": terms}}}
    (root / "omnicaliber.json").write_text(json.dumps(oc))
    manifest = {
        "protocol": 2,
        "id": "markers",
        "version": "1.0.0",
        "command": [
            "python3",
            str(Path(__file__).resolve().with_name("benchmark_todo_worker.py")),
        ],
        "rules": {
            "todo": {
                "guidance": "Resolve TODO comments.",
                "options_schema": {"type": "object", "additionalProperties": False},
                "requires": ["omnicaliber/fact-inputs@1"],
                "inputs": {"comments": {"capability": "omnicaliber/code-comments@1"}},
            }
        },
    }
    (root / "markers.json").write_text(json.dumps(manifest))
    worker = {
        "plugins": [{"manifest": "markers.json", "version": "1.0.0"}],
        "rules": {RULES["worker"]: {"severity": "error"}},
    }
    (root / "worker.json").write_text(json.dumps(worker))
    rules = {JS_RULE: ["error", {"terms": ["todo"], "location": "anywhere"}]}
    ox = {"categories": {"correctness": "off"}, "rules": rules}
    (root / "ox.json").write_text(json.dumps(ox))
    eslint = [{"languageOptions": {"sourceType": "commonjs"}, "rules": rules}]
    (root / "eslint.config.mjs").write_text("export default " + json.dumps(eslint))


def locations(tool: str, raw: bytes, names: list[str]) -> list[str]:
    data = json.loads(raw)
    hits = []
    if tool in RULES:
        artifacts = data["artifacts"]
        if sorted(a["path"] for a in artifacts) != names:
            raise ValueError("Missing input")
        for a in artifacts:
            if (
                a["completed"] != [RULES[tool]]
                or a["failures"]
                or a["execution_errors"]
            ):
                raise ValueError(a["path"])
            for hit in a["findings"]:
                if hit["rule_id"] != RULES[tool]:
                    raise ValueError(hit)
                fragment = hit["fragments"][0]
                line = fragment["line"]
                if tool == "worker":
                    # A comment fact can cover several adjacent lines.
                    excerpt = fragment["excerpt"]
                    matches = list(re.finditer(r"\bTODO\b", excerpt, re.IGNORECASE))
                    if len(matches) != 1:
                        raise ValueError("Ambiguous worker evidence", a["path"], line)
                    line += excerpt[: matches[0].start()].count("\n")
                hits.append(f"{a['path']}:{line}")
    elif tool == "eslint":
        if sorted(Path(a["filePath"]).name for a in data) != names:
            raise ValueError("Missing input")
        for a in data:
            for hit in a["messages"]:
                if hit["ruleId"] != JS_RULE:
                    raise ValueError(hit)
                hits.append(f"{Path(a['filePath']).name}:{hit['line']}")
    elif tool == "oxlint":
        if data["number_of_files"] != len(names) or data["number_of_rules"] != 1:
            raise ValueError("Unexpected Oxlint coverage")
        for hit in data["diagnostics"]:
            if hit["code"] != f"eslint({JS_RULE})":
                raise ValueError(hit)
            hits.append(f"{hit['filename']}:{hit['labels'][0]['span']['line']}")
    else:
        for hit in data:
            if hit["code"] != "FIX002":
                raise ValueError(hit)
            hits.append(f"{Path(hit['filename']).name}:{hit['location']['row']}")
    return sorted(hits)


def run(
    root: Path, tool: str, names: list[str], *options: str
) -> tuple[list[str], float]:
    command = [
        "omnicaliber" if tool in RULES else tool,
        *COMMANDS[tool],
        *options,
        *names,
    ]
    start = perf_counter_ns()
    result = subprocess.run(command, cwd=root, capture_output=True, timeout=90)  # noqa: S603
    ms = (perf_counter_ns() - start) / 1e6
    if result.returncode not in (0, 1) or result.stderr:
        raise ValueError(tool, result.returncode, result.stderr, result.stdout[:500])
    hits = locations(tool, result.stdout, names)
    if result.returncode != int(bool(hits)):
        raise ValueError(tool, result.returncode, hits)
    return hits, round(ms, 3)


def measure(root: Path, files: dict[str, bytes], suffix: str) -> dict:
    configure(root)
    names = sorted(files)
    tools = [*RULES, "oxlint", "eslint"] if suffix == ".js" else [*RULES, "ruff"]
    comment = "//" if suffix == ".js" else "#"
    probe = (
        f'x = "TODO"\nx = 1 {comment} TODO: fix\nx = 1 {comment} later ToDo\n'
        f"x = 1 {comment} todo(owner): fix\nx = 1 {comment} TODOs my_todo FIXME\n"
    )
    for name in names:
        (root / name).write_text(probe)
    lines = {}
    for tool in tools:
        lines[tool] = [2, 4] if tool == "ruff" else [2, 3, 4]
        expected = sorted(f"{name}:{line}" for name in names for line in lines[tool])
        if run(root, tool, names)[0] != expected:
            raise ValueError(tool, "Probe failed")
    for name, content in files.items():
        (root / name).write_bytes(content)
    findings = {tool: run(root, tool, names)[0] for tool in tools}
    if any(hits != findings["omnicaliber"] for hits in findings.values()):
        raise ValueError("Findings differ", findings)
    samples: dict[str, list[float]] = {tool: [] for tool in tools}
    for _ in range(12):
        for tool in tools:
            hits, ms = run(root, tool, names)
            if hits != findings[tool]:
                raise ValueError(tool, hits)
            samples[tool].append(ms)
        tools.append(tools.pop(0))
    return {
        "files": len(names),
        "bytes": sum(map(len, files.values())),
        "probe_lines": lines,
        "findings": findings,
        "ms": samples,
    }


def main() -> None:
    data = json.loads(RESULTS.read_text())
    if len(sys.argv) == 1:
        for project in PROJECTS:
            record = data[project]
            for tool, times in record["ms"].items():
                count = len(record["findings"][tool])
                sys.stdout.write(
                    f"{project} {tool} findings={count} {median(times):.1f} ms "
                    f"({min(times):.1f} to {max(times):.1f})\n"
                )
        return
    data["host"] = platform.platform()
    data["versions"] = {
        tool: subprocess.check_output(  # noqa: S603
            [tool, "--version"], text=True, timeout=10
        ).strip()
        for tool in ["omnicaliber", "oxlint", "eslint", "ruff", "node", "python3"]
    }
    for project, (_, _, suffix) in PROJECTS.items():
        files = sources(Path(sys.argv[1]), project, data[project]["sha256"])
        with TemporaryDirectory() as root:
            data[project].update(measure(Path(root), files, suffix))
    sys.stdout.write(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    main()
