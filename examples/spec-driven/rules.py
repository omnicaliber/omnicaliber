"""Example-local concepts and checks over an explicit prose record grammar."""

import json
import re
import sys
from collections import Counter
from collections.abc import Callable
from dataclasses import asdict, dataclass
from pathlib import Path

# The worker-protocol binding is generated in-repo (ADR 0009). Workers run as a
# bare `python3`, so put it on the path instead of installing a package.
sys.path.insert(
    0,
    str(Path(__file__).resolve().parents[2] / "schemas" / "worker-protocol" / "python"),
)

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))

import worker_protocol as wire
from omnicaliber_worker.prose import LocatedText


@dataclass(frozen=True)
class Record:
    """A record and its evidence in the host's decoded prose."""

    kind: str
    identifier: str
    fields: tuple[str, ...]
    header: str
    header_start: int
    body: str
    body_start: int
    start: int
    end: int

    @property
    def status(self) -> str | None:
        """Lifecycle of a requirement; None for other kinds."""
        return self.fields[0] if self.kind == "Requirement" else None

    @property
    def issue(self) -> str | None:
        """GitHub field of a requirement; None for other kinds."""
        return self.fields[1] if self.kind == "Requirement" else None

    @property
    def verifies(self) -> str | None:
        """Acceptance references of a requirement; None for other kinds."""
        return self.fields[2] if self.kind == "Requirement" else None


@dataclass(frozen=True)
class Placeholder:
    """A deferred-work marker and its evidence within a containing record."""

    token: str
    start: int
    end: int
    record: Record


@dataclass(frozen=True)
class Reference:
    """A GitHub issue/PR reference and its evidence within a requirement header."""

    text: str
    start: int
    end: int
    record: Record


@dataclass(frozen=True)
class VerificationRef:
    """A requirement-to-acceptance edge, resolved to the records it points at.

    `record` is where the edge lives (containment); `resolved` is what it refers
    to (reference). The survey asks these be kept separate rather than merged
    into one tree link.
    """

    target: str
    resolved: tuple[Record, ...]
    start: int
    end: int
    record: Record


@dataclass(frozen=True)
class ScenarioClause:
    """One Given/When/Then clause of an acceptance scenario."""

    keyword: str
    content: str
    start: int
    end: int
    record: Record


@dataclass(frozen=True)
class Finding:
    """A located policy violation in the host's decoded prose."""

    start: int
    end: int
    message: str


# A closing marker makes records independent of the host's block separators.
RECORD = re.compile(
    r"\b(Requirement|Acceptance):\s*([^\n]+?)\s*::\s*(.*?)\s*End\.", re.S
)
MARKER = re.compile(r"\b(?:Requirement|Acceptance):")
PLACEHOLDER = re.compile(r"\b(?:TBD|TODO|FIXME)\b")
SCENARIO = re.compile(r"(\bGiven\b)(.*?)(\bWhen\b)(.*?)(\bThen\b)(.*)", re.S)


def extract(text: str) -> list[Record]:
    """Extract once; retain character offsets until the protocol boundary."""
    records = []
    matches = list(RECORD.finditer(text))
    for marker in MARKER.finditer(text):
        if not any(m.start() == marker.start() for m in matches):
            raise ValueError("malformed spec record; expected header :: body End.")
    for match in matches:
        kind, header, body = match.groups()
        fields = tuple(part.strip() for part in header.split("|"))
        expected = 4 if kind == "Requirement" else 1
        if len(fields) != expected or not re.fullmatch(
            r"REQ-[0-9]{3}" if kind == "Requirement" else r"AC-[0-9]{3}", fields[0]
        ):
            raise ValueError(f"invalid {kind} header: {header}")
        if not body.strip():
            raise ValueError("empty record body")
        if MARKER.search(body):
            raise ValueError("nested record or missing End. marker")
        if kind == "Requirement" and fields[1] not in {"current", "draft", "someday"}:
            raise ValueError(f"unknown requirement status: {fields[1]}")
        records.append(
            Record(
                kind,
                fields[0],
                fields[1:],
                header,
                match.start(2),
                body,
                match.start(3),
                match.start(),
                match.end(),
            )
        )
    if not records:
        raise ValueError("no spec records; check the selected document profile")
    return records


def _field_span(record: Record, index: int) -> tuple[int, int]:
    """Locate a pipe-separated header field in document coordinates."""
    parts = record.header.split("|")
    offset = sum(len(part) + 1 for part in parts[:index])
    part = parts[index]
    lead = len(part) - len(part.lstrip())
    start = record.header_start + offset + lead
    return start, start + len(part.strip())


def find_placeholders(records: list[Record]) -> list[Placeholder]:
    """Locate deferred-work markers as concepts that keep their containing record."""
    return [
        Placeholder(
            match.group(),
            record.body_start + match.start(),
            record.body_start + match.end(),
            record,
        )
        for record in records
        for match in PLACEHOLDER.finditer(record.body)
    ]


def find_references(records: list[Record]) -> list[Reference]:
    """Locate GitHub references in requirement headers, skipping absent relations."""
    references = []
    for record in records:
        issue = record.issue
        if issue is None or issue == "-":
            continue
        start, end = _field_span(record, 2)
        references.append(Reference(issue, start, end, record))
    return references


def find_verifications(records: list[Record]) -> list[VerificationRef]:
    """Locate each acceptance reference as an edge resolved to its definitions."""
    definitions: dict[str, list[Record]] = {}
    for record in records:
        if record.kind == "Acceptance":
            definitions.setdefault(record.identifier, []).append(record)
    verifications = []
    for record in records:
        verifies = record.verifies
        if verifies is None or verifies == "-":
            continue
        field_start, _ = _field_span(record, 3)
        offset = 0
        for part in verifies.split(","):
            lead = len(part) - len(part.lstrip())
            target = part.strip()
            start = field_start + offset + lead
            verifications.append(
                VerificationRef(
                    target,
                    tuple(definitions.get(target, ())),
                    start,
                    start + len(target),
                    record,
                )
            )
            offset += len(part) + 1
    return verifications


def find_scenarios(records: list[Record]) -> list[ScenarioClause]:
    """Locate the clauses of well-formed acceptance scenarios."""
    clauses = []
    for record in records:
        if record.kind != "Acceptance":
            continue
        match = SCENARIO.fullmatch(record.body)
        if not match:
            continue
        for keyword, content in ((1, 2), (3, 4), (5, 6)):
            clauses.append(
                ScenarioClause(
                    match.group(keyword),
                    match.group(content).strip(),
                    record.body_start + match.start(keyword),
                    record.body_start + match.end(content),
                    record,
                )
            )
    return clauses


def visit(concepts: list, visitor: Callable[..., list[Finding]]) -> list[Finding]:
    """Apply a visitor to each concept in a selected, typed collection.

    This is the example's stand-in for the survey's visit(type, callback) over a
    stable collection. A visitor sees one concept and reads its relations by name;
    it does not walk parent or cross-file links by hand. In the proposed provider
    system the host owns this traversal, so a worker selects a concept type rather
    than reimplementing extraction. See the example README on why the host would
    expose a typed concept index rather than a bare syntax tree.
    """
    return [finding for concept in concepts for finding in visitor(concept)]


def identity_checks(records: list[Record]) -> list[Finding]:
    """Report duplicates. An aggregate: a per-node visit cannot count siblings."""
    counts = Counter(record.identifier for record in records)
    return [
        Finding(
            record.start,
            record.end,
            f"duplicate-id: {record.identifier} has "
            f"{counts[record.identifier]} definitions",
        )
        for record in records
        if counts[record.identifier] > 1
    ]


def requirement_visitor(record: Record) -> list[Finding]:
    """Lifecycle obligations that have no narrower evidence token than the record."""
    findings = []
    if record.status == "draft" and record.issue == "-":
        findings.append(
            Finding(
                record.start,
                record.end,
                "draft-needs-issue: name the driving GitHub issue or PR",
            )
        )
    if record.status == "current" and record.verifies == "-":
        findings.append(
            Finding(
                record.start,
                record.end,
                "verification-required: current requirement needs an AC",
            )
        )
    return findings


def reference_visitor(reference: Reference) -> list[Finding]:
    """Check GitHub reference syntax at the reference token."""
    if re.fullmatch(r"#[1-9][0-9]*", reference.text):
        return []
    return [
        Finding(
            reference.start,
            reference.end,
            "github-reference: use # followed by a positive issue/PR number",
        )
    ]


def verification_visitor(verification: VerificationRef) -> list[Finding]:
    """Each acceptance reference must resolve to exactly one definition."""
    if len(verification.resolved) == 1:
        return []
    return [
        Finding(
            verification.start,
            verification.end,
            f"verification-target: {verification.target} has "
            f"{len(verification.resolved)} acceptance definitions",
        )
    ]


def scenario_shape_visitor(record: Record) -> list[Finding]:
    """Check overall Given/When/Then shape without claiming coverage."""
    if record.kind != "Acceptance" or SCENARIO.fullmatch(record.body):
        return []
    return [
        Finding(
            record.start,
            record.end,
            "scenario-shape: expected Given <context> When <event> Then <outcome>",
        )
    ]


def scenario_clause_visitor(clause: ScenarioClause) -> list[Finding]:
    """Fire where a located scenario clause has no content."""
    if clause.content:
        return []
    return [
        Finding(
            clause.start,
            clause.end,
            f"scenario-clause: {clause.keyword} clause has no content",
        )
    ]


def placeholder_visitor(placeholder: Placeholder) -> list[Finding]:
    """Fire where a marker's record promises current behavior."""
    if placeholder.record.status != "current":
        return []
    return [
        Finding(
            placeholder.start,
            placeholder.end,
            f"unfinished-requirement: current behavior has a "
            f"{placeholder.token} placeholder",
        )
    ]


def check(text: str) -> wire.Checked:
    """Build one shared, typed concept index, then let visitors consume it."""
    located = LocatedText(text)
    records = extract(text)
    concepts = {
        "record": records,
        "reference": find_references(records),
        "verification": find_verifications(records),
        "scenario-clause": find_scenarios(records),
        "placeholder": find_placeholders(records),
    }
    findings = [
        *identity_checks(concepts["record"]),
        *visit(concepts["record"], requirement_visitor),
        *visit(concepts["reference"], reference_visitor),
        *visit(concepts["verification"], verification_visitor),
        *visit(concepts["record"], scenario_shape_visitor),
        *visit(concepts["scenario-clause"], scenario_clause_visitor),
        *visit(concepts["placeholder"], placeholder_visitor),
    ]
    # Convert internal character offsets to the protocol's UTF-8 byte spans here,
    # at the one boundary, using the generated wire types.
    return wire.Checked(
        findings=[
            wire.Finding(
                span=wire.Span(**located.span(finding.start, finding.end)),
                message=finding.message,
            )
            for finding in findings
        ]
    )


if __name__ == "__main__":
    request = json.load(sys.stdin)
    if (request["protocol"], request["operation"], request["export"]) != (
        1,
        "check",
        "review",
    ):
        raise ValueError("expected protocol-1 spec/review check")
    response = wire.CheckResponse(
        protocol=1,
        id="spec",
        version="1.0.0",
        result=check(request["prose"]["text"]),
    )
    print(json.dumps(asdict(response)))  # noqa: T201 - stdout carries the response.
