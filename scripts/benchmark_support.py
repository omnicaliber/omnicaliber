"""Shared accounting and observation keys for policy replays."""

import hashlib
import json
import math
import os
import platform
import subprocess
import time
from collections.abc import Generator
from contextlib import contextmanager
from dataclasses import asdict, dataclass
from datetime import UTC, datetime
from http.client import HTTPConnection, HTTPSConnection
from pathlib import Path
from typing import Any, TextIO

type Record = dict[str, Any]
RESERVE = 0.25
MAX_TOKENS = 2400


def digest(data: Record) -> str:
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


class Budget:
    def __init__(self, limit: float) -> None:
        if not 0 < limit <= 15:
            raise ValueError("Choose a positive budget up to $15")
        self.remaining = limit
        self.calls: list[Record] = []

    def ask(
        self,
        model: str,
        messages: list[Record],
        *,
        allow_long_input: bool = False,
        reasoning_effort: str | None = None,
    ) -> Record:
        if model != "openai/gpt-5.4":
            raise ValueError("unsupported pricing")
        body = json.dumps(
            {
                "model": model,
                "messages": messages,
                "response_format": {"type": "json_object"},
                "provider": {"max_price": {"prompt": 2.5, "completion": 15}},
                "max_tokens": MAX_TOKENS * (2 if reasoning_effort else 1),
                **(
                    {"reasoning": {"effort": reasoning_effort}}
                    if reasoning_effort
                    else {}
                ),
            }
        ).encode()
        # At the price caps, 120k input bytes at one token per byte plus
        # 4,800 output tokens cost at most $0.372 before framing overhead.
        reserve = RESERVE
        if len(body) > 40_000:
            if not allow_long_input or len(body) > 120_000:
                raise ValueError("request size or budget limit")
            reserve = 0.50
        if self.remaining < reserve:
            raise ValueError("request size or budget limit")
        key = os.environ["OPENROUTER_API_KEY"]
        self.remaining -= reserve
        call: Record = {"cost": None}
        self.calls.append(call)
        connection = HTTPSConnection(
            "openrouter.ai", timeout=150 if reasoning_effort else 60
        )
        try:
            connection.request(
                "POST",
                "/api/v1/chat/completions",
                body,
                {"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
            )
            response = connection.getresponse()
            if response.status != 200:
                raise ValueError(f"HTTP {response.status}")
            data = json.loads(response.read())
            usage = data["usage"]
            cost = usage["cost"]
            if type(cost) not in (float, int) or not math.isfinite(cost) or cost < 0:
                raise ValueError("missing charge")
            call.update(
                cost=cost,
                model=data["model"],
                tokens=usage["total_tokens"],
                cached=(usage.get("prompt_tokens_details") or {}).get("cached_tokens"),
            )
            self.remaining += reserve - cost
        finally:
            connection.close()
            if call["cost"] is None:
                self.remaining = 0
        choice = data["choices"][0]
        if choice["finish_reason"] != "stop":
            raise ValueError("unfinished response")
        result = json.loads(choice["message"]["content"])
        if not isinstance(result, dict):
            raise ValueError("invalid review")
        return result


def observations(
    record: Record, methods: tuple[str, ...], edits: set[str], rounds: int
) -> dict[tuple[str, str, int], Record]:
    """Index actual rows. Scorers iterate the plan so absent results stay visible."""
    rows = {}
    for row in record["rows"]:
        key = row["method"], row["edit"], row["trial"]
        if (
            key in rows
            or key[0] not in methods
            or key[1] not in edits
            or type(key[2]) is not int
            or key[2] not in range(rounds)
        ):
            raise ValueError("duplicate or unexpected observation")
        rows[key] = row

    return rows


def table(rows: list[list[str]]) -> list[str]:
    """Format a header and rows of plain metric values as Markdown."""
    widths = [max(3, *map(len, column)) for column in zip(*rows, strict=True)]
    lines = []
    for row in rows:
        cells = [v.ljust(w) for v, w in zip(row, widths, strict=True)]
        lines.append("| " + " | ".join(cells) + " |")
    lines.insert(1, "| " + " | ".join("-" * w for w in widths) + " |")
    return lines


def checkpoint(stream: TextIO, record: Record) -> None:
    """Save completed attempts before starting another paid request."""
    stream.seek(0)
    json.dump(record, stream, indent=2, allow_nan=False)
    stream.write("\n")
    stream.truncate()
    stream.flush()


ROOT = Path(__file__).resolve().parents[1]
CAMPAIGNS = ROOT / "docs-site/public/benchmarks"
JEV = "typesafe/jev-1.14"
TEV = "tev1:4b"
LOCAL = {
    "provider": "system-one",
    "endpoint": "http://127.0.0.1:11434/v1/systemone",
    "model": TEV,
    "concurrency": 1,
    "max_retries": 0,
    "timeout_seconds": 30,
}


def provenance(local: bool) -> Record:
    info: Record = {
        "platform": platform.platform(),
        "python": platform.python_version(),
    }
    if local:
        connection = HTTPConnection("127.0.0.1", 11434, timeout=5)
        try:
            connection.request("GET", "/api/tags")
            models = json.loads(connection.getresponse().read())["models"]
            model = next((m for m in models if m["name"] == TEV), None)
            if not model or not model.get("digest"):
                raise ValueError(f"Install {TEV} in local Ollama first")
            connection.request("GET", "/api/version")
            info["ollama"] = {
                "version": json.loads(connection.getresponse().read())["version"],
                "digest": model["digest"],
                "decisions": LOCAL,
            }
        finally:
            connection.close()
    return info


def is_local(record: Record) -> bool:
    if "ollama" not in record:
        return False
    info = record["ollama"]
    if info["decisions"] != LOCAL or not info["digest"] or not info["version"]:
        raise ValueError("incompatible Ollama settings")
    return True


def assumptions(limit: float | None) -> Record:
    if limit is None:
        return {
            "source": "Local Ollama, zero API price. Compute cost unknown.",
            "models": {
                TEV: {
                    "per_request": 0,
                    "input_per_million": 0,
                    "output_per_million": 0,
                    "bytes_per_token": 1,
                    "output_tokens": 100,
                }
            },
        }
    budget = json.loads((ROOT / "examples/verification-budget.json").read_text())
    budget["budget_usd"] = limit
    return budget


def ledger_calls(ledger: Record) -> list[Record]:
    if not isinstance(ledger["entries"], list) or not all(
        isinstance(e, dict) for e in ledger["entries"]
    ):
        raise ValueError("invalid ledger entries")
    return [
        {"cost": entry.get("reported_usd"), "model": entry.get("model")}
        for entry in ledger["entries"]
    ]


def run_cli(
    root: Path,
    policy: Record,
    files: list[str],
    budget: Record | None,
    *,
    reuse: bool = False,
) -> tuple[list[Record], Record]:
    """Run the checkout CLI and attach only this invocation's ledger."""
    (root / "policy.json").write_text(json.dumps(policy))
    ledger = root / "ledger.json"
    ledger.unlink(missing_ok=True)
    flags = ["--cache-dir", "cache"] if reuse else ["--no-cache"]
    env = {}
    if budget is not None:
        (root / "budget.json").write_text(json.dumps(budget))
        flags.extend(["--budget", "budget.json", "--accounting-report", ledger.name])
        if policy["decisions"] == LOCAL:
            if budget != assumptions(None):
                raise ValueError("wrong local prices")
        elif policy["decisions"]["model"] == JEV and "budget_usd" in budget:
            env["OPENROUTER_API_KEY"] = os.environ["OPENROUTER_API_KEY"]
        else:
            raise ValueError("unrecognized provider or missing budget")
    start = time.monotonic()
    run = subprocess.run(  # noqa: S603 - checkout CLI with generated paths
        [
            str(ROOT / "target/debug/omnicaliber"),
            "check",
            "--no-env-file",
            "--config",
            "policy.json",
            "--output-format",
            "json",
            *flags,
            *files,
        ],
        capture_output=True,
        cwd=root,
        timeout=120,
        env=env,
    )
    result: Record = {
        "exit": run.returncode,
        "seconds": round(time.monotonic() - start, 4),
    }
    if not run.stdout:
        raise ValueError(f"CLI exit {run.returncode}, no report")
    if budget is not None:
        try:
            account = json.loads(ledger.read_text())
            result["hits"] = account["cache_savings"]["hits"]
            calls = ledger_calls(account)
            result["calls"] = calls
            if any(call["model"] != policy["decisions"]["model"] for call in calls):
                result["error"] = "unexpected ledger model"
        except OSError, ValueError, TypeError, KeyError:
            result["error"] = "missing or invalid accounting"
    return json.loads(run.stdout)["artifacts"], result


@dataclass(frozen=True)
class Plan:
    study: str
    mode: str
    methods: list[str]
    edits: list[str]
    rounds: int
    fingerprint: str
    rights: str

    def __post_init__(self) -> None:
        if type(self.rounds) is not int or self.rounds < 1:
            raise ValueError("expected positive trial count")
        for axis in (self.methods, self.edits):
            if (
                not axis
                or not all(isinstance(k, str) and k for k in axis)
                or len(axis) != len(set(axis))
            ):
                raise ValueError("empty or duplicate plan keys")
        if not self.rights:
            raise ValueError("missing dataset rights")

    def index(self, record: Record) -> dict[tuple[str, str, int], Record]:
        if (
            record["version"] != 3
            or record["plan"] != asdict(self)
            or type(record["plan"]["rounds"]) is not int
        ):
            raise ValueError("incompatible study, inputs, labels or plan")
        if is_local(record) != (self.mode == "ollama"):
            raise ValueError("incompatible provider")
        return observations(record, tuple(self.methods), set(self.edits), self.rounds)

    @property
    def size(self) -> int:
        return len(self.methods) * len(self.edits) * self.rounds


@dataclass
class Report:
    text: str
    incomplete: bool
    metrics: Record


@dataclass
class Recording:
    data: Record
    stream: TextIO

    def save(self, row: Record) -> None:
        self.data["rows"].append(row)
        checkpoint(self.stream, self.data)


@contextmanager
def recording(
    path: Path, plan: Plan, limit: float | None, **metadata: object
) -> Generator[Recording]:
    """Reserve a private output before executing a single workflow."""
    if plan.mode == "paid":
        if limit is None or not 0 < limit <= 15:
            raise ValueError("choose a positive budget up to $15")
    elif limit is not None:
        raise ValueError("only paid runs take a budget")
    details = (
        {"imported": datetime.now(UTC).isoformat()}
        if plan.mode == "import"
        else provenance(plan.mode == "ollama")
    )
    with os.fdopen(
        os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf8"
    ) as stream:
        data = {
            "version": 3,
            "plan": asdict(plan),
            "started": None if plan.mode == "import" else datetime.now(UTC).isoformat(),
            **details,
            "budget": limit,
            **metadata,
            "rows": [],
        }
        checkpoint(stream, data)
        yield Recording(data, stream)
