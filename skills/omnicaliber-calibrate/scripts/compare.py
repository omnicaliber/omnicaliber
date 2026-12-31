"""Prepare glossary and comment plans, compare runs and score cutoffs offline."""

import argparse
import hashlib
import json
import re
import sys
from collections import Counter, defaultdict
from collections.abc import Iterator
from pathlib import Path

RULE = "omnicaliber/ubiquitous-language-decision-model"
DOCUMENT = "sample.txt"


def unique_fields(pairs: list) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"Duplicate key: {key}")
        result[key] = value
    return result


def read_input(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)
    if not isinstance(data, dict):
        raise ValueError(f"Expected a JSON object in {path}")
    return data


def digest(value: object) -> str:
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def map_documents(documents: dict, mapping: dict | None) -> dict:
    """A trial names one revision. Related trials share a case and target IDs."""
    if mapping is not None and set(mapping) != set(documents):
        raise ValueError("Map every trial exactly once, with no extra names")
    revisions = set()
    splits = {}
    result = {}
    for trial, (split, text, count) in documents.items():
        entry = (
            mapping[trial]
            if mapping is not None
            else {
                "case": trial,
                "revision": "original",
                "targets": [str(i + 1) for i in range(count)],
            }
        )
        case, revision, targets = entry["case"], entry["revision"], entry["targets"]
        if (
            not isinstance(targets, list)
            or len(targets) != count
            or not all(
                isinstance(s, str) and s.strip()
                for s in [trial, case, revision, *targets]
            )
            or len(set(targets)) != count
            or (case, revision) in revisions
        ):
            raise ValueError(
                f"Provide unique case revisions and target IDs for {trial}"
            )
        revisions.add((case, revision))
        for key in (("case", case), ("text", " ".join(text.split()))):
            if splits.setdefault(key, split) != split:
                raise ValueError(f"Keep related edits in one split: {trial}")
        result[trial] = entry
    return result


def prepare_comments(
    labels: Path,
    policy: Path,
    folder: Path,
    split: str | None,
    mapping: dict | None,
    model: str,
) -> None:
    config = read_input(policy)
    rows = read_array(labels)
    if not rows:
        raise ValueError("Provide labeled comment files")
    if not model.strip() or config.get("decisions", {}).get("model", model) != model:
        raise ValueError("Provide the configured model")
    rules = {"consistent-with-code", "what-not-why"}
    enabled = {
        rule
        for rule in rules
        if f"comment-policy/{rule}" in config["rules"]
        and config["rules"][f"comment-policy/{rule}"].get("enabled", True) is True
    }
    if "consistent-with-code" not in enabled:
        raise ValueError("Enable consistent-with-code in the policy")
    documents = {}
    plans = {}
    provenance = {"source": str(labels), "digest": digest(rows)}
    for row in rows:
        name = row["file"]
        if not name or Path(name).name != name or name in documents:
            raise ValueError(f"Provide unique fixture filenames: {name}")
        source = (labels.parent / name).read_bytes().decode("utf-8")
        if not source.strip() or set(row) - {"file"} != enabled:
            raise ValueError(f"Check source and comment labels for {name}")
        group = mapping[name]["split"] if mapping is not None else split
        if group not in ("development", "heldout"):
            raise ValueError(f"Provide a split for {name}")
        documents[name] = (group, source, 1)
    ids = map_documents(documents, mapping)
    for row in rows:
        name = row["file"]
        group, source, _ = documents[name]
        entry = ids[name]
        plan = plans.setdefault(
            group,
            {
                "split": group,
                "format": "comments",
                "model": model,
                "policy": {"source": str(policy), "configuration": config},
                "labels": provenance,
                "targets": [],
            },
        )
        for rule, expected in row.items():
            if rule == "file":
                continue
            plan["targets"].append(
                {
                    "case": entry["case"],
                    "revision": entry["revision"],
                    "trial": name,
                    "target": entry["targets"][0],
                    "artifact": name,
                    "source_digest": digest(source),
                    "rule": rule,
                    "question": "judgment",
                    "questions": ["sufficient", "violation"]
                    if rule == "consistent-with-code"
                    else ["violation"],
                    "expected": expected,
                }
            )
    for plan in plans.values():
        index_plan(plan, "baseline", 1)
    folder.mkdir(parents=True)
    for group, plan in plans.items():
        root = folder / group
        root.mkdir()
        write(root / "plan.json", plan)


def prepare(data: dict, folder: Path, size: int, cutoff: float) -> None:
    if data["development"].keys() & data["heldout"].keys():
        raise ValueError("Keep document names distinct across splits")
    if not data["glossary"].strip() or not 2 <= size <= 8 or not 0 < cutoff <= 1:
        raise ValueError("Check glossary, batch size (2 to 8) and cutoff (0 to 1]")
    development_texts = set()
    prepared = {}
    for split in ("development", "heldout"):
        if not data[split]:
            raise ValueError(f"Empty split: {split}")
        cases = []
        labels = []
        for name, sentences in data[split].items():
            parts = []
            start = 0
            lines = []
            if not sentences:
                raise ValueError(f"Empty document: {name}")
            for sentence, violation in sentences:
                if (
                    not sentence
                    or sentence.strip() != sentence
                    or len(sentence.splitlines()) != 1
                ):
                    raise ValueError(f"Expected a single trimmed sentence in {name}")
                if type(violation) is not bool:
                    raise ValueError(f"Missing boolean label in {name}")
                parts.append(sentence)
                end = start + len(sentence.encode("utf-8"))
                labels.append([name, start, end, violation])
                start = end + 1
                if violation:
                    lines.append(1)
            text = " ".join(parts)
            if split == "development":
                development_texts.add(text)
            elif text in development_texts:
                raise ValueError(f"Held-out document {name} repeats development text")
            cases.append(
                {
                    "name": name,
                    "path": DOCUMENT,
                    "text": text,
                    "expect": [{"rule": RULE, "lines": lines}],
                }
            )
        prepared[split] = (cases, labels)

    documents = {
        case["name"]: (split, case["text"], len(data[split][case["name"]]))
        for split, (cases, _) in prepared.items()
        for case in cases
    }
    mapping = data.get("mapping")
    ids = map_documents(documents, mapping)
    if mapping is not None and any(
        entry.get("split", documents[name][0]) != documents[name][0]
        for name, entry in ids.items()
    ):
        raise ValueError("Mapping conflicts with glossary split")
    if ("prompt" in data or "model" in data) and (
        not data.get("model", "").strip() or not data.get("prompt", "").strip()
    ):
        raise ValueError("Pin both model and prompt revision")
    folder.mkdir(parents=True)
    for split, (cases, labels) in prepared.items():
        root = folder / split
        root.mkdir()
        write(root / "labels.json", labels)
        plan = glossary_plan(labels, split, data["glossary"], cutoff)
        plan["labels"] = {"source": "labels.json", "digest": digest(labels)}
        for item in plan["targets"]:
            trial = item["case"]
            entry = ids[trial]
            item.update(
                trial=trial,
                case=entry["case"],
                revision=entry["revision"],
                target=entry["targets"][int(item["target"]) - 1],
            )
        plan["evidence"] = digest(cases)
        if "model" in data:
            plan.update(model=data["model"], prompt=data["prompt"])
        write(root / "plan.json", plan)
        for batch in (1, size):
            path = root / str(batch)
            path.mkdir()
            language = {
                "glossary": data["glossary"],
                "threshold": cutoff,
                "batch_size": batch,
            }
            policy = {"rules": {RULE: {"options": {"language": language}}}}
            if "model" in data:
                policy["decisions"] = {"model": data["model"]}
                identity = {
                    "model": data["model"],
                    "grouping": batch,
                    "prompt": data["prompt"],
                    "evidence": plan["evidence"],
                }
                write(path / "identity.json", identity)
                write(path / "plan.json", {**plan, "identity": identity})
            write(path / "policy.json", policy)
            write(path / "suite.json", {"config": "policy.json", "cases": cases})


def write(path: Path, value: object) -> None:
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def read_array(path: Path) -> list:
    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)
    if not isinstance(data, list):
        raise ValueError(f"Expected a JSON array in {path}")
    return data


def observations(rows: list, labels: list, rounds: int) -> tuple[dict, Counter]:
    planned = {(name, i) for name, *_ in labels for i in range(1, rounds + 1)}
    outcomes = Counter()
    scores = {}
    for row in rows:
        key = row["case"], row["round"]
        if row["rule"] != RULE or key not in planned:
            raise ValueError(f"Unexpected or duplicate trial: {key}")
        planned.remove(key)
        outcomes[row["outcome"]] += 1
        errors = []
        for (question, artifact, start, end), answer in answers(row, errors):
            target = (*key, start, end)
            if artifact != DOCUMENT or question != "terminology" or target in scores:
                raise ValueError(f"Unexpected or duplicate answer at {target}")
            scores[target] = answer["score"]
        if errors:
            raise ValueError(f"Invalid decisions: {errors}")
    if planned:
        outcomes["missing"] = len(planned)
    return scores, outcomes


def summarize(rows: list, labels: list, rounds: int, cutoff: float) -> dict:
    if not 1 <= rounds <= 100 or not 0 < cutoff <= 1 or not labels:
        raise ValueError("Check rounds, cutoff and labels")
    scores, outcomes = observations(rows, labels, rounds)
    counts = Counter(
        dict.fromkeys(
            ("caught", "miss", "false_alarm", "correct_silence", "unresolved"), 0
        )
    )
    targets = []
    positives = 0
    for name, start, end, violation in labels:
        for i in range(1, rounds + 1):
            positives += violation
            key = name, i, start, end
            score = scores.pop(key, None)
            if score is None:
                result = "unresolved"
            elif score >= cutoff:
                result = "caught" if violation else "false_alarm"
            else:
                result = "miss" if violation else "correct_silence"
            counts[result] += 1
            targets.append([*key, violation, score, result])
    if scores:
        raise ValueError(f"Unmatched prose ranges: {list(scores)}")
    return {
        "cutoff": cutoff,
        "recall": counts["caught"] / positives if positives else None,
        "counts": counts,
        "outcomes": outcomes,
        "targets": targets,
    }


def glossary_plan(labels: list, split: str, policy: str, cutoff: float) -> dict:
    positions = Counter()
    targets = []
    for name, start, end, violation in labels:
        positions[name] += 1
        targets.append(
            {
                "case": name,
                "revision": "original",
                "target": str(positions[name]),
                "artifact": DOCUMENT,
                "start": start,
                "end": end,
                "rule": RULE,
                "question": "terminology",
                "expected": "finding" if violation else "clean",
                "cutoff": cutoff,
            }
        )
    return {
        "split": split,
        "policy": policy,
        "labels": "labels.json",
        "targets": targets,
    }


def comment_plan(path: Path, split: str, round_number: int) -> dict:
    if not 1 <= round_number <= 100:
        raise ValueError("Provide a comment round from 1 to 100")
    targets = [
        {
            "case": row["file"],
            "revision": "original",
            "target": "comment",
            "artifact": row["file"],
            "rule": rule,
            "question": "judgment",
            "expected": expected,
        }
        for row in read_array(path)
        for rule, expected in row.items()
        if rule != "file"
    ]
    return {
        "split": split,
        "comment_round": round_number,
        "policy": "semantic-policy.json",
        "labels": str(path),
        "targets": targets,
    }


def location(item: dict) -> tuple:
    start, end = item.get("start"), item.get("end")
    if (start, end) != (None, None) and not (
        type(start) is int and type(end) is int and 0 <= start < end
    ):
        raise ValueError("Invalid UTF-8 range")
    if not isinstance(item["artifact"], str):
        raise ValueError("Invalid artifact")
    return item["artifact"], start, end


def index_plan(plan: dict, side: str, rounds: int) -> dict:
    if not 1 <= rounds <= 100 or not all(
        plan.get(k) for k in ("policy", "split", "labels", "targets")
    ):
        raise ValueError("Provide provenance, split, targets and 1 to 100 rounds")
    index = defaultdict(list)
    identities = set()
    for i, item in enumerate(plan["targets"]):
        identity = tuple(
            item[k] for k in ("case", "revision", "target", "rule", "question")
        )
        if (
            not all(isinstance(k, str) and k for k in identity)
            or identity in identities
        ):
            raise ValueError(f"Invalid or duplicate identity: {identity}")
        identities.add(identity)
        if item["expected"] not in ("finding", "clean", "incomplete"):
            raise ValueError("Invalid reference label")
        source = item | item.get(side, {})
        for r in range(1, rounds + 1):
            key = (
                source.get("trial", item["case"]),
                item["rule"],
                r,
                item["question"],
                *location(source),
            )
            index[key].append((i, r))
    return index


def answers(row: dict, errors: list, gated: bool = False) -> Iterator[tuple]:
    for decision in row["decisions"]:
        if not isinstance(decision, dict) or not isinstance(
            decision.get("answers"), list
        ):
            errors.append(["invalid decision", decision])
            continue
        gates = [
            a[1]
            for a in decision["answers"]
            if isinstance(a, list) and len(a) == 2 and a[0] == "sufficient"
        ]
        if gated and len(gates) > 1:
            errors.append(["duplicate sufficiency score", decision])
        for answer in decision["answers"]:
            try:
                question, score = answer
                if (
                    not isinstance(question, str)
                    or type(score) not in (int, float)
                    or not 0 <= score <= 1
                ):
                    raise ValueError("Invalid question or score")
                if gated and question == "sufficient":
                    continue
                span = (decision.get("targets") or {}).get(
                    question, decision.get("target")
                )
                logical = question
                if row["rule"] == RULE and re.fullmatch(
                    r"terminology_[0-9]+", question
                ):
                    span = decision["targets"][question]
                    logical = "terminology"
                source = dict(artifact=decision["artifact"], **(span or {}))
                yield (
                    (logical, *location(source)),
                    {
                        "source": source,
                        "question": question,
                        "score": score,
                        **(
                            {"sufficient": gates[0]}
                            if gated and len(gates) == 1
                            else {}
                        ),
                        "request_id": decision.get("request_id"),
                    },
                )
            except (KeyError, ValueError, TypeError, AttributeError) as exc:
                errors.append([str(exc), answer])


def match(
    plan: dict, side: str, rounds: int, rows: list, comments: bool, errors: list
) -> dict:
    index = index_plan(plan, side, rounds)
    evidence = defaultdict(list)
    outcomes = defaultdict(list)
    for row in rows:
        try:
            if comments:
                key = (row["file"], row["rule"], 1)
                items = [(("judgment", row["file"], None, None), row)]
                outcome = row["actual"]
            else:
                key = (row["case"], row["rule"], row["round"])
                outcome = row["outcome"]
                items = answers(
                    row,
                    errors,
                    side == "replay" and "sufficiency" in plan["targets"][0],
                )
            if type(key[2]) is not int or not isinstance(outcome, str):
                raise ValueError("Invalid trial")
            outcomes[key].append(outcome)
            for suffix, answer in items:
                full = key + suffix
                if full not in index:
                    errors.append(["extra answer", full, answer])
                else:
                    evidence[full].append(answer)
        except (KeyError, TypeError, ValueError) as exc:
            errors.append([str(exc), row])
    planned = {key[:3] for key in index}
    for key, values in outcomes.items():
        if key not in planned or len(values) > 1:
            errors.append(["extra or duplicate trial", key, values])
    results = {}
    for key, slots in index.items():
        found = evidence[key]
        status = outcomes[key[:3]]
        actual = "unresolved"
        reason = None
        if len(slots) > 1:
            reason = "ambiguous"
        elif not found:
            reason = "missing answer" if status else "missing trial"
        elif len(found) > 1:
            reason = "duplicate"
        elif comments:
            if found[0]["actual"] in ("finding", "clean", "incomplete"):
                actual = found[0]["actual"]
            else:
                reason = "failed"
        else:
            cutoff = plan["targets"][slots[0][0]]["cutoff"]
            if type(cutoff) not in (float, int) or not 0 < cutoff <= 1:
                raise ValueError("Invalid cutoff")
            actual = "finding" if found[0]["score"] >= cutoff else "clean"
        for slot in slots:
            results[slot] = {
                "actual": actual,
                "reason": reason,
                "outcomes": status,
                "evidence": found,
            }
    return results


def accounting_summary(ledger: dict, errors: list, rows: list) -> dict | None:
    entries = ledger.get("entries")
    if ledger.get("planning") or not isinstance(entries, list):
        errors.append(["invalid execution ledger"])
        return None
    attempts = {}
    for entry in entries:
        try:
            request = entry["context"]["request_id"]
            attempt = entry["attempt"]
            if type(request) is not int or type(attempt) is not int or attempt < 0:
                raise ValueError("Invalid request or attempt")
            if (request, attempt) in attempts:
                raise ValueError("Duplicate attempt")
            attempts[request, attempt] = entry
        except (KeyError, TypeError, ValueError) as exc:
            errors.append([str(exc), entry])
    # Reuse has no attempt. A dangling request ID cannot establish zero cost.
    requests = {request for request, _ in attempts}
    covered = set(requests)
    reuses = ledger.get("reuse", [])
    if not isinstance(reuses, list):
        errors.append(["invalid reuse list"])
        reuses = []
    for reuse in reuses:
        try:
            covered.add(reuse["context"]["request_id"])
        except (KeyError, TypeError) as exc:
            errors.append(["invalid reuse", str(exc), reuse])
    missing = set()
    for row in rows:
        if not isinstance(row, dict) or not isinstance(row.get("decisions"), list):
            continue
        for decision in row["decisions"]:
            if isinstance(decision, dict):
                request = decision.get("request_id")
                if type(request) is not int or request not in covered:
                    missing.add(str(request))
    if missing:
        errors.append(["missing ledger requests", sorted(missing)])
    # Attempts are numbered from zero. Arrival order can differ from retry order.
    last = Counter()
    for request, attempt in attempts:
        last[request] = max(last[request], attempt + 1)
    gaps = sum(last.values()) - len(attempts)
    if gaps:
        errors.append(["missing ledger attempts", gaps])
    distinct = len(entries) == len(attempts)
    valid = distinct and not missing and not gaps
    summary = {
        k: ledger.get(k)
        for k in (
            "assumptions",
            "cached_decisions",
            "reuse",
            "budget_skipped",
            "entries",
        )
    }
    summary["requests"] = len(requests)
    summary["models"] = sorted(
        {e["model"] for e in attempts.values() if isinstance(e.get("model"), str)}
    )
    for field in ("reported_usd", "estimated_usd"):
        costs = [e.get(field) for e in attempts.values()]
        known = [v for v in costs if type(v) in (int, float) and 0 <= v < float("inf")]
        summary[field] = sum(known) if valid and len(known) == len(entries) else None
        if field == "reported_usd":
            summary["unknown_charges"] = len(entries) - len(known) + len(missing) + gaps
            summary["reported_subtotal_usd"] = (
                sum(known) if known and distinct else None
            )
    return summary


def load_json(path: Path, errors: list) -> object:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, OSError) as exc:
        errors.append([str(path), str(exc)])
        return None


def load_run(folder: Path, comments: bool) -> tuple:
    errors = []
    filename = "comment-calibration-comparison.json" if comments else "trials.json"
    data = load_json(folder / filename, errors)
    policy = folder / "policy.json"
    configuration = load_json(policy, errors) if policy.exists() else None
    if comments:
        ledger = load_json(folder / "comment-calibration-accounting.json", errors)
        if ledger is not None and not isinstance(ledger, dict):
            errors.append(["invalid comment accounting"])
    else:
        ledger = data if isinstance(data, dict) else None
    rows = data.get("trials") if isinstance(data, dict) else data
    if not isinstance(rows, list):
        errors.append(["missing trials", filename])
        rows = []
    accounting = None
    if isinstance(ledger, dict):
        accounting = accounting_summary(ledger, errors, rows)
    warnings = []
    if accounting and accounting["cached_decisions"]:
        warnings.append(
            "Cached judgments can hide changes. Use separate empty caches "
            "for independent runs."
        )
    return rows, {
        "warnings": warnings,
        "folder": str(folder),
        "configuration": configuration,
        "accounting": accounting,
        "errors": errors,
    }


def precision(caught: int, false_alarms: int) -> float | None:
    findings = caught + false_alarms
    return caught / findings if findings else None


def compare(plan: dict, rounds: int, folders: dict, comments: bool = False) -> dict:
    runs = {}
    results = {}
    for side, folder in folders.items():
        rows, run = load_run(folder, comments)
        if "model" in plan:
            models = (run["accounting"] or {}).get("models", [])
            if any(model != plan["model"] for model in models):
                run["errors"].append(["Model differs from plan", models])
        if (
            plan.get("format") == "comments"
            and run["configuration"] != plan["policy"]["configuration"]
        ):
            run["warnings"].append("Check missing or changed policy against the plan.")
        results[side] = match(plan, side, rounds, rows, comments, run["errors"])
        runs[side] = run
    counts = Counter()
    unique = defaultdict(set)
    pairs = []
    for i, item in enumerate(plan["targets"]):
        identity = tuple(item[k] for k in ("case", "target", "rule", "question"))
        expected = item["expected"]
        for r in range(1, rounds + 1):
            pair: dict = {**item, "round": plan["comment_round"] if comments else r}
            flags = []
            if expected == "finding":
                flags.append("positives")
            for side, observations in results.items():
                result = observations[i, r]
                pair[side] = {**result, "mapping": item.get(side)}
                actual = result["actual"]
                if actual == "finding":
                    flags.append(
                        side + ("_caught" if expected == "finding" else "_false_alarm")
                    )
                if actual == "unresolved" or (
                    actual == "incomplete" and expected != "incomplete"
                ):
                    flags.append(side + "_unresolved")
            before, after = pair["baseline"]["actual"], pair["candidate"]["actual"]
            if before != after:
                flags.append(
                    "gain"
                    if after == expected and pair["baseline"]["reason"] is None
                    else "regression"
                    if before == expected
                    else "changed"
                )
            for flag in flags:
                counts[flag] += 1
                unique[flag].add(identity)
            pair["flags"] = flags
            pairs.append(pair)
    for key in ("positives", "gain", "regression", "changed"):
        counts[key] += 0
    for side, run in runs.items():
        for metric in ("caught", "false_alarm", "unresolved"):
            counts[f"{side}_{metric}"] += 0
        run["precision"] = precision(
            counts[side + "_caught"], counts[side + "_false_alarm"]
        )
        run["recall"] = (
            counts[side + "_caught"] / counts["positives"]
            if counts["positives"]
            else None
        )
    return {
        "policy": plan["policy"],
        "labels": plan["labels"],
        "split": plan["split"],
        "rounds": rounds,
        "counts": counts,
        "unique": {k: len(unique[k]) for k in counts},
        "runs": runs,
        "pairs": pairs,
    }


def describe(result: dict) -> str:
    if result["reason"]:
        return result["reason"]
    evidence = result["evidence"][0]
    if "score" not in evidence:
        return result["actual"]
    source = evidence["source"]
    return (
        f"{result['actual']} {evidence['score']} "
        f"at {source['artifact']}:{source.get('start', '?')}"
    )


def display(value: object) -> str:
    return "unknown" if value is None else str(value)


def readable(report: dict) -> str:
    counts = report["counts"]
    unique = report["unique"]
    rounds = sorted({p["round"] for p in report["pairs"]})
    lines = [
        f"Split {report['split']}, rounds {rounds}",
        (
            f"Gains {counts['gain']}, regressions {counts['regression']} "
            f"({unique['gain']} and {unique['regression']} distinct)"
        ),
    ]
    for side, run in report["runs"].items():
        ledger = run["accounting"] or {}
        lines.extend(f"{side}: {error[0]}" for error in run["errors"])
        policy = run["configuration"]
        decisions = policy.get("decisions") if isinstance(policy, dict) else None
        model = decisions.get("model") if isinstance(decisions, dict) else None
        lines.extend(f"{side}: {warning}" for warning in run["warnings"])
        models = ledger.get("models") or [display(model)]
        lines.append(
            f"{side} ({', '.join(models)}, "
            f"cached {display(ledger.get('cached_decisions'))}): "
            f"{counts[side + '_caught']}/{counts['positives']} caught "
            f"({unique[side + '_caught']}/{unique['positives']} distinct), "
            f"recall {display(run['recall'])}, precision {display(run['precision'])}, "
            f"{counts[side + '_false_alarm']} false alarms, "
            f"{counts[side + '_unresolved']} unresolved, "
            f"{len(run['errors'])} input errors, "
            f"USD reported {display(ledger.get('reported_usd'))}, "
            f"estimated {display(ledger.get('estimated_usd'))}"
        )
    for pair in report["pairs"]:
        before, after = pair["baseline"], pair["candidate"]
        if before["actual"] != after["actual"] or after["actual"] != pair["expected"]:
            lines.append(
                f"{pair['case']}@{pair['revision']} {pair['target']} "
                f"{pair['rule']}/{pair['question']} round {pair['round']} "
                f"expected {pair['expected']}: "
                f"{describe(before)} -> {describe(after)}"
            )
    return "\n".join(lines) + "\n"


def probability(value: object) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and 0 <= value <= 1
    )


def diagnose(item: dict, result: dict, r: int, cutoff: float) -> tuple[str, str | None]:
    trace = item.get("trace", {}).get(str(r), {})
    for stage in (
        "discovery",
        "extraction",
        "selection",
        "context",
        "budget",
        "provider",
    ):
        if trace.get(stage):
            if result["reason"] is None and stage != "context":
                raise ValueError(f"{item['case']}: {stage} contradicts saved score")
            if stage != "context" or result["reason"]:
                return "unresolved", stage
    if result["reason"]:
        return "unresolved", "unknown"
    evidence = result["evidence"][0]
    score = evidence["score"]
    if "sufficiency" in item:
        sufficient = evidence.get("sufficient")
        if not probability(sufficient):
            return "unresolved", "unknown"
        if sufficient < item["sufficiency"]:
            return "incomplete", "context" if trace.get("context") else "sufficiency"
    if score >= cutoff:
        if "max_per_1000_words" in item:
            words = evidence["source"].get("words")
            if type(words) is not int or words < 0:
                raise ValueError("Save the document word count for frequency replay")
            if words == 0 or 1000 / words <= item["max_per_1000_words"]:
                return "clean", "document frequency"
        return "finding", None
    if score > item.get("clean_max", 1):
        return "incomplete", "context" if trace.get("context") else "threshold"
    if item["expected"] != "finding":
        return "clean", None
    if trace.get("context"):
        return "clean", "context"
    recoverable = score > item.get("clean_max", 0)
    return "clean", "threshold" if recoverable else "model judgment"


def trial_name(item: dict) -> str:
    return item.get("replay", {}).get("trial", item.get("trial", item["case"]))


def replay(samples: list, cutoff: float, limits: dict, configured: bool) -> dict:
    targets = []
    documents = defaultdict(list)
    counts = Counter(positives=0, caught=0, false_alarms=0, unresolved=0)
    for item, r, result in samples:
        actual, stage = diagnose(item, result, r, cutoff)
        trial = trial_name(item), r
        expected = item["expected"]
        counts["positives"] += expected == "finding"
        counts["caught"] += actual == expected == "finding"
        counts["false_alarms"] += actual == "finding" and expected != "finding"
        counts["unresolved"] += actual == "unresolved" or (
            actual == "incomplete" and expected != "incomplete"
        )
        targets.append(
            {
                **item,
                "round": r,
                "actual": actual,
                "stage": stage,
                "evidence": result["evidence"],
                "reason": result["reason"],
                "outcomes": result["outcomes"],
            }
        )
        documents[trial].append(targets[-1])
    for trial, entries in documents.items():
        outcomes = entries[0]["outcomes"]
        if len(entries) == 1 and outcomes == ["budget_skipped"]:
            target = entries[0]
            if target["stage"] == "unknown" and target["reason"] == "missing answer":
                target["stage"] = "budget"
        if (
            not configured
            or len(outcomes) != 1
            or outcomes[0] in ("failed", "budget_skipped")
        ):
            continue
        actuals = {entry["actual"] for entry in entries}
        if "unresolved" in actuals and "finding" not in actuals:
            continue
        expected_outcome = (
            "violation"
            if "finding" in actuals
            else ("abstained" if "incomplete" in actuals else "clean")
        )
        if outcomes[0] != expected_outcome:
            raise ValueError(
                f"{trial}: cannot reproduce outcome, check policy and targets"
            )
    recall = counts["caught"] / counts["positives"] if counts["positives"] else None
    failed = []
    if recall is None or recall < limits["min_recall"]:
        failed.append("min_recall")
    failed.extend(
        "max_" + name
        for name in ("false_alarms", "unresolved")
        if counts[name] > limits["max_" + name]
    )
    return {
        "cutoff": cutoff,
        "counts": counts,
        "recall": recall,
        "precision": precision(counts["caught"], counts["false_alarms"]),
        "failed": failed,
        "targets": targets,
    }


def reporting_policy(items: list, config: dict, identity: dict) -> dict:
    first = items[0]
    configured = first["cutoff"]
    keys = (
        "rule",
        "question",
        "cutoff",
        "sufficiency",
        "clean_max",
        "max_per_1000_words",
    )
    policy = {k: first.get(k) for k in keys}
    if any(any(t.get(k) != policy[k] for k in keys) for t in items):
        raise ValueError("Use one rule, question and reporting policy per replay")
    if (
        first["rule"] == "omnicaliber/unslop-decision-model"
        and "max_per_1000_words" not in first
    ):
        raise ValueError("Supply the detector maximum per 1000 words")
    if first["rule"] == RULE and any(
        k in first for k in ("sufficiency", "clean_max", "max_per_1000_words")
    ):
        raise ValueError("Glossary replay uses a single violation cutoff")
    if "max_per_1000_words" in first:
        maximum = first["max_per_1000_words"]
        if type(maximum) not in (float, int) or not 0 <= maximum < float("inf"):
            raise ValueError("Check document frequency maximum")
        trials = {trial_name(t) for t in items}
        if len(trials) != len(items):
            raise ValueError("Use one target per document for frequency replay")
    if config.get("decisions", {}).get("model", identity["model"]) != identity["model"]:
        raise ValueError("Policy model changed, obtain fresh judgments")
    if first["rule"] == RULE and first["question"] != "terminology":
        raise ValueError("Use the logical glossary question terminology")
    if first["rule"] == RULE and config:
        language = config["rules"][RULE]["options"]["language"]
        if language["threshold"] != configured:
            raise ValueError("Use the configured glossary threshold")
        if str(language.get("batch_size", 1)) != str(identity["grouping"]):
            raise ValueError("Batch size changed, obtain fresh judgments")
    if first["rule"] == "omnicaliber/unslop-decision-model":
        question = first["question"]
        maximum = 1.5 if question in ("puffery", "false_revelation") else 2
        if first["max_per_1000_words"] != maximum:
            raise ValueError(f"Use the {question} maximum of {maximum} per 1000 words")
        if config:
            detectors = config["rules"][first["rule"]]["options"]["detectors"]
            if set(detectors) != {question}:
                raise ValueError("Use one configured detector with its saved cutoff")
            threshold = detectors[question].get("threshold")
            if threshold is None:
                raise ValueError(
                    "Record the detector's explicit threshold in policy.json"
                )
            if threshold != configured:
                raise ValueError("Use the configured detector threshold")
    if "sufficiency" in first and first["question"] != "violation":
        raise ValueError("Use violation with a separate sufficient answer")
    if "sufficiency" in first and not probability(first["sufficiency"]):
        raise ValueError("Check sufficiency cutoff")
    return policy


def tune(plan: dict, folder: Path, rounds: int, settings: dict, verify: bool) -> dict:
    if plan.get("format") == "comments":
        raise ValueError(
            "Categorical reports lack sufficient and violation scores for tuning"
        )
    split = "heldout" if verify else "development"
    if plan["split"] != split:
        raise ValueError(f"Expected {split} plan")
    rows, run = load_run(folder, False)
    identity = json.loads((folder / "identity.json").read_text(encoding="utf-8"))
    for key in (
        {"model", "prompt", "evidence", "grouping"}
        | identity.keys()
        | plan["identity"].keys()
    ):
        if not identity.get(key) or identity[key] != plan["identity"].get(key):
            raise ValueError(f"Check {key} identity and obtain fresh judgments")
    models = (run["accounting"] or {}).get("models", [])
    if any(model != identity["model"] for model in models):
        raise ValueError("Ledger model changed, obtain fresh judgments")
    items = plan["targets"]
    policy = reporting_policy(items, run["configuration"] or {}, identity)
    configured = policy["cutoff"]
    cases = sorted({t["case"] for t in items})
    trials = sorted({trial_name(t) for t in items})
    contract = {
        "policy": plan["policy"],
        "reporting": policy,
        "rounds": rounds,
        "configuration": run["configuration"],
        "request": {k: v for k, v in identity.items() if k != "evidence"},
    }
    if verify:
        if settings["split"] != "development" or settings["contract"] != contract:
            raise ValueError("Use the development report for this policy and model")
        if set(settings["cases"]).intersection(cases):
            raise ValueError("Keep related cases together in one split")
        if (
            set(settings["trials"]).intersection(trials)
            or settings["identity"]["evidence"] == identity["evidence"]
        ):
            raise ValueError("Use distinct held-out trials and evidence")
        if settings["choice"] is None:
            raise ValueError("No qualifying development cutoff to verify")
        qualified = next(
            (r["cutoff"] for r in settings["results"] if not r["failed"]), None
        )
        if settings["choice"] != qualified or settings["run"]["errors"]:
            raise ValueError("Verify the original development choice")
        cutoffs = [settings["choice"]]
    else:
        cutoffs = settings["cutoffs"]
    limits = settings["limits"]
    if set(limits) != {"min_recall", "max_false_alarms", "max_unresolved"}:
        raise ValueError("Use only min_recall, max_false_alarms and max_unresolved")
    if not isinstance(cutoffs, list):
        raise ValueError("Supply cutoffs in preference order")
    if not probability(limits["min_recall"]) or any(
        type(limits[k]) is not int or limits[k] < 0
        for k in ("max_false_alarms", "max_unresolved")
    ):
        raise ValueError("Supply recall in [0,1] and nonnegative count limits")
    if not cutoffs or not all(probability(c) and c > 0 for c in [configured, *cutoffs]):
        raise ValueError("Supply cutoffs in (0,1]")
    if policy["clean_max"] is not None and (
        not probability(policy["clean_max"])
        or policy["clean_max"] >= min(configured, *cutoffs)
    ):
        raise ValueError("Keep the clean boundary below every violation cutoff")
    matched = match(plan, "replay", rounds, rows, False, run["errors"])
    samples = [(items[i], r, result) for (i, r), result in matched.items()]
    baseline = replay(samples, configured, limits, True)
    results = [replay(samples, c, limits, False) for c in cutoffs]
    choice = next((row["cutoff"] for row in results if not row["failed"]), None)
    return {
        "split": split,
        "contract": contract,
        "cases": cases,
        "trials": trials,
        "identity": identity,
        "labels": plan["labels"],
        "run": run,
        "fallback_usd": None,
        "limits": limits,
        "configured": baseline,
        "results": results,
        "choice": None if run["errors"] else choice,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    make = commands.add_parser("prepare", help="write glossary suites and plans")
    make.add_argument("data", type=Path)
    make.add_argument("folder", type=Path)
    make.add_argument("size", type=int)
    make.add_argument("cutoff", type=float)
    comments = commands.add_parser(
        "prepare-comments", help="freeze categorical file judgments"
    )
    comments.add_argument("labels", type=Path)
    comments.add_argument("policy", type=Path)
    comments.add_argument("folder", type=Path)
    comments.add_argument("--model", required=True)
    grouping = comments.add_mutually_exclusive_group(required=True)
    grouping.add_argument("--split", choices=("development", "heldout"))
    grouping.add_argument("--mapping", type=Path)
    score = commands.add_parser(
        "score", help="rescore saved glossary trials at cutoffs"
    )
    score.add_argument("split", type=Path)
    score.add_argument("rounds", type=int)
    score.add_argument("cutoffs", nargs="+", type=float)
    diff = commands.add_parser(
        "diff",
        help="compare saved decisions against a frozen plan offline",
        description="Read trials.json and optional policy.json in each run folder. "
        "See SKILL.md for plan fields.",
    )
    diff.add_argument(
        "plan",
        type=Path,
        help="plan.json from prepare, or comment labels with --comments",
    )
    diff.add_argument("baseline", type=Path)
    diff.add_argument("candidate", type=Path)
    diff.add_argument(
        "--rounds", type=int, help="planned fresh rounds (required for trials)"
    )
    diff.add_argument(
        "--comments",
        choices=("development", "heldout"),
        help="split for a single pair of comment calibration reports",
    )
    diff.add_argument("--round", type=int, help="round number for categorical reports")
    diff.add_argument(
        "--text", action="store_true", help="print a short summary instead of JSON"
    )
    tuning = commands.add_parser("tune", help="select or verify one cutoff offline")
    tuning.add_argument("plan", type=Path)
    tuning.add_argument("folder", type=Path)
    tuning.add_argument("--rounds", type=int, required=True)
    mode = tuning.add_mutually_exclusive_group(required=True)
    mode.add_argument("--search", type=Path, help="ordered cutoffs and limits")
    mode.add_argument("--verify", type=Path, help="frozen development report")
    args = parser.parse_args()
    if args.command == "tune":
        try:
            report = tune(
                json.loads(args.plan.read_text(encoding="utf-8")),
                args.folder,
                args.rounds,
                json.loads((args.search or args.verify).read_text(encoding="utf-8")),
                bool(args.verify),
            )
        except (
            OSError,
            ValueError,
            TypeError,
            KeyError,
            IndexError,
            AttributeError,
        ) as exc:
            parser.error(f"Cannot replay saved judgments: {exc}")
        json.dump(report, sys.stdout, indent=2)
        if report["run"]["errors"]:
            raise SystemExit(2)
        if report["choice"] is None:
            raise SystemExit(1)
        return
    if args.command == "diff":
        if args.comments and (args.round is None or args.rounds is not None):
            parser.error("Use --round with --comments for a single round")

        try:
            plan = (
                comment_plan(args.plan, args.comments, args.round)
                if args.comments
                else read_input(args.plan)
            )
            categorical = bool(args.comments) or plan.get("format") == "comments"
            if categorical:
                if (
                    args.rounds is not None
                    or args.round is None
                    or not 1 <= args.round <= 100
                ):
                    parser.error("Use --round from 1 to 100 for categorical comments")
                plan["comment_round"] = args.round
            elif args.rounds is None or args.round is not None:
                parser.error("Use --rounds for trials, including interrupted runs")
            report = compare(
                plan,
                1 if categorical else args.rounds,
                {"baseline": args.baseline, "candidate": args.candidate},
                categorical,
            )
        except (KeyError, TypeError, ValueError, OSError, AttributeError) as exc:
            parser.error(f"Invalid comparison input: {exc}")
        if args.text:
            sys.stdout.write(readable(report))
        else:
            json.dump(report, sys.stdout, indent=2)
        if any(run["errors"] for run in report["runs"].values()) or any(
            pair[side]["reason"] for pair in report["pairs"] for side in report["runs"]
        ):
            raise SystemExit(2)
        return
    if args.command in ("prepare", "prepare-comments"):
        try:
            if args.command == "prepare":
                prepare(read_input(args.data), args.folder, args.size, args.cutoff)
            else:
                prepare_comments(
                    args.labels,
                    args.policy,
                    args.folder,
                    args.split,
                    read_input(args.mapping) if args.mapping else None,
                    args.model,
                )
        except (KeyError, TypeError, ValueError, OSError, AttributeError) as exc:
            parser.error(f"Cannot prepare plan: {exc}")
        return
    labels = read_array(args.split / "labels.json")
    paths = sorted(p for p in args.split.iterdir() if p.name.isdecimal())
    if len(paths) != 2 or paths[0].name != "1":
        parser.error("Expected size 1 and one comparison directory")
    reports = {}
    errors = {}
    for path in paths:
        try:
            rows = json.loads((path / "trials.json").read_text(encoding="utf-8"))
            if isinstance(rows, dict):
                rows = rows.get("trials")
            if not isinstance(rows, list):
                raise ValueError("Expected a trials array")
        except (OSError, ValueError) as error:
            errors[path.name] = f"{path / 'trials.json'}: {error}"
            rows = []
        reports[path.name] = [
            summarize(rows, labels, args.rounds, t) for t in args.cutoffs
        ]
    if errors:
        reports["input_errors"] = errors
    json.dump(reports, sys.stdout, indent=2)
    if errors:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
