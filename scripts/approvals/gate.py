"""Apply host-selected exceptions to a fresh OmniCaliber check."""

import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
import time
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any

type Record = dict[str, Any]
LINKS = "omnicaliber/references-exist"


def unique_keys(pairs: list[tuple[str, Any]]) -> Record:
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON key")
    return result


def strings(record: Record, fields: set[str]) -> None:
    if (
        not isinstance(record, dict)
        or set(record) != fields
        or any(not isinstance(v, str) or not v.strip() for v in record.values())
    ):
        raise ValueError(f"expected nonempty strings for {sorted(fields)}")


def event(value: Record, now: int) -> int:
    if not isinstance(value, dict):
        raise ValueError("expected review event")
    fields = value.copy()
    at = fields.pop("at", None)
    strings(fields, {"actor", "reason", "provenance"})
    if type(at) is not int or not 0 <= at <= now:
        raise ValueError("invalid or future event time")
    return at


def validate(document: Record, scope: str, now: int) -> list[Record]:
    if (
        not isinstance(document, dict)
        or set(document) != {"version", "scope", "decisions"}
        or type(document["version"]) is not int
        or document["version"] != 1
        or not scope.strip()
        or document["scope"] != scope
        or not isinstance(document["decisions"], list)
    ):
        raise ValueError("expected version 1 decisions for the requested scope")
    seen = set()
    active = set()
    history = []
    for item in document["decisions"]:
        if not isinstance(item, dict):
            raise ValueError("expected decision object")
        fields = item.copy()
        subject = fields.pop("subject", None)
        if not isinstance(subject, dict):
            raise ValueError("missing subject")
        link = subject.get("rule") == LINKS
        keys = {"path", "rule", "identity", "tool"}
        strings(
            subject,
            keys
            | (
                {"project", "revision", "configuration", "destination", "severity"}
                if link
                else {"snapshot", "diagnostic"}
            ),
        )
        path = Path(subject["path"])
        if (
            path.is_absolute()
            or ".." in path.parts
            or path.as_posix() != subject["path"]
        ):
            raise ValueError("expected a normalized relative path")
        start = event(fields.pop("approval", None), now)
        status = "active"
        if "expires" in fields:
            expiry = fields.pop("expires")
            if type(expiry) is not int or expiry <= start:
                raise ValueError("invalid expiry")
            if now >= expiry:
                status = "expired"
        if "revocation" in fields:
            if event(fields.pop("revocation"), now) < start:
                raise ValueError("revocation predates approval")
            status = "revoked"
        strings(fields, {"id"})
        key = json.dumps(subject, sort_keys=True)
        if item["id"] in seen or (status == "active" and key in active):
            raise ValueError("duplicate ID or conflicting active decisions")
        seen.add(item["id"])
        if status == "active":
            active.add(key)
        history.append({**item, "status": status, "usage": "unassessed"})
    return history


def subject_scope(run: Record, artifact: Record, rule: str) -> Record | None:
    identity = artifact["evaluation_identities"].get(rule)
    snapshot = artifact.get("snapshot") or {}
    if (
        not identity
        or not snapshot.get("digest")
        or rule not in artifact["completed"]
        or artifact["has_directives"]
        or any(
            artifact.get(k)
            for k in ("unread", "failures", "execution_errors", "outcomes")
        )
        or any(skip["rule"] == rule for skip in artifact.get("skipped", []))
    ):
        return None
    base = {
        "path": artifact["path"],
        "rule": rule,
        "identity": identity,
        "tool": run["tool_version"],
    }
    if rule != LINKS:
        if rule in artifact["local_rules"] and not artifact["inputs"].get(rule):
            return dict(base, snapshot=snapshot["digest"])
        return None
    links = artifact.get("links")
    if (
        not links
        or links["snapshot"] != snapshot["digest"]
        or links["count"] != len(links["occurrences"])
    ):
        return None
    source = links["from"]
    if source["path"] != artifact["path"] or not all(
        (links["configuration"], source["project"], source["revision"])
    ):
        return None
    return dict(
        base,
        project=source["project"],
        revision=source["revision"],
        configuration=links["configuration"],
    )


class LinkIndex:
    def __init__(self, artifact: Record) -> None:
        self.snapshot = artifact.get("snapshot")
        self.by_span: dict[tuple[int, int], list[Record]] = defaultdict(list)
        self.by_destination: dict[str, list[Record]] = defaultdict(list)
        for link in artifact.get("links", {}).get("occurrences", []):
            span = link["span"]
            self.by_span[span["start"], span["end"]].append(link)
            self.by_destination[link["destination"]].append(link)


def candidate(base: Record, links: LinkIndex, finding: Record) -> Record | None:
    if base["rule"] != LINKS:
        data = {k: v for k, v in finding.items() if k != "accepted"}
        digest = hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()
        return dict(base, diagnostic=digest)
    if (
        finding["finding_code"] != "missing"
        or finding.get("reference_type")
        or finding.get("derivations")
        or len(finding["fragments"]) != 1
    ):
        return None
    evidence = finding["fragments"][0]["evidence"]
    rep = evidence["representation"]
    if rep["kind"] != "Source" or rep["original"] != links.snapshot:
        return None
    span = evidence["span"]
    matches = links.by_span[span["start"], span["end"]]
    if len(matches) != 1 or matches[0]["image"] or matches[0]["outcome"] != "missing":
        return None
    destination = matches[0]["destination"]
    if len(links.by_destination[destination]) == 1:
        return dict(base, destination=destination, severity=finding["severity"])
    return None


def assess(
    run: Record, history: list[Record], required: set[str], errors: list[str]
) -> list[Record]:
    rows: list[Record] = []
    paths = Counter(a["path"] for a in run["artifacts"])
    if run["completion"] != "complete" or run["command"]["outcome"] != "succeeded":
        errors.append("check incomplete")
    if run.get("file_sets") or not paths or any(n != 1 for n in paths.values()):
        errors.append("expected one evaluation per named artifact")
    contexts = {}
    matches: dict[str, list[Record]] = defaultdict(list)
    for artifact in run["artifacts"]:
        path = artifact["path"]
        rules = required | set(artifact["completed"])
        scopes = {rule: subject_scope(run, artifact, rule) for rule in rules}
        errors.extend(
            f"{path}: cannot establish complete coverage for {rule}"
            for rule in sorted(required)
            if not scopes[rule]
        )
        links = LinkIndex(artifact)
        contexts[path] = scopes, links
        for finding in artifact["findings"]:
            base = scopes.get(finding["rule_id"])
            subject = candidate(base, links, finding) if base else None
            row: Record = {
                "path": path,
                "finding": finding,
                "subject": subject,
                "baseline": finding["accepted"],
            }
            rows.append(row)
            if subject:
                matches[json.dumps(subject, sort_keys=True)].append(row)
    ordinary_block = any(
        not row["baseline"]
        and row["finding"]["severity"] == "error"
        and not row["finding"]["low_confidence"]
        for row in rows
    )
    if run["gate"] == "findings" and not ordinary_block:
        errors.append("cannot account for the original blocking findings")
    if not errors:
        for entry in history:
            subject = entry["subject"]
            if subject["path"] not in contexts:
                entry["detail"] = "path unchecked"
                continue
            scopes, links = contexts[subject["path"]]
            base = scopes.get(subject["rule"])
            if not base or not base.items() <= subject.items():
                entry["detail"] = "changed scope or incomplete evidence"
                continue
            candidates = matches.get(json.dumps(subject, sort_keys=True), [])
            if len(candidates) == 1:
                entry["usage"] = "matched"
                if entry["status"] == "active":
                    candidates[0]["approval"] = entry["id"]
            elif (
                "destination" in subject
                and subject["destination"] not in links.by_destination
            ):
                entry["usage"] = "unused"
                entry["detail"] = "destination absent"
            else:
                entry["detail"] = "no unique compatible finding"
    for row in rows:
        finding = row["finding"]
        strict = finding["rule_id"] in required
        if "approval" in row:
            outcome = "approved"
        elif strict:
            outcome = "approval required"
        elif row["baseline"]:
            outcome = "grandfathered"
        elif finding["severity"] == "error" and not finding["low_confidence"]:
            outcome = "new violation"
        else:
            outcome = "advisory"
        row["outcome"] = outcome
    return rows


def evaluate(args: argparse.Namespace, errors: list[str]) -> Record | None:
    paths = []
    for name in args.files:
        path = Path(name)
        if (
            path.as_posix() == "-"
            or path.is_absolute()
            or ".." in path.parts
            or not path.is_file()
            or path.resolve() != Path.cwd() / path
        ):
            errors.append(
                f"expected a named regular file under the project root: {name}"
            )
            continue
        paths.append(path.as_posix())
    if not paths:
        return None
    with tempfile.TemporaryDirectory() as directory:
        saved = Path(directory) / "run.json"
        command = [
            args.cli,
            "check",
            "--no-env-file",
            "--no-cache",
            "--config",
            args.config,
            "--save-run",
            str(saved),
        ]
        if args.baseline:
            command.extend(["--baseline", args.baseline])
        result = subprocess.run(  # noqa: S603 - the host selects the CLI
            [*command, "--", *paths],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            timeout=300,
            check=False,
        )
        if not saved.exists():
            raise ValueError(f"check did not save a run (exit {result.returncode})")
        run = json.loads(saved.read_bytes())
    if (run["version"], run["saved_run"]) != (4, 1) or run["planned"]:
        raise ValueError("unsupported saved run")
    if Counter(paths) != Counter(a["path"] for a in run["artifacts"]):
        errors.append("requested and checked paths differ")
    if (result.returncode, run["gate"]) not in {(0, "clean"), (1, "findings")}:
        errors.append(f"check exited {result.returncode} with gate {run['gate']}")
    return run


def check(args: argparse.Namespace) -> Record:
    errors: list[str] = []
    try:
        run = evaluate(args, errors)
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        errors.append(str(error))
        run = None
    now = int(time.time())
    history = []
    digest = None
    try:
        raw = Path(args.decisions).read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        history = validate(
            json.loads(raw, object_pairs_hook=unique_keys), args.scope, now
        )
    except (OSError, ValueError, RecursionError) as error:
        errors.append(f"{args.decisions}: {error}")
    rows = assess(run, history, set(args.require), errors) if run else []
    blocked = any(
        row["outcome"] in {"approval required", "new violation"} for row in rows
    )
    stale = any(d["status"] == "active" and d["usage"] == "unused" for d in history)
    code = 2 if errors else int(blocked or stale)
    return {
        "exit": code,
        "scope": args.scope,
        "source": args.decisions,
        "sha256": digest,
        "at": now,
        "required": args.require,
        "errors": errors,
        "decisions": history,
        "findings": rows,
        "run": run,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("scope", "config", "decisions"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("--cli", default="omnicaliber")
    parser.add_argument("--require", action="append", default=[], metavar="RULE")
    parser.add_argument("--baseline")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("files", nargs="+")
    args = parser.parse_args()
    report = check(args)
    if args.json:
        json.dump(report, sys.stdout)
    else:
        sys.stdout.write(
            f"scope={report['scope']!a} source={report['source']!a} "
            f"sha256={report['sha256']} at={report['at']}\n"
        )
        for error in report["errors"]:
            sys.stdout.write(f"error: {error!a}\n")
        for row in report["findings"]:
            finding = row["finding"]
            sys.stdout.write(
                f"{row['path']!a} {finding['rule_id']} {finding['message']!a} "
                f"{row['outcome']} baseline={row['baseline']} "
                f"approval={row.get('approval')!a}\n"
            )
        for decision in report["decisions"]:
            sys.stdout.write(
                f"{decision['status']} {decision['usage']} {json.dumps(decision)}\n"
            )
        sys.stdout.write(f"gate exit {report['exit']}\n")
    return report["exit"]


if __name__ == "__main__":
    sys.exit(main())
