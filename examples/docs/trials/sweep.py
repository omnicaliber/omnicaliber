"""Compare cutoffs for one judgment per case using saved trial JSON."""

import argparse
import json
from collections import Counter
from pathlib import Path


def ratio(count: int, total: int) -> float | None:
    return count / total if total else None


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("rule")
    parser.add_argument("question")
    parser.add_argument("cutoffs", nargs="+", type=float)
    args = parser.parse_args()
    if not all(0 < t <= 1 for t in args.cutoffs):
        parser.error("cutoffs must be in (0, 1]")

    excluded: Counter[str] = Counter()
    positives = 0
    samples = []
    for row in json.loads(args.report.read_text(encoding="utf-8")):
        if row["rule"] != args.rule:
            continue
        labels = {"clean", "violation"}
        if row["expected"] not in labels:
            parser.error("unrecognized expected label")
        positives += int(row["expected"] == "violation")
        if row["outcome"] in {"budget_skipped", "failed", "abstained"}:
            excluded[row["outcome"]] += 1
            continue
        if row["outcome"] not in labels:
            parser.error("unrecognized trial label")
        scores = row["scores"]
        if (
            row["fresh_decisions"] != 1
            or set(scores) != {args.question}
            or len(scores[args.question]) != 1
        ):
            parser.error(
                f"{row['case']}: expected one decision with just {args.question}"
            )
        score = scores[args.question][0]
        if not 0 <= score <= 1:
            parser.error("expected a score between zero and one")
        samples.append((row["expected"] == "violation", score))

    if not samples and not excluded:
        parser.error("no trials for this rule")
    results = []
    for cutoff in args.cutoffs:
        tp = sum(positive and score >= cutoff for positive, score in samples)
        fp = sum(not positive and score >= cutoff for positive, score in samples)
        fn = sum(positive and score < cutoff for positive, score in samples)
        results.append(
            {
                "cutoff": cutoff,
                "true_positives": tp,
                "false_positives": fp,
                "misses": fn,
                "precision": ratio(tp, tp + fp),
                "recall": ratio(tp, tp + fn),
                "share_of_all_positives": ratio(tp, positives),
            }
        )
    print(
        json.dumps(
            {
                "judged": len(samples),
                "excluded": excluded,
                "labeled_positives": positives,
                "results": results,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
