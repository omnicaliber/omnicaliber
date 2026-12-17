"""Time fresh distribution CLI processes. See the sandbox README for the timing probe."""

import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

import test_cli


def measure(cli: Path, fixture: test_cli.Replay) -> None:
    test_cli.CLI = cli
    fixture.setUp()
    fixture.invoke(0, "plugin", "fetch", "--locked", "--from", str(fixture.assets))
    (fixture.host / "gh").unlink()
    env = dict(os.environ, OMNICALIBER_PLUGIN_POLICY=str(fixture.policy))
    command = [cli, "check", "--output-format", "json", "sample.notes"]
    repeats = []
    print("run startup_ms compile_ms total_ms")
    for index in range(6):
        start = time.time_ns()
        result = subprocess.run(
            command, cwd=fixture.project, env=env, capture_output=True, timeout=270
        )
        total = time.time_ns() - start
        fixture.assertEqual(result.returncode, 1, result.stderr)
        report = json.loads(result.stdout)
        fixture.assertEqual(report["component"]["verification"], "verified")
        if index == 0:
            first = report["artifacts"]
        fixture.assertEqual(report["artifacts"], first)
        lines = [s for s in result.stderr.splitlines() if s.startswith(b"bench ")]
        fixture.assertEqual(len(lines), 1, "build with the README timing probe")
        _, ready, elapsed = lines[0].split()
        compile_ns = int(elapsed)
        startup = int(ready) - start - compile_ns
        sample = (startup / 1e6, compile_ns / 1e6, total / 1e6)
        print(index, *sample, flush=True)
        if index:
            repeats.append(sample)
    print("median", *map(statistics.median, zip(*repeats, strict=True)))


if __name__ == "__main__":
    replay = test_cli.Replay()
    try:
        measure(Path(sys.argv[1]).resolve(), replay)
    finally:
        replay.doCleanups()
