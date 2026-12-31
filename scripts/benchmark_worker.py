"""Estimate time per additional file with one worker per CLI invocation."""

import hashlib
import json
import math
import platform
import subprocess
import sys
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from time import perf_counter_ns

import benchmark_code as code
import benchmark_heading as heading

RESULTS = code.RESULTS.with_name("worker.json")
TRIALS = 8


def instrument(root: Path, study: str) -> Path:
    """Mark entry into the worker after imports, before processing requests."""
    if study == "code":
        manifest = root / "markers.json"
        plugin = json.loads(manifest.read_text())
        source = Path(plugin["command"][1])
        worker = root / "scripts" / source.name
        worker.parent.mkdir()
        (root / "python").symlink_to(
            source.parents[1] / "python", target_is_directory=True
        )
        worker.write_bytes(source.read_bytes())
        plugin["command"][1] = str(worker)
        manifest.write_text(json.dumps(plugin))
    else:
        worker = root / "facts.py"
    start = 'if __name__ == "__main__":'
    text = worker.read_text()
    if text.count(start) != 1:
        raise ValueError("Worker entry point changed")
    hook = """
    import time
    ready = time.perf_counter_ns()
    with open("starts", "a") as log:
        print(ready, file=log)
"""
    worker.write_text(text.replace(start, start + hook))
    return worker


def measure(root: Path, study: str, files: dict[str, bytes], hits: list[str]) -> dict:
    suite = code if study == "code" else heading
    suite.configure(root)
    worker = instrument(root, study)
    marker = root / "starts"
    copies = math.ceil(100 / len(files))
    names = []
    expected = []
    for i in range(2 * copies):
        prefix = f"copy{i:03}-"
        for name in sorted(files):
            (root / (prefix + name)).write_bytes(files[name])
            names.append(prefix + name)
        expected.extend(prefix + hit for hit in hits)
    batch = copies * len(files)
    times: dict[str, list[list[float]]] = {"omnicaliber": [], "worker": []}
    startup = []
    for trial in range(-1, TRIALS):
        tools = list(times)
        if trial % 2:
            tools.reverse()
        for tool in tools:
            pair = []
            for size in [2, 1] if trial % 4 >= 2 else [1, 2]:
                marker.unlink(missing_ok=True)
                found, ms = suite.run(root, tool, names[: size * batch], "--jobs", "1")
                if found != expected[: size * copies * len(hits)]:
                    raise ValueError(study, tool, "Findings changed", found)
                starts = len(marker.read_text().splitlines()) if marker.exists() else 0
                if starts != int(tool == "worker"):
                    raise ValueError(tool, "Unexpected process count", starts)
                pair.append(round(ms, 3))
            if trial >= 0:
                times[tool].append(pair[::-1] if trial % 4 >= 2 else pair)
        marker.unlink(missing_ok=True)
        before = perf_counter_ns()
        subprocess.run(  # noqa: S603
            ["python3", str(worker)],  # noqa: S607
            input=b"",
            cwd=root,
            timeout=10,
            check=True,
        )
        if trial >= 0:
            startup.append(round((int(marker.read_text()) - before) / 1e6, 3))
    return {
        "batch_files": batch,
        "copies": copies,
        "standalone_ms": startup,
        "pairs_ms": times,
    }


def record(directory: Path) -> dict:
    data: dict = {
        "host": platform.platform(),
        "versions": {
            tool: subprocess.check_output(  # noqa: S603
                [tool, "--version"], text=True, timeout=10
            ).strip()
            for tool in ("omnicaliber", "python3")
        },
        "projects": {},
    }
    for study, suite in (("code", code), ("heading", heading)):
        saved = json.loads(suite.RESULTS.read_text())
        for project in suite.PROJECTS:
            original = saved[project]
            if study == "code":
                files = code.sources(directory, project, original["sha256"])
            else:
                revision, folder = heading.PROJECTS[project]
                files = heading.sources(
                    directory / f"{revision}.tgz", f"{project}-{revision}/{folder}"
                )
                hashes = [
                    f"{hashlib.sha256(files[n]).hexdigest()}  {n}"
                    for n in sorted(files)
                ]
                if hashes != original["sha256"]:
                    raise ValueError("Heading corpus changed")
            with TemporaryDirectory() as root:
                key = f"{study}-{project}"
                sys.stderr.write(f"Checking {key}\n")
                data["projects"][key] = measure(
                    Path(root), study, files, original["findings"]["omnicaliber"]
                )
    return data


def report(data: dict) -> None:
    for name, row in data["projects"].items():
        deltas = {
            tool: [(large - small) / row["batch_files"] for small, large in pairs]
            for tool, pairs in row["pairs_ms"].items()
        }
        gaps = [
            w - n for w, n in zip(deltas["worker"], deltas["omnicaliber"], strict=True)
        ]
        sys.stdout.write(
            f"{name} {row['batch_files']} files, "
            f"standalone {median(row['standalone_ms']):.1f} ms, "
            f"native {median(deltas['omnicaliber']):.3f}, "
            f"worker {median(deltas['worker']):.3f}, "
            f"paired difference {median(gaps):.3f} "
            f"({min(gaps):.3f} to {max(gaps):.3f}) ms/file\n"
        )


if __name__ == "__main__":
    if len(sys.argv) == 1:
        report(json.loads(RESULTS.read_text()))
    else:
        sys.stdout.write(json.dumps(record(Path(sys.argv[1])), indent=2) + "\n")
