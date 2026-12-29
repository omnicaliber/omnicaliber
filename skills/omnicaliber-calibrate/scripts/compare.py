"""Prepare paired glossary suites and score saved CLI trials offline."""

import argparse
import json
import sys
from collections import Counter
from pathlib import Path

RULE = "omnicaliber/ubiquitous-language-decision-model"
DOCUMENT = "sample.txt"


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

    folder.mkdir(parents=True)
    for split, (cases, labels) in prepared.items():
        root = folder / split
        root.mkdir()
        write(root / "labels.json", labels)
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
            write(path / "policy.json", policy)
            write(path / "suite.json", {"config": "policy.json", "cases": cases})


def write(path: Path, value: object) -> None:
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def read_array(path: Path) -> list:
    data = json.loads(path.read_text(encoding="utf-8"))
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
        for decision in row["decisions"]:
            if decision["artifact"] != DOCUMENT:
                raise ValueError(f"Unexpected artifact in {key}")
            for question, value in decision["answers"]:
                span = (
                    decision["target"]
                    if question == "terminology"
                    else decision["targets"][question]
                )
                target = (*key, span["start"], span["end"])
                if (
                    target in scores
                    or type(value) not in (float, int)
                    or not 0 <= value <= 1
                ):
                    raise ValueError(f"Duplicate or invalid score at {target}")
                scores[target] = value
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    make = commands.add_parser("prepare")
    make.add_argument("data", type=Path)
    make.add_argument("folder", type=Path)
    make.add_argument("size", type=int)
    make.add_argument("cutoff", type=float)
    score = commands.add_parser("score")
    score.add_argument("split", type=Path)
    score.add_argument("rounds", type=int)
    score.add_argument("cutoffs", nargs="+", type=float)
    args = parser.parse_args()
    if args.command == "prepare":
        data = json.loads(args.data.read_text(encoding="utf-8"))
        prepare(data, args.folder, args.size, args.cutoff)
        return
    labels = read_array(args.split / "labels.json")
    paths = sorted(p for p in args.split.iterdir() if p.name.isdecimal())
    if len(paths) != 2 or paths[0].name != "1":
        parser.error("Expected size 1 and one comparison directory")
    reports = {}
    errors = {}
    for path in paths:
        try:
            rows = read_array(path / "trials.json")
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
