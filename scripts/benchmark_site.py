"""Regenerate the public comparison offline from reviewed campaign recordings."""

import argparse
import json
import sys
from html import escape
from pathlib import Path

import review_benchmark as review
from benchmark_delegation import campaign
from benchmark_support import CAMPAIGNS, JEV, ROOT, Record

PAGE = ROOT / "docs-site/src/content/docs/explanation/review-benchmarks.md"
LINK = "https://www.omnicaliber.com/benchmarks"
START = "<!-- benchmark_site.py start -->"
END = "<!-- benchmark_site.py end -->"
STUDIES = {
    "launch": ("workload.json", "labels.json", "results.json"),
    "partner": ("partner.json", "partner-labels.json", "partner-results.json"),
}


def read(name: str) -> Record:
    return json.loads((CAMPAIGNS / name).read_text())


def html_table(summary: Record, total: int) -> list[str]:
    headers, *rows = review.metrics_rows(summary, total, local=False)
    columns = "".join(f'<th scope="col">{escape(h)}</th>' for h in headers)
    lines = ["<table>", f"<thead><tr>{columns}</tr></thead>", "<tbody>"]
    for method, *values in rows:
        cells = "".join(f"<td>{escape(value)}</td>" for value in values)
        lines.append(f'<tr><th scope="row">{escape(method)}</th>{cells}</tr>')
    return [*lines, "</tbody>", "</table>"]


def section(name: str, work: Record, labels: Record, record: Record) -> str:
    if record["plan"]["study"] != name or record["plan"]["mode"] != "paid":
        raise ValueError(f"wrong recording for {name}")
    summary, problems = review.score(work, labels, record)
    for row in record["rows"]:
        if row["method"] in ("agent", "combined") and any(
            call.get("model") != work["model"] for call in row.get("calls", [])
        ):
            raise ValueError(f"unexpected agent model for {name}/{row['method']}")
    pages = len(work["pages"])
    edits = len(work["edits"])
    rounds = work["rounds"]
    total = pages * edits * rounds
    workload, references, results = STUDIES[name]
    agent, combined = summary["agent"], summary["combined"]
    difference = sum(
        combined["stats"][key]["caught"] - stats["caught"]
        for key, stats in agent["stats"].items()
    )
    price = "The difference in provider charges is unknown."
    if agent["cost"] is not None and combined["cost"] is not None:
        delta = combined["cost"] - agent["cost"]
        direction = "more" if delta > 0 else "less"
        price = (
            f"Provider charges were {abs(delta):.7f} USD {direction} with CLI findings."
            if delta
            else "Provider charges were equal."
        )
    change = "more" if difference > 0 else "fewer"
    outcome = (
        f"found {abs(difference)} {change} violations"
        if difference
        else "found the same number of violations"
    )
    comparison = [f"With CLI findings, the {name} agent {outcome}.", price]
    # Both agents consume search results. Only combined also needs CLI findings.
    incomplete = any(
        summary[method]["stats"][check]["done"] != total
        for method in ("search", "cli", "agent", "combined")
        for check in (review.RULES if method == "cli" else review.CHECKS)
    )
    if incomplete or any(
        problem.startswith(("search/", "cli/", "agent/", "combined/"))
        for problem in problems
    ):
        comparison = [f"The {name} agent comparison is incomplete."]
    lines = [
        f"## {name.capitalize()} campaign",
        "",
        f"{record['started'][:10]} UTC. {pages} pages,",
        f"{edits} policy revisions and {rounds} trials.",
        f"Models included `{work['model']}` and `{JEV}`.",
        "",
        *comparison,
        "",
        *html_table(summary, total),
        "",
    ]
    for method, row in summary.items():
        uncertain = sum(s["unknown"] for s in row["stats"].values())
        missing = sum(s["missing"] for s in row["stats"].values())
        if uncertain:
            lines.append(f"- `{method}` left {uncertain} decisions uncertain.")
        if missing:
            lines.append(f"- `{method}` had {missing} unavailable decisions.")
    if problems:
        lines.extend(["", f"The {name} observations include incomplete checks."])
    lines.extend(
        [
            "",
            f"[Pages and policy]({LINK}/{workload}), [labels]({LINK}/{references})",
            f"and [observations]({LINK}/{results}).",
        ]
    )
    return "\n".join(lines)


def delegation(data: Record) -> str:
    lines = [
        f"{data['date']} UTC. Models included `GPT-5.4` and `Jev 1.14`.",
        "",
        "<table>",
        (
            '<thead><tr><th scope="col">Campaign</th><th scope="col">Review</th>'
            '<th scope="col">Caught</th><th scope="col">False alarms</th>'
            '<th scope="col">Decisions</th><th scope="col">Provider USD</th>'
            "</tr></thead>"
        ),
        "<tbody>",
    ]
    for key, title in (("field", "Field survey"), ("audio", "Podcast")):
        for mode in ("full", "delegated"):
            result = campaign(data, key, mode)
            counts = result.counts
            total = counts.total()
            positives = counts["++"] + counts["+-"] + counts["+?"]
            done = total - counts["+?"] - counts["-?"]
            lines.append(
                f'<tr><th scope="row">{title}</th><td>{mode.capitalize()}</td>'
                f"<td>{counts['++']}/{positives}</td><td>{counts['-+']}</td>"
                f"<td>{done}/{total}</td><td>{result.cost:.6f}</td></tr>"
            )
    lines.extend(
        [
            "</tbody>",
            "</table>",
            "",
            f"[Pages, labels and answers]({LINK}/delegation.json).",
        ]
    )
    return "\n".join(lines)


def render(text: str) -> str:
    if text.count(START) != 1 or text.count(END) != 1:
        raise ValueError("expected one benchmark block")
    start, end = "<!-- delegation start -->", "<!-- delegation end -->"
    prefix, rest = text.split(start)
    _, suffix = rest.split(end)
    text = "\n\n".join(
        [prefix + start, delegation(read("delegation.json")), end + suffix]
    )
    before, body = text.split(START)
    _, after = body.split(END)
    sections = [section(name, *map(read, files)) for name, files in STUDIES.items()]
    return "\n\n".join([before + START, *sections, END + after])


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write", action="store_true")
    mode.add_argument("--run", choices=STUDIES)
    parser.add_argument("--live", type=float)
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    if args.run:
        if args.live is None or not args.results:
            parser.error("--run requires --live USD and --results PATH")
        workload, references, _ = STUDIES[args.run]
        work, labels = read(workload), read(references)
        spec = review.plan(args.run, "paid", work, labels)
        review.replay(spec, work, args.live, args.results)
        result = review.report(
            work,
            labels,
            json.loads(args.results.read_text()),
            source=str(args.results),
            references=f"docs-site/public/benchmarks/{references}",
            method=PAGE.relative_to(ROOT).as_posix(),
        )
        sys.stdout.write(result.text)
        return 2 if result.incomplete else 0
    if args.live is not None or args.results:
        parser.error("--live and --results require --run")
    text = PAGE.read_text()
    updated = render(text)
    if args.write:
        PAGE.write_text(updated)
    elif args.check:
        if text != updated:
            sys.exit(
                "Stale review benchmarks. Run python3 scripts/benchmark_site.py --write"
            )
    else:
        sys.stdout.write(updated)
    return 0


if __name__ == "__main__":
    sys.exit(main())
