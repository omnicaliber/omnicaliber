"""Plan controlled requests and compare saved observations without a provider."""

import argparse
import hashlib
import json
import runpy
import sys
from collections import Counter, defaultdict
from decimal import Decimal
from pathlib import Path

helper = runpy.run_path(str(Path(__file__).with_name("compare.py")))
location = helper["location"]
trial_name = helper["trial_name"]
probability = helper["probability"]


def digest(value: object) -> str:
    return hashlib.sha256(
        json.dumps(value, sort_keys=True, allow_nan=False).encode()
    ).hexdigest()


def groups(items: list, mode: str) -> list:
    buckets = defaultdict(list)
    for i, item in enumerate(items):
        key = (
            trial_name(item),
            item["case"],
            item["revision"],
            item["rule"],
            item["artifact"],
        )
        if mode == "questions":
            key += (item["target"], item["start"], item["end"])
        elif mode == "single" or mode == "window":
            key += (i,)
        else:
            key += (item["question"],)
        buckets[key].append(i)
    return list(buckets.values())


def schedule(plan: dict, study: dict, sources: dict) -> dict:
    items = plan["targets"]
    rounds = study["rounds"]
    if not items or type(rounds) is not int or not 1 <= rounds <= 100:
        raise ValueError("Provide targets and 1 to 100 rounds")
    if not all((plan["split"], plan["labels"], plan["policy"], study["model"])):
        raise ValueError("Missing provenance")
    for field in ("retries", "attempt_micros"):
        if type(study[field]) is not int or study[field] < 0:
            raise ValueError(field)
    seen = set()
    candidates = []
    for item in items:
        identity = tuple(
            item[k] for k in ("case", "revision", "rule", "target", "question")
        )
        if identity in seen or not all(identity):
            raise ValueError("Duplicate or empty target identity")
        seen.add(identity)
        if item["expected"] not in (
            "finding",
            "clean",
            "incomplete",
            None,
        ) or not probability(item["cutoff"]):
            raise ValueError("Invalid label or cutoff")
        if not study["prompts"][item["question"]]:
            raise ValueError("Missing question prompt")
        path, start, end = location(item)
        source = sources[trial_name(item)]
        if (
            path != source["path"]
            or start is None
            or end > len(source["text"].encode())
        ):
            raise ValueError("Invalid source location")
        candidates.append(source["text"].encode()[start:end].decode())
        for first, last in item.get("evidence", []):
            if not 0 <= first < last <= len(source["text"].encode()):
                raise ValueError("Invalid evidence span")
    for a, b in study.get("edits", []):
        if (
            any(type(j) is not int or not 0 <= j < len(items) for j in (a, b))
            or a == b
            or candidates[a] != candidates[b]
            or items[a]["question"] != items[b]["question"]
            or items[a]["rule"] != items[b]["rule"]
            or items[a]["cutoff"] != items[b]["cutoff"]
            or None in (items[a]["expected"], items[b]["expected"])
        ):
            raise ValueError("Edits need paired labeled questions on identical text")
    modes = {"single": "single"}
    if any(len(g) > 1 for g in groups(items, "questions")):
        modes["questions"] = "single"
    if "radius" in study:
        if type(study["radius"]) is not int or study["radius"] < 0:
            raise ValueError("Invalid byte radius")
        modes["window"] = "single"
    if any(len(g) > 1 for g in groups(items, "four")):
        modes["four"] = "single"
        for offset in range(1, 4):
            modes[f"rotate{offset}"] = "four"
    if "contains" in study:
        if not isinstance(study["contains"], str) or not study["contains"]:
            raise ValueError("Expected a literal filter")
        modes["filter"] = "four" if "four" in modes else "single"
    requests = {}
    excluded = []
    frozen = digest([plan, study, sources])
    for mode in modes:
        for group in groups(items, mode):
            if mode == "filter":
                excluded.extend(
                    i for i in group if study["contains"] not in candidates[i]
                )
                group = [i for i in group if study["contains"] in candidates[i]]
            size = len(group) if mode == "questions" else 4
            for start in range(0, len(group), size):
                batch = group[start : start + size]
                if mode.startswith("rotate"):
                    offset = int(mode[-1]) % len(batch)
                    batch = batch[offset:] + batch[:offset]
                text = sources[trial_name(items[batch[0]])]["text"].encode()
                left, right = 0, len(text)
                if mode == "window":
                    left = max(0, items[batch[0]]["start"] - study["radius"])
                    right = min(right, items[batch[0]]["end"] + study["radius"])
                    while left and text[left] & 192 == 128:
                        left += 1
                    while right < len(text) and text[right] & 192 == 128:
                        right -= 1
                tasks = []
                for i in batch:
                    item = items[i]
                    tasks.append(
                        {
                            "candidate": candidates[i],
                            "start": item["start"],
                            "end": item["end"],
                            "question": item["question"],
                            "prompt": study["prompts"][item["question"]],
                        }
                    )
                payload = {
                    "model": study["model"],
                    "policy": plan["policy"],
                    "context": text[left:right].decode(),
                    "origin": left,
                    "tasks": tasks,
                }
                for r in range(1, rounds + 1):
                    key = digest([frozen, mode, r, batch, payload])
                    requests[key] = {
                        "mode": mode,
                        "round": r,
                        "batch": batch,
                        "payload": payload,
                    }
    attempts = len(requests) * (1 + study["retries"])
    return {
        "frozen": frozen,
        "controls": modes,
        "excluded": excluded,
        "planned": len(requests),
        "max_attempts": attempts,
        "max_micros": attempts * study["attempt_micros"],
        "requests": requests,
    }


def collect(requests: dict, rows: list, errors: list, study: dict) -> tuple:
    records = defaultdict(list)
    samples = Counter()
    for row in rows:
        if isinstance(row, dict) and isinstance(row.get("sample"), str):
            samples[row["sample"]] += 1
        if (
            not isinstance(row, dict)
            or not isinstance(row.get("id"), str)
            or row["id"] not in requests
        ):
            errors.append(["unexpected request", row])
            continue
        records[row["id"]].append(row)
    totals = defaultdict(Counter)
    results = {}
    for key, req in requests.items():
        total = totals[req["mode"]]
        total["planned"] += 1
        if len(records[key]) != 1:
            errors.append(["missing or duplicate request", key, records[key]])
            total["unknown"] += 1
            continue
        row = records[key][0]
        attempts = row.get("attempts")
        if isinstance(attempts, list):
            total["attempts"] += len(attempts)
            if len(attempts) > study["retries"] + 1:
                errors.append(["retry limit exceeded", key])
            for charge in attempts:
                if type(charge) is int and charge >= 0:
                    total["known_micros"] += charge
                    if charge > study["attempt_micros"]:
                        errors.append(["estimate exceeded", key])
                else:
                    total["unknown"] += 1
        else:
            total["unknown"] += 1
        sample = row.get("sample")
        if row.get("cached") is True:
            total["cached"] += 1
            errors.append(["cache reuse", key])
            continue
        if (
            row.get("cached") is not False
            or not isinstance(sample, str)
            or not sample
            or samples[sample] != 1
            or not isinstance(attempts, list)
            or not attempts
        ):
            errors.append(["unverified fresh observation", key])
            total["unknown"] += 1
            continue
        total["fresh"] += 1
        answers = defaultdict(list)
        tasks = req["payload"]["tasks"]
        for answer in row["answers"] if isinstance(row.get("answers"), list) else []:
            try:
                slot = answer["slot"]
                if type(slot) is not int or not 0 <= slot < len(tasks):
                    raise ValueError
                task = tasks[slot]
                if any(
                    answer[k] != task[k] or type(answer[k]) is not type(task[k])
                    for k in ("start", "end", "question")
                ):
                    raise ValueError
                if answer["score"] != "defer" and not probability(answer["score"]):
                    raise ValueError
                answers[slot].append(answer["score"])
            except (KeyError, TypeError, ValueError) as exc:
                errors.append(
                    ["invalid slot, span, question or score", key, answer, str(exc)]
                )
        for slot, i in enumerate(req["batch"]):
            if len(answers[slot]) != 1:
                errors.append(["missing or duplicate answer", key, slot, answers[slot]])
            else:
                results[req["mode"], req["round"], i] = answers[slot][0]
    return results, {
        mode: dict(t, charge_micros=None if t["unknown"] else t["known_micros"])
        for mode, t in totals.items()
    }


def score_shift(control: list, variant: list) -> dict | None:
    """Compare same-round differences with both observed repeat ranges."""
    if len(control) < 2 or not all(probability(s) for s in control + variant):
        return None
    base = [Decimal(str(s)) for s in control]
    changed = [Decimal(str(s)) for s in variant]
    deltas = [y - x for x, y in zip(base, changed, strict=True)]
    spread = max(max(base) - min(base), max(changed) - min(changed))
    return {
        "control_range": [min(control), max(control)],
        "variant_range": [min(variant), max(variant)],
        "deltas": [float(d) for d in deltas],
        "largest_repeat_spread": float(spread),
        "beyond_spread": min(deltas) > spread or max(deltas) < -spread,
    }


def compare_runs(plan: dict, study: dict, preview: dict, rows: list) -> dict:
    errors = []
    scores, accounting = collect(preview["requests"], rows, errors, study)
    items = plan["targets"]
    rounds = range(1, study["rounds"] + 1)
    controls = preview["controls"]
    metadata = {}
    for key, req in preview["requests"].items():
        payload = req["payload"]
        left = payload["origin"]
        right = left + len(payload["context"].encode())
        for slot, i in enumerate(req["batch"]):
            evidence = items[i].get("evidence", [])
            metadata[req["mode"], req["round"], i] = {
                "request": key,
                "slot": slot,
                "batch": req["batch"],
                "outside": [
                    span for span in evidence if span[0] < left or span[1] > right
                ],
            }
    outcomes: dict[tuple, dict] = {}
    for mode in controls:
        for r in rounds:
            for i, item in enumerate(items):
                k = mode, r, i
                score = scores.get(k)
                if k not in metadata:
                    status = "excluded"
                elif score is None:
                    status = "missing"
                elif score == "defer":
                    status = "incomplete"
                else:
                    status = "finding" if score >= item["cutoff"] else "clean"
                outcomes[k] = dict(status=status, score=score, **metadata.get(k, {}))
    pairs = []
    summaries = {}
    shifts = []
    edits = []
    for mode, control in controls.items():
        counts = Counter()
        counts["outcomes"] = len(items) * len(rounds)
        for i, item in enumerate(items):
            baseline = [outcomes[control, r, i]["status"] for r in rounds]
            observed = [outcomes[mode, r, i]["status"] for r in rounds]
            if mode != control:
                shift = score_shift(
                    [scores.get((control, r, i)) for r in rounds],
                    [scores.get((mode, r, i)) for r in rounds],
                )
                shifts.append(
                    {"mode": mode, "control": control, "index": i, "comparison": shift}
                )
            counts["varying"] += len(set(observed)) > 1
            counts["different"] += sum(
                x != y for x, y in zip(baseline, observed, strict=True)
            )
            variation = len(set(baseline)) > 1 or len(set(observed)) > 1
            for r in rounds:
                before = outcomes[control, r, i]
                after = outcomes[mode, r, i]
                expected = item["expected"]
                hit = after["status"] == "finding"
                prior = before["status"] == "finding"
                counts[after["status"]] += 1
                change = None
                if expected == "finding":
                    counts["positives"] += 1
                    counts["caught"] += hit
                    if "missing" in (before["status"], after["status"]):
                        counts["unresolved_positive_pairs"] += 1
                    elif prior != hit:
                        change = "recovered" if hit else "newly_missed"
                        counts[change] += 1
                elif expected == "clean" and hit:
                    counts["false_alarms"] += 1
                members_changed = set(before.get("batch", [])) != set(
                    after.get("batch", [])
                )
                requests = preview["requests"]
                unchanged = (
                    "request" in before
                    and "request" in after
                    and requests[before["request"]]["payload"]
                    == requests[after["request"]]["payload"]
                )
                pairs.append(
                    {
                        "index": i,
                        "mode": mode,
                        "round": r,
                        "control": control,
                        "before": before,
                        "after": after,
                        "change": change,
                        "membership_changed": members_changed,
                        "within_changed": after["status"] != observed[0],
                        "control_changed": before["status"] != baseline[0],
                        "unchanged_request": unchanged,
                        "insufficient": unchanged
                        or len(rounds) < 2
                        or bool(before.get("outside") or after.get("outside"))
                        or variation
                        or bool(errors)
                        or not set(observed + baseline) <= {"clean", "finding"}
                        or (mode == "filter" and members_changed),
                    }
                )
        for a, b in study.get("edits", []):
            for r in rounds:
                actual = [outcomes[mode, r, j]["status"] for j in (a, b)]
                expected_pair = [items[j]["expected"] for j in (a, b)]
                edits.append(
                    {
                        "mode": mode,
                        "round": r,
                        "indices": [a, b],
                        "expected": expected_pair,
                        "actual": actual,
                        "passed": actual == expected_pair,
                    }
                )
        summaries[mode] = dict(
            counts,
            recall=counts["caught"] / counts["positives"]
            if counts["positives"]
            else None,
            accounting=accounting.get(
                mode, {"planned": 0, "attempts": 0, "charge_micros": 0}
            ),
        )
    charges = [a["charge_micros"] for a in accounting.values()]
    return {
        "charge_micros": None
        if None in charges or any(e[0] == "unexpected request" for e in errors)
        else sum(charges),
        "planned": preview["planned"],
        "max_micros": preview["max_micros"],
        "frozen": preview["frozen"],
        "targets": items,
        "distinct_targets": len(
            {(t["case"], t["revision"], t["artifact"], t["target"]) for t in items}
        ),
        "summaries": summaries,
        "score_shifts": shifts,
        "pairs": pairs,
        "edits": edits,
        "errors": errors,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("split", type=Path)
    parser.add_argument("study", type=Path)
    parser.add_argument("--answers", type=Path)
    args = parser.parse_args()
    try:
        plan = json.loads((args.split / "plan.json").read_text())
        study = json.loads(args.study.read_text())
        cases = json.loads((args.split / "1/suite.json").read_text())["cases"]
        sources = {case["name"]: case for case in cases}
        if len(sources) != len(cases):
            raise ValueError("Duplicate case")
        report = schedule(plan, study, sources)
        if args.answers:
            rows = json.loads(args.answers.read_text())
            if not isinstance(rows, list):
                raise ValueError("Expected a response array")
            report = compare_runs(plan, study, report, rows)
    except (
        ValueError,
        KeyError,
        TypeError,
        AttributeError,
        IndexError,
        OSError,
    ) as exc:
        parser.error(str(exc))
    json.dump(report, sys.stdout, indent=2)
    if report.get("errors"):
        raise SystemExit(2)


if __name__ == "__main__":
    main()
