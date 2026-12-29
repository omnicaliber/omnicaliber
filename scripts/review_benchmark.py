"""Replay a policy history, or score saved decisions offline."""

import json
import math
import re
import subprocess
import sys
import tempfile
import time
from http.client import HTTPException
from pathlib import Path

from benchmark_support import (
    CAMPAIGNS,
    JEV,
    LOCAL,
    ROOT,
    TEV,
    Budget,
    Plan,
    Record,
    Report,
    assumptions,
    digest,
    is_local,
    recording,
    run_cli,
    table,
)

RULES = {
    "section": "omnicaliber/required-sections",
    "term": "omnicaliber/preferred-terms",
}
CHECKS = (*RULES, "offer")
LOCAL_METHODS = ("search", "cli", "judgment")
METHODS = (*LOCAL_METHODS, "agent", "combined")
BASELINES = json.loads((CAMPAIGNS / "baselines.json").read_text())
OFFER = "campaign/offer"


def search(pages: Record, edit: Record) -> Record:
    spec = BASELINES["keyword"]
    offer = spec["offer"]
    pattern = offer["channel_patterns"].get(
        edit["offer"], offer["fallback_channel_pattern"]
    )
    channel = re.compile(pattern.format(offer=re.escape(edit["offer"])), re.I)
    positive = re.compile(offer["positive_pattern"], re.I)
    excluded = re.compile(offer["exclusion_pattern"], re.I)
    term = re.compile(spec["term"]["pattern"].format(term=re.escape(edit["term"])))
    section = re.compile(
        spec["section"]["pattern"].replace("{section}", re.escape(edit["section"]))
    )
    answers = {}
    for name, text in pages.items():
        masks = spec["preprocessing"]
        for mask in masks["order"]:
            text = re.sub(
                masks[mask]["pattern"], lambda m: re.sub(r"[^\n]", " ", m[0]), text
            )
        answers[name] = {
            "term": edit["term"] if term.search(text) else False,
            "section": False if section.search(text) else "missing heading",
            "offer": next(
                (
                    line
                    for line in text.splitlines()
                    if channel.search(line)
                    and positive.search(line)
                    and not excluded.search(line)
                ),
                False,
            ),
        }
    return answers


def configure_offer(root: Path, config: Record, edit: Record, local: bool) -> None:
    settings = BASELINES["judgment"]
    options = {
        "question": settings["question"].format(offer=edit["offer"]),
        "positive_threshold": settings["positive_threshold"],
        "negative_threshold": settings["negative_threshold"],
    }
    manifest = {
        "protocol": 2,
        "id": "campaign",
        "version": "1.0.0",
        "command": [sys.executable, str(ROOT / "scripts/benchmark_offer.py")],
        "rules": {
            "offer": {
                "guidance": "Check for offers of a withdrawn channel.",
                "requires": ["omnicaliber/fact-inputs@1"],
                "services": ["omnicaliber/decisions@1"],
                "inputs": {"page": {"capability": "omnicaliber/mapped-prose@1"}},
                "options_schema": {
                    "type": "object",
                    "additionalProperties": False,
                    "properties": {
                        key: {"type": "string" if key == "question" else "number"}
                        for key in options
                    },
                    "required": list(options),
                },
            }
        },
    }
    (root / "manifest.json").write_text(json.dumps(manifest))
    config["plugins"] = [
        {"manifest": "manifest.json", "version": "1.0.0", "timeout_seconds": 60}
    ]
    config["decisions"] = (
        LOCAL if local else {"model": JEV, "max_retries": 0, "timeout_seconds": 30}
    )
    config["rules"][OFFER] = {"options": options}


def visible(text: str) -> str:
    from markdown_it import MarkdownIt

    return "\n".join(
        "".join(child.content for child in token.children or [] if child.type == "text")
        for token in MarkdownIt().parse(text)
        if token.type == "inline"
    )


def native(
    pages: Record, edit: Record, budget: Record | None = None, *, local: bool = False
) -> Record:
    config = {"rules": json.loads(json.dumps(BASELINES["cli"]["rules"]))}
    terms = config["rules"][RULES["term"]]["options"]["terms"]
    terms[edit["term"]] = terms.pop("{term}")
    config["rules"][RULES["section"]]["options"]["names"] = [edit["section"]]
    result: Record = {}
    report: Record = {"answers": result}
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        judgment = budget is not None
        if judgment:
            configure_offer(root, config, edit, local)
        names = {f"page{i}.md": name for i, name in enumerate(pages)}
        for path, name in names.items():
            (root / path).write_text(pages[name])
        if judgment:
            for i, (name, text) in enumerate(pages.items()):
                path = f"page{i}.txt"
                names[path] = name
                (root / path).write_text(visible(text))
        artifacts, metrics = run_cli(root, config, list(names), budget)
        report.update(metrics)
    for artifact in artifacts:
        path = Path(artifact["path"]).name
        name = names[path]
        rules = {"offer": OFFER} if path.endswith(".txt") else RULES
        row = result.setdefault(name, {})
        row.update(decisions(artifact, rules))
        failures = [*artifact["execution_errors"], *artifact["failures"]]
        if failures:
            row["error"] = "incomplete"
        if artifact["outcomes"] and path.endswith(".txt"):
            report.setdefault("outcomes", {})[name] = artifact["outcomes"]
        if failures and not artifact["outcomes"]:
            report.setdefault("failures", {})[path] = [
                str(failure.get("message", failure.get("status", "failed")))
                .split(" [request ")[0]
                .replace(str(root), "<workdir>")
                for failure in failures
            ]
    return report


def decisions(artifact: Record, rules: Record) -> Record:
    """Only explicit inconclusive outcomes count as abstentions."""
    answers: Record = {}
    for key, rule in rules.items():
        hits = [f["message"] for f in artifact["findings"] if f["rule_id"] == rule]
        outcomes = [o for o in artifact["outcomes"] if o["rule"] == rule]
        if hits:
            answers[key] = " ".join(hits)
        elif outcomes and all(o["status"] == "inconclusive" for o in outcomes):
            answers[key] = None
        elif not outcomes and rule in artifact["completed"]:
            answers[key] = False
    return answers


def valid_answer(value: object) -> bool:
    return (
        value is None
        or value is False
        or (isinstance(value, str) and bool(value.strip()))
    )


def complete_answers(pages: Record, answers: Record) -> bool:
    return answers.keys() == pages.keys() and all(
        isinstance(values, dict)
        and set(values) == set(CHECKS)
        and all(valid_answer(v) for v in values.values())
        for values in answers.values()
    )


def agent(work: Record, inputs: Record, budget: Budget, row: Record) -> Record:
    messages = [
        {"role": "system", "content": work["instructions"]},
        {"role": "user", "content": json.dumps(inputs)},
    ]
    answer = budget.ask(work["model"], messages)
    if set(answer) == {"search"}:
        query = answer["search"]
        if not isinstance(query, str) or not 1 <= len(query) <= 100:
            raise ValueError("invalid query")
        row["search"] = query
        hits = {
            name: [line for line in text.splitlines() if query.lower() in line.lower()]
            for name, text in work["pages"].items()
        }
        messages.extend(
            [
                {"role": "assistant", "content": json.dumps(answer)},
                {"role": "user", "content": json.dumps(hits)},
            ]
        )
        answer = budget.ask(work["model"], messages)
    return answer


def plan(name: str, mode: str, work: Record, labels: Record) -> Plan:
    edits = {edit["id"]: edit for edit in work["edits"]}
    pages = work["pages"]
    rounds = work["rounds"]
    if (
        work["version"] != 1
        or work["model"] != "openai/gpt-5.4"
        or labels["id"] != work["id"]
        or not edits
        or len(edits) != len(work["edits"])
        or not pages
        or rounds < 1
        or labels["edits"].keys() != edits.keys()
    ):
        raise ValueError("incomplete plan")
    for rules in labels["edits"].values():
        if set(rules) != set(CHECKS) or any(
            not isinstance(names, list)
            or len(set(names)) != len(names)
            or not set(names) <= pages.keys()
            for names in rules.values()
        ):
            raise ValueError("incomplete labels")
    return Plan(
        name,
        mode,
        list(LOCAL_METHODS if mode == "ollama" else METHODS),
        list(edits),
        rounds,
        digest({"workload": work, "labels": labels, "baselines": BASELINES}),
        work["rights"],
    )


def replay(spec: Plan, work: Record, limit: float | None, output: Path) -> None:
    budget = Budget(limit) if limit is not None else None
    calls = budget.calls if budget else []
    # Reserve a separate slice for each CLI run before admitting agent calls.
    checks = work["rounds"] * len(work["edits"])
    per_check = None
    if budget is not None:
        per_check = min(0.01, budget.remaining / (10 * checks))
        budget.remaining -= per_check * checks
    with recording(
        output,
        spec,
        limit,
        workload=digest(work),
        baselines=digest(BASELINES),
        judgment_budget_per_check=per_check,
        per_check=assumptions(per_check),
    ) as run:
        for trial in range(work["rounds"]):
            history: Record = {"agent": [], "combined": []}
            for edit in work["edits"]:
                scan: Record = {}
                cli: Record = {}
                order = list(history) if budget else []
                if trial % 2:
                    order.reverse()
                for method in [*LOCAL_METHODS, *order]:
                    row: Record = {"trial": trial, "edit": edit["id"], "method": method}
                    start = time.monotonic()
                    first = len(calls)
                    try:
                        if method == "search":
                            scan = search(work["pages"], edit)
                            row["answers"] = scan
                        elif method == "cli":
                            row.update(native(work["pages"], edit))
                            cli = row
                        elif method == "judgment":
                            row.update(
                                native(
                                    work["pages"],
                                    edit,
                                    run.data["per_check"],
                                    local=budget is None,
                                )
                            )
                        else:
                            if budget is None:
                                raise ValueError("agent requires paid budget")
                            inputs = {
                                "pages": work["pages"],
                                "policy": edit,
                                "scan": scan,
                                "previous": history[method],
                            }
                            if method == "combined":
                                if not cli:
                                    raise ValueError("missing CLI review")
                                inputs["checks"] = cli["answers"]
                            row["answers"] = agent(work, inputs, budget, row)
                            if complete_answers(work["pages"], row["answers"]):
                                history[method].append(
                                    {"policy": edit, "answers": row["answers"]}
                                )
                            else:
                                row["error"] = "malformed review"
                    except (
                        OSError,
                        HTTPException,
                        ValueError,
                        KeyError,
                        TypeError,
                        IndexError,
                        subprocess.SubprocessError,
                    ) as error:
                        row["error"] = (
                            type(error).__name__
                            if not isinstance(error, ValueError)
                            else str(error)
                        )
                    row["seconds"] = round(time.monotonic() - start, 4)
                    # Judgment has its own CLI ledger. Never substitute agent calls.
                    if method != "judgment":
                        row["calls"] = calls[first:]
                    run.save(row)
                    if (
                        budget
                        and method == "judgment"
                        and (
                            "error" in row
                            or "calls" not in row
                            or any(c["cost"] is None for c in row["calls"])
                        )
                    ):
                        return


def score(work: Record, labels: Record, record: Record) -> tuple[Record, list[str]]:
    if record["baselines"] != digest(BASELINES) or record["workload"] != digest(work):
        raise ValueError("incompatible baseline or workload")
    spec = plan(record["plan"]["study"], record["plan"]["mode"], work, labels)
    rows = spec.index(record)
    edits = {edit["id"]: edit for edit in work["edits"]}
    pages = work["pages"]
    rounds = spec.rounds
    local = is_local(record)
    if local and (
        record["per_check"] != assumptions(None) or record["budget"] is not None
    ):
        raise ValueError("incompatible local budget")
    summary: Record = {}
    problems = []
    for method in spec.methods:
        hits: dict[tuple[str, str, str], int] = {}
        distinct = [set() for _ in range(rounds)]
        stats = {
            check: {
                "caught": 0,
                "positive": 0,
                "false": 0,
                "done": 0,
                "unknown": 0,
                "missing": 0,
            }
            for check in CHECKS
        }
        cost = 0.0
        known = True
        for edit_id, edit in edits.items():
            for trial in range(rounds):
                row = rows.get((method, edit_id, trial), {})
                ref = f"{method}/{edit_id}/{trial}"
                answers = row.get("answers", {})
                if not isinstance(answers, dict):
                    problems.append(f"{ref} invalid answers")
                    answers = {}
                if set(answers) - pages.keys():
                    problems.append(f"{ref} unexpected page")
                if not row or "error" in row or row.get("exit", 0) not in (0, 1):
                    problems.append(f"{ref} incomplete")
                calls = row.get("calls", [])
                if method in ("agent", "combined", "judgment") and not calls:
                    known = False
                    problems.append(f"{ref} missing accounting")
                if method == "judgment" and (
                    len(calls) != len(pages) or row.get("hits", 0) != 0
                ):
                    known = False
                    problems.append(f"{ref} incomplete offer coverage")
                model_mismatch = False
                for call in calls:
                    if method == "judgment" and call.get("model") != (
                        TEV if local else JEV
                    ):
                        if row.get("error") != "unexpected ledger model":
                            raise ValueError("incompatible judgment model")
                        model_mismatch = True
                    charge = call.get("cost")
                    if charge is None:
                        known = False
                        if not local:
                            problems.append(f"{ref} unknown cost")
                    elif not math.isfinite(charge) or charge < 0:
                        raise ValueError("invalid charge")
                    else:
                        cost += charge
                for name in pages:
                    values = answers.get(name, {})
                    if not isinstance(values, dict):
                        problems.append(f"{ref}/{name} invalid")
                        values = {}
                    if method in ("cli", "judgment") and "error" in values:
                        problems.append(f"{ref}/{name} incomplete")
                        values = {k: v for k, v in values.items() if k != "error"}
                    if set(values) - set(CHECKS):
                        problems.append(f"{ref}/{name} unexpected key")
                    for check in CHECKS:
                        counts = stats[check]
                        positive = name in labels["edits"][edit_id][check]
                        case = edit_id, name, check
                        if positive:
                            hits.setdefault(case, 0)
                            counts["positive"] += 1
                        # Ledger entries cannot reliably identify individual pages.
                        if check not in values or (model_mismatch and check == "offer"):
                            counts["missing"] += 1
                            if method != "cli" or check != "offer":
                                problems.append(f"{ref}/{name}/{check} missing")
                            continue
                        answer = values[check]
                        if answer is None:
                            counts["unknown"] += 1
                            continue
                        if not valid_answer(answer):
                            counts["missing"] += 1
                            problems.append(f"{ref}/{name}/{check} invalid")
                            continue
                        counts["done"] += 1
                        if answer and positive:
                            counts["caught"] += 1
                            hits[case] += 1
                            distinct[trial].add((name, check, edit[check]))
                        elif answer:
                            counts["false"] += 1
        summary[method] = {
            "stats": stats,
            "cost": cost if known else None,
            "distinct": [len(found) for found in distinct],
            "always": sum(n == rounds for n in hits.values()),
            "never": sum(n == 0 for n in hits.values()),
            "cases": len(hits),
        }
    return summary, problems


def metrics_rows(summary: Record, total: int, *, local: bool) -> list[list[str]]:
    metrics = [
        ["Method", "Caught", "False alarms", "Decisions", "Every trial", "Provider USD"]
    ]
    for method, result in summary.items():

        def count(field: str, stats: Record = result["stats"]) -> int:
            return sum(item[field] for item in stats.values())

        usd = result["cost"]
        metrics.append(
            [
                method,
                f"{count('caught')}/{count('positive')}",
                str(count("false")),
                f"{count('done')}/{total * len(CHECKS)}",
                f"{result['always']}/{result['cases']}",
                "n/a" if local else "unknown" if usd is None else f"{usd:.7f}",
            ]
        )
    return metrics


def report(
    work: Record,
    labels: Record,
    record: Record,
    *,
    source: str = "results.json",
    references: str = "labels.json",
    method: str = "README.md",
) -> Report:
    summary, problems = score(work, labels, record)
    total = len(work["edits"]) * len(work["pages"]) * work["rounds"]
    local = is_local(record)
    campaign = record["plan"]["study"]
    title = "Campaign" if campaign == "launch" else campaign.capitalize()
    lines = [
        f"# {title} review",
        "",
        f"{record['started'][:10]} UTC. {work['rounds']} trials.",
        f"Judgment uses local {TEV}. Compute cost unknown."
        if local
        else f"Agents use {work['model']}. Judgment uses {JEV}.",
        "",
        f"See the [method and limitations]({method}), [observations]({source})",
        f"and [reference labels]({references}).",
        "",
    ]
    lines.extend(
        [
            *table(metrics_rows(summary, total, local=local)),
            "",
            "Every trial counts positive page-policy revisions caught in all trials.",
            "CLI covers headings and terms. Judgment adds an offer check to the CLI.",
            *(
                ["Combined gives only the deterministic CLI results to the agent."]
                if not local
                else []
            ),
            "Costs exclude setup and local work.",
            "",
        ]
    )
    for method, result in summary.items():
        missed = result["never"]
        noun = "case" if missed == 1 else "cases"
        lines.extend(
            [
                f"## {method}",
                "",
                "Distinct issues caught per trial "
                + ", ".join(map(str, result["distinct"]))
                + ".",
                f"{missed} positive {noun} went undetected in every trial.",
                "",
            ]
        )
        for check, s in result["stats"].items():
            lines.append(
                f"- {check} caught {s['caught']}/{s['positive']}, "
                f"false alarms {s['false']}, {s['done']}/{total} decisions, "
                f"{s['unknown']} uncertain, {s['missing']} unavailable."
            )
        lines.append("")
    if problems:
        lines.extend(
            ["## Incomplete observations", "", *[f"- {p}" for p in problems], ""]
        )
    uncertain = any(
        stats["unknown"]
        for result in summary.values()
        for stats in result["stats"].values()
    )
    return Report(
        "\n".join(lines),
        bool(problems) or uncertain,
        {"methods": summary, "problems": problems},
    )
