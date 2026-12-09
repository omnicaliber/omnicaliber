"""Small demonstration CLI; exit 1 for findings, 2 for input errors."""

import argparse
import sys
from pathlib import Path

from . import Document, EmDashFrequency, NoEmDash, lint


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument(
        "--max-em-dashes-per-1000-words",
        type=float,
        help="use a document frequency limit instead of banning em dashes",
    )
    args = parser.parse_args()
    try:
        rule = (
            NoEmDash()
            if args.max_em_dashes_per_1000_words is None
            else EmDashFrequency(args.max_em_dashes_per_1000_words)
        )
    except ValueError as error:
        parser.error(str(error))
    try:
        # read_text() normalizes CRLF, which would corrupt original byte offsets.
        source = args.path.read_bytes().decode("utf-8")
    except (OSError, UnicodeError) as error:
        print(f"{args.path}: {error}", file=sys.stderr)
        return 2
    findings = lint(Document(source), [rule])
    for finding in findings:
        loc = finding.location
        print(
            f"{args.path}:{loc.line}:{loc.column}: {finding.rule_id}: {finding.message}"
        )
        locations = finding.frequency.locations if finding.frequency else (loc,)
        for loc in locations:
            if finding.frequency:
                print(f"  {args.path}:{loc.line}:{loc.column}")
            print(f"  {loc.context.expandtabs(4)}")
            print(
                f"  {' ' * len(loc.prefix.expandtabs(4))}{'^' * len(loc.source_text)}"
            )
            print(f"  UTF-8 bytes [{loc.start}, {loc.end}): {loc.source_text!r}")
    return int(bool(findings))
