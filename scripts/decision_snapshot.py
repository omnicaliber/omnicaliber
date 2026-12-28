"""Transfer eligible OmniCaliber decisions between isolated caches."""

import argparse
import base64
import hashlib
import json
import os
import sqlite3
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path
from typing import Any

FORMAT = "omnicaliber-decisions-1"
MAX_BYTES = 64 * 1024 * 1024
MAX_ROWS = 100_000
YEAR = 31_536_000
DATABASE = "decisions.sqlite3"
Row = dict[str, Any]


class EmptySnapshot(ValueError):
    """No eligible decisions remain after filtering."""


def require(condition: bool, reason: str) -> None:
    if not condition:
        raise ValueError(reason)


def digest(value: str) -> str:
    data = hashlib.sha256(value.encode()).digest()
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def unique(pairs: list[tuple[str, Any]]) -> Row:
    obj = dict(pairs)
    require(len(pairs) == len(obj), "duplicate JSON field")
    return obj


def header(scope: str, namespace: str) -> Row:
    require(bool(scope.strip() and namespace.strip()), "missing scope or namespace")
    return {
        "format": FORMAT,
        "key": "decision-cache-v2",
        "scope": digest(scope),
        "namespace": digest(namespace),
    }


def validate_metadata(key: str, row: Row, at: int) -> None:
    require(isinstance(key, str) and len(key) == 43, "invalid request key")
    raw = base64.urlsafe_b64decode(key + "=")
    require(
        len(raw) == 32 and base64.urlsafe_b64encode(raw).decode().rstrip("=") == key,
        "invalid request key",
    )
    if "cost_usd" in row:
        cost = row["cost_usd"]
        require(
            type(cost) in (int, float) and 0 <= cost <= sys.float_info.max,
            "invalid decision cost",
        )
    created, expires = row.get("created"), row.get("expires")
    require(
        type(created) is int
        and type(expires) is int
        and 0 <= created <= at
        and 0 < expires - created <= YEAR,
        "invalid decision lifetime",
    )


def validate(key: str, row: Row, at: int) -> None:
    require(
        set(row) - {"cost_usd"}
        == {"created", "expires", "answers", "snapshot_namespace"},
        "unexpected decision fields",
    )
    validate_metadata(key, row, at)
    answers = row["answers"]
    require(
        isinstance(answers, dict)
        and bool(answers)
        and all(type(v) in (int, float) and 0 <= v <= 1 for v in answers.values()),
        "invalid decision probabilities",
    )
    for label in answers:
        label.encode("utf-8")


def encode(value: Row) -> bytes:
    return (json.dumps(value, allow_nan=False, separators=(",", ":")) + "\n").encode()


def capture(cache: Path, output: Path, scope: str, namespace: str) -> Row:
    """Read one committed view, without copying unrelated tables or free pages."""
    meta = header(scope, namespace)
    source = (cache / DATABASE).resolve().as_uri() + "?mode=ro"
    checksum = hashlib.sha256()
    count = omitted = 0
    with tempfile.NamedTemporaryFile(dir=output.parent) as stream:

        def emit(value: Row) -> None:
            line = encode(value)
            require(stream.tell() + len(line) <= MAX_BYTES, "snapshot too large")
            checksum.update(line)
            stream.write(line)

        with closing(sqlite3.connect(source, uri=True)) as db:
            db.execute("PRAGMA trusted_schema=OFF")
            db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH, MAX_BYTES)
            db.execute("BEGIN")
            rows = db.execute("SELECT key,value,expires FROM decisions_v1 ORDER BY key")
            now = int(time.time())
            emit({**meta, "captured": now})
            for key, raw, expiry in rows:
                row = json.loads(raw, object_pairs_hook=unique)
                require(isinstance(row, dict), "invalid cache row")
                if row.get("snapshot_namespace") != meta["namespace"]:
                    omitted += 1
                    continue
                validate(key, row, now)
                require(row["expires"] == expiry, "inconsistent expiry")
                if expiry <= now:
                    omitted += 1
                    continue
                count += 1
                require(count <= MAX_ROWS, "too many decisions")
                emit({"key": key, "value": row})
        if count == 0:
            raise EmptySnapshot("no eligible decisions")
        stream.flush()
        size = stream.tell()
        os.link(stream.name, output)
    return {
        "sha256": checksum.hexdigest(),
        "bytes": size,
        "exported": count,
        "omitted": omitted,
    }


def restore(
    snapshot: Path,
    cache: Path,
    scope: str,
    namespace: str,
    sha256: str,
    ttl: int = 1209600,
) -> Row:
    """Verify the exact bytes consumed and install only into a new directory."""
    require(1 <= ttl <= YEAR, "invalid TTL")
    meta = header(scope, namespace)
    with snapshot.open("rb") as stream:
        data = stream.read(MAX_BYTES + 1)
    require(
        len(data) <= MAX_BYTES and hashlib.sha256(data).hexdigest() == sha256,
        "snapshot digest or size mismatch",
    )
    lines = iter(data.splitlines())
    first = json.loads(next(lines, b""), object_pairs_hook=unique)
    now = int(time.time())
    require(isinstance(first, dict), "invalid snapshot header")
    captured = first.pop("captured", None)
    require(
        first == meta and type(captured) is int and 0 <= captured <= now,
        "incompatible snapshot",
    )
    seen: set[str] = set()
    count = 0
    with tempfile.TemporaryDirectory(dir=cache.parent) as work:
        path = Path(work) / DATABASE
        with closing(sqlite3.connect(path)) as db, db:
            db.execute(
                "CREATE TABLE decisions_v1 (key TEXT PRIMARY KEY,"
                " value TEXT NOT NULL, expires INTEGER NOT NULL)"
            )
            for line in lines:
                item = json.loads(line, object_pairs_hook=unique)
                require(
                    isinstance(item, dict) and set(item) == {"key", "value"},
                    "invalid record",
                )
                key, row = item["key"], item["value"]
                require(
                    isinstance(row, dict)
                    and row.get("snapshot_namespace") == meta["namespace"],
                    "wrong row namespace",
                )
                validate(key, row, captured)
                require(
                    key not in seen and len(seen) < MAX_ROWS,
                    "duplicate or excess records",
                )
                seen.add(key)
                expiry = row["expires"]
                require(expiry > captured, "expired at capture")
                if now >= min(expiry, row["created"] + ttl):
                    continue
                db.execute(
                    "INSERT INTO decisions_v1 VALUES(?,?,?)",
                    (key, json.dumps(row), expiry),
                )
                count += 1
            require(bool(seen), "no current decisions")
            if count == 0:
                raise EmptySnapshot("no current decisions")
        path.chmod(0o600)
        cache.mkdir(mode=0o700)
        try:
            os.link(path, cache / DATABASE)
        except OSError:
            cache.rmdir()
            raise
    return {"restored": count, "expired": len(seen) - count}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--scope",
        required=True,
        help="verified project, provider deployment and route revision",
    )
    parser.add_argument("--namespace", required=True, help="exact CLI cache namespace")
    commands = parser.add_subparsers(dest="operation", required=True)
    export = commands.add_parser("export")
    export.add_argument("cache", type=Path)
    export.add_argument("snapshot", type=Path)
    load = commands.add_parser("restore")
    load.add_argument("snapshot", type=Path)
    load.add_argument("cache", type=Path)
    load.add_argument(
        "--sha256", required=True, help="expected digest from trusted publisher"
    )
    load.add_argument("--ttl", type=int, default=1209600)
    args = parser.parse_args()
    try:
        if args.operation == "export":
            result = capture(args.cache, args.snapshot, args.scope, args.namespace)
        else:
            result = restore(
                args.snapshot,
                args.cache,
                args.scope,
                args.namespace,
                args.sha256,
                args.ttl,
            )
    except (ValueError, TypeError, RecursionError, sqlite3.Error, OSError) as error:
        message = (
            str(error)
            if type(error) in (ValueError, EmptySnapshot)
            else type(error).__name__
        )
        parser.error(f"snapshot {args.operation} failed ({message})")
    sys.stdout.write(json.dumps(result) + "\n")


if __name__ == "__main__":
    main()
