"""Report each reference to an ADR that its Status line says is superseded."""

import json
import re
import sys
from pathlib import Path

RECORDS = Path(__file__).parent / "docs/adr"
STATUS = re.compile(r"^(?:- \*\*Status:\*\*|status:)[ \t]*(.+)$", re.M)
SUPERSEDED = "superseded by"
REPLACED = re.compile(r"Superseded by ADR-([0-9]{4})\.?")
REFERENCE = re.compile(r"\bADR-([0-9]{4})\b")


def replacements():
    """Map the number of each superseded ADR to the number that replaces it."""
    files = sorted(RECORDS.glob("[0-9]" * 4 + "-*.md"))
    paths = {path.name[:4]: path for path in files}
    if not files or len(paths) != len(files):
        raise ValueError("docs/adr has no ADRs, or two ADRs with one number")
    result = {}
    for number, path in paths.items():
        status = STATUS.search(path.read_text(encoding="utf-8"))
        if status is None:
            raise ValueError(f"{path.name} has no Status line")
        value = status[1].strip()
        if not value.lower().startswith(SUPERSEDED):
            continue
        replaced = REPLACED.fullmatch(value)
        if replaced is None or replaced[1] not in paths:
            raise ValueError(f"{path.name} has a status that is not clear: {value}")
        result[number] = replaced[1]
    return result


def findings(text):
    """Give the UTF-8 byte location of each reference to a superseded ADR."""
    replaced_by = replacements()
    for match in REFERENCE.finditer(text):
        if match[1] in replaced_by:
            start = len(text[: match.start()].encode())
            span = {"start": start, "end": start + len(match[0])}
            yield {
                "location": {"kind": "prose", "span": span},
                "message": f"Superseded by ADR-{replaced_by[match[1]]}.",
            }


# Each line of standard input is a request that contains one document.
for line in sys.stdin:
    request = json.loads(line)
    for check in request["checks"]:
        response = {
            "protocol": 2,
            "request": request["request"],
            "export": check["export"],
            "id": "adr",
            "version": "1.0.0",
        }
        try:
            text = request["prose"]["text"]
            response["result"] = {"findings": list(findings(text))}
        except (OSError, ValueError) as error:
            response["error"] = str(error)
        print(json.dumps(response), flush=True)
