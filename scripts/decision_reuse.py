"""Compare local, CI snapshot and shared decision reuse on a private trace set."""

import argparse
import json
import math
import sys
from collections import Counter, defaultdict
from enum import IntEnum
from pathlib import Path
from typing import Any

Row = dict[str, Any]
Entry = tuple[int, int]
SECOND = 1_000_000
WEEK = 7 * 86400 * SECOND


class Event(IntEnum):
    # Equal timestamps give the reader no evidence of an earlier publication.
    OPEN = 0
    LOOKUP = 1
    WRITE = 2
    CAPTURE = 3
    PUBLISH = 4


def require(valid: bool) -> None:
    if not valid:
        raise ValueError("invalid decision study")


def number(value: object) -> bool:
    return type(value) is int and value >= 0


def load(path: Path) -> tuple[Row, list[Row]]:
    with path.open(encoding="utf-8") as stream:
        header = json.loads(next(stream))
        require(header["version"] == 2 and number(header["start"]))
        require(number(header["ttl"]) and 0 < header["ttl"] <= 31536000)
        requests: dict[int, Row] = {}
        for line in stream:
            row = json.loads(line)
            rid = row["id"]
            require(number(rid))
            if "start" in row:
                require(rid not in requests and number(row["start"]))
                require(set(row) == {"id", "start", "key", "sharing", "document"})
                require(
                    row["start"] >= header["start"]
                    and row["sharing"] in ("none", "remote_only", "snapshot_and_remote")
                )
                require(
                    all(isinstance(row[k], str) and row[k] for k in ("key", "document"))
                )
                requests[rid] = row
            else:
                request = requests[rid]
                require(
                    set(row) == {"id", "end", "outcome", "usd"} and "end" not in request
                )
                require(number(row["end"]) and row["end"] >= request["start"])
                require(row["outcome"] in ("write", "hit", "failure"))
                cost = row["usd"]
                require(
                    cost is None
                    or (
                        type(cost) in (int, float) and math.isfinite(cost) and cost >= 0
                    )
                )
                request.update(row)
        require(bool(requests))
        # Only a recorded hit can have joined a pending fetch. Two concurrent
        # writes remain two misses, even when their keys match.
        pending: dict[str, int] = {}
        for request in sorted(requests.values(), key=lambda r: r["start"]):
            key = request["key"]
            if request.get("outcome") == "write":
                pending[key] = max(pending.get(key, 0), request["end"])
            elif (
                request.get("outcome") == "hit"
                and pending.get(key, 0) > request["start"]
            ):
                request["outcome"] = "coalesced"
        return header, list(requests.values())


def timeline(manifest: Path) -> list[tuple[int, Event, int, Row]]:
    jobs = json.loads(manifest.read_text(encoding="utf-8"))
    require(isinstance(jobs, list) and bool(jobs))
    events = []
    studies = set()
    paths = set()
    for index, job in enumerate(jobs):
        require(
            set(job)
            <= {"trace", "cache", "runner", "scope", "writer", "reader", "snapshot"}
        )
        path = (manifest.parent / job["trace"]).resolve()
        require(path not in paths)
        paths.add(path)
        header, rows = load(path)
        studies.add(header["study"])
        require(isinstance(header["study"], str) and bool(header["study"]))
        require(job["runner"] in ("ci", "device"))
        require(isinstance(job["cache"], str) and bool(job["cache"]))
        require(all(type(job[k]) is bool for k in ("reader", "writer")))
        scope = job["scope"]
        require(scope is None or (isinstance(scope, str) and bool(scope)))
        require(not job["writer"] or job["runner"] == "ci")
        job["ttl"] = header["ttl"]
        events.append((header["start"], Event.OPEN, index, job))
        for row in rows:
            events.append((row["start"], Event.LOOKUP, index, row))
            if row.get("outcome") == "write":
                events.append((row["end"], Event.WRITE, index, row))
        if "snapshot" in job:
            created, published = job["snapshot"]
            require(job["writer"] and scope is not None)
            require(number(created) and number(published))
            require(header["start"] <= created <= published)
            events.append((created, Event.CAPTURE, index, job))
            events.append((published, Event.PUBLISH, index, job))
    require(len(studies) == 1)
    return sorted(events, key=lambda event: event[:3])


def valid(entry: Entry | None, now: int, ttl: int) -> bool:
    return entry is not None and now < min(entry[1], entry[0] + ttl)


def replay(
    events: list[tuple[int, Event, int, Row]], policy: str, batch_size: int
) -> Row:
    local: dict[str, dict[str, Entry]] = defaultdict(dict)
    remote: dict[str, dict[str, Entry]] = defaultdict(dict)
    bundles: dict[int, dict[str, Entry]] = {}
    restored: dict[int, dict[str, Entry]] = {}
    jobs: dict[int, Row] = {}
    totals: Counter[str] = Counter()
    second: Counter[str] = Counter()
    groups: dict[tuple[int, str], set[str]] = defaultdict(set)
    costs = []
    misses: set[tuple[int, int]] = set()
    published_rows: dict[int, dict[str, Entry]] = defaultdict(dict)
    for at, kind, index, row in events:
        if kind == Event.OPEN:
            jobs[index] = row
            if (
                policy == "snapshot"
                and row["runner"] == "ci"
                and row["reader"]
                and row["scope"]
            ):
                restored[index] = remote[row["scope"]]
            continue
        job = jobs[index]
        cache = local[job["cache"]]
        scope = job["scope"]
        now = at // SECOND
        if kind == Event.CAPTURE:
            if policy == "snapshot":
                bundles[index] = {**restored.get(index, {}), **published_rows[index]}
            continue
        if kind == Event.PUBLISH:
            if policy == "snapshot":
                remote[scope] = bundles.pop(index)
            continue
        key = row["key"]
        eligible = row["sharing"] == "snapshot_and_remote" or (
            policy == "shared" and row["sharing"] == "remote_only"
        )
        rid = (index, row["id"])
        if kind == Event.WRITE:
            if rid in misses:
                misses.remove(rid)
                entry = (now, now + job["ttl"])
                cache[key] = entry
                if scope and job["writer"] and eligible:
                    if policy == "snapshot" and "snapshot" in job:
                        published_rows[index][key] = entry
                    if policy == "shared" and not valid(
                        remote[scope].get(key), now, job["ttl"]
                    ):
                        remote[scope][key] = entry
            continue
        outcome = row.get("outcome")
        if outcome is None:
            result = "incomplete"
        elif outcome == "coalesced":
            result = "coalesced"
        elif outcome == "failure":
            result = "failures"
        elif valid(cache.get(key), now, job["ttl"]):
            result = "local_hits"
        else:
            allowed = bool(scope and job["reader"] and eligible)
            if policy == "shared" and allowed:
                groups[index, row["document"]].add(key)
            source = remote[scope] if policy == "shared" else restored.get(index, {})
            if allowed and valid(source.get(key), now, job["ttl"]):
                result = "ci_hits" if job["runner"] == "ci" else "device_hits"
            elif outcome == "hit":
                result = "unresolved_hits"
            else:
                misses.add(rid)
                result = "misses"
        totals[result] += 1
        if WEEK <= at - events[0][0] < 2 * WEEK:
            second[result] += 1
        if outcome == "write" and rid not in misses:
            totals["avoided_fetches"] += 1
            if row["usd"] is None:
                totals["unknown_costs"] += 1
            else:
                costs.append(row["usd"])
    report: Row = {
        "counts": dict(totals),
        "week_two": dict(second),
        "avoided_reported_usd": math.fsum(costs)
        if costs or not totals["unknown_costs"]
        else None,
    }
    if policy == "shared":
        report["distinct_document_keys"] = sum(map(len, groups.values()))
        report["ideal_batches"] = sum(
            math.ceil(len(keys) / batch_size) for keys in groups.values()
        )
    return report


def compare(manifest: Path, batch_size: int = 250) -> Row:
    require(batch_size > 0)
    events = timeline(manifest)
    results = {
        p: replay(events, p, batch_size) for p in ("local", "snapshot", "shared")
    }
    local = results["local"]["counts"]
    baseline = local.get("misses", 0)
    for report in results.values():
        remaining = report["counts"].get("misses", 0)
        unresolved = local.get("unresolved_hits") or report["counts"].get(
            "unresolved_hits"
        )
        report["fetch_reduction_fraction"] = (
            (baseline - remaining) / baseline if baseline and not unresolved else None
        )
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--batch-size", type=int, default=250)
    args = parser.parse_args()
    input_errors = (
        KeyError,
        TypeError,
        ValueError,
        OSError,
        StopIteration,
        OverflowError,
    )
    try:
        json.dump(compare(args.manifest, args.batch_size), sys.stdout, indent=2)
        sys.stdout.write("\n")
    except input_errors:
        parser.error("invalid or unreadable study manifest or trace")
