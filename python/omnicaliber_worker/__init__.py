"""Code-written rules over host-managed, evidence-bearing projections."""

from __future__ import annotations

import copy
import datetime
import math
import re
from collections.abc import Callable, Generator, Iterable, Mapping
from contextlib import contextmanager
from dataclasses import dataclass
from decimal import Decimal
from functools import partial
from types import MappingProxyType
from typing import Literal, TypedDict, cast

from ._channel import standard_streams
from ._limits import MAX_RECORDS
from .document import (
    CommentSpan,
    Document,
    DocumentFinding,
    DocumentRule,
    Edit,
    Fix,
    MarkdownNode,
    _TargetCount,
)
from .file_sets import (
    CollectedFact,
    CollectedFile,
    CollectedSet,
    CollectedSets,
    Fact,
    FileSetRule,
    Incomplete,
    Member,
    SetFinding,
)
from .prose import LocatedText

__all__ = [
    "CAPABILITY",
    "RECORD_CAPABILITY",
    "CollectedFact",
    "CollectedFile",
    "CollectedSet",
    "CollectedSets",
    "Comment",
    "CommentContext",
    "CommentSpan",
    "CommentsView",
    "Decisions",
    "Declaration",
    "DeclarationsView",
    "DeclaredValue",
    "Document",
    "DocumentFinding",
    "DocumentRule",
    "Edit",
    "Enumerated",
    "Evidence",
    "ExtractionOutcome",
    "Fact",
    "Facts",
    "Fetched",
    "FetchedArtifact",
    "Fetcher",
    "Field",
    "FileSetRule",
    "Finding",
    "Fix",
    "Incomplete",
    "InputRule",
    "Invocation",
    "LeadingComment",
    "ListedResource",
    "LocatedText",
    "MarkdownNode",
    "Member",
    "Outcome",
    "ProseSegment",
    "ProseView",
    "RecordView",
    "RelationshipEdge",
    "RelationshipNode",
    "RelationshipsView",
    "ResultCollector",
    "Rule",
    "Scalars",
    "SetFinding",
    "Worker",
]

PROTOCOL = 2
CAPABILITY = "omnicaliber/structured-fields@1"
RECORD_CAPABILITY = "omnicaliber/structured-records@1"


class Decisions:
    """Sequential host callbacks; the host owns budgets and cancellation."""

    def __init__(self, exchange: Callable[[dict], object]) -> None:
        self._exchange = exchange
        self._next_id = 0

    def decide(self, state: str, questions: Mapping[str, str]) -> dict[str, float]:
        self._next_id += 1
        identity = str(self._next_id)
        reply = self._exchange(
            {
                "operation": "decide@1",
                "id": identity,
                "state": state,
                "questions": dict(questions),
            }
        )
        if not isinstance(reply, dict) or reply.get("id") != identity:
            raise ValueError("model callback identity mismatch")
        if "error" in reply:
            raise ValueError(str(reply["error"]))
        result = reply.get("result")
        answers = result.get("answers") if isinstance(result, dict) else None
        if not isinstance(answers, dict) or set(answers) != set(questions):
            raise ValueError("model answer set mismatch")
        if any(
            type(value) not in (int, float)
            or not 0 <= value <= 1
            or not math.isfinite(value)
            for value in answers.values()
        ):
            raise ValueError("model answers must be finite probabilities")
        return answers


@dataclass(frozen=True)
class Evidence:
    input: str
    identity: str
    alias: str


@dataclass(frozen=True)
class Outcome:
    input: str
    identity: str
    target: str
    status: str
    reason: str


@dataclass(frozen=True)
class ExtractionOutcome:
    target: str
    status: str
    reason: str


@dataclass(frozen=True)
class ProseSegment:
    id: str
    text: str
    confidence: float | None
    evidence: Field | Evidence


@dataclass(frozen=True)
class ProseView:
    format: str
    complete: bool
    segments: tuple[ProseSegment, ...]
    outcomes: tuple[ExtractionOutcome, ...]


@dataclass(frozen=True)
class RecordView:
    id: str
    pointer: str
    fields: Mapping[str, Field]
    errors: tuple[str, ...]


@dataclass(frozen=True)
class CommentContext:
    text: str
    evidence: Field | Evidence


@dataclass(frozen=True)
class Comment:
    id: str
    text: str
    documentation: bool
    context_complete: bool
    context: CommentContext | None
    evidence: Field | Evidence


@dataclass(frozen=True)
class CommentsView:
    complete: bool
    comments: tuple[Comment, ...]
    errors: tuple[str, ...]


@dataclass(frozen=True)
class DeclaredValue:
    """A typed value; `kind` is string, number, boolean, null, or not-evaluable.

    Numbers are canonical exact decimals, so equal values compare equal as text.
    """

    kind: str
    value: str | bool | None
    reason: str | None


@dataclass(frozen=True)
class LeadingComment:
    text: str
    evidence: Field | Evidence


@dataclass(frozen=True)
class LiteralPart:
    id: str
    parent: str | None
    key: str | None
    kind: str
    value: DeclaredValue | None
    reference: str | None
    key_evidence: Field | Evidence | None
    computed_key_text: str | None
    computed_key_reference: str | None
    computed_key_evidence: Field | Evidence | None
    evidence: Field | Evidence
    children: tuple[LiteralPart, ...]


@dataclass(frozen=True)
class Declaration:
    id: str
    name: str
    kind: str
    value: DeclaredValue
    value_evidence: Field | Evidence | None
    comment: LeadingComment | None
    parts: tuple[LiteralPart, ...]
    operator: str | None
    operand: tuple[LiteralPart, ...]
    evidence: Field | Evidence


@dataclass(frozen=True)
class DeclarationsView:
    complete: bool
    declarations: tuple[Declaration, ...]
    errors: tuple[str, ...]


@dataclass(frozen=True)
class RelationshipNode:
    id: str
    role: str
    attributes: Mapping[str, object]
    absence_complete: bool
    evidence: Field | Evidence


@dataclass(frozen=True)
class RelationshipEdge:
    source: str
    target: str
    kind: str
    evidence: Field | Evidence


@dataclass(frozen=True)
class RelationshipsView:
    complete: bool
    nodes: tuple[RelationshipNode, ...]
    edges: tuple[RelationshipEdge, ...]
    outcomes: tuple[ExtractionOutcome, ...]


class Invocation(_TargetCount):
    """Identity, evidence, and result services for fixed named-input rules."""

    def __init__(self, inputs: dict, decisions: Decisions | None = None) -> None:
        self._initialize(inputs, decisions)
        for name, projection in self._inputs.items():
            capability = projection["capability"]
            if capability in {
                "omnicaliber/mapped-prose@1",
                "omnicaliber/relationships@1",
                "omnicaliber/code-diagnostics@1",
                "omnicaliber/code-dependencies@1",
            } and not isinstance(projection.get("outcomes"), list):
                raise ValueError("projection outcomes must be an array")
            if capability == "omnicaliber/source-text@1":
                ids = targets = ["document"]
            elif capability == "omnicaliber/mapped-prose@1":
                ids = [item["id"] for item in projection["segments"]]
                targets = ids + [
                    item["target"] for item in projection.get("outcomes", [])
                ]
            elif capability == "omnicaliber/code-diagnostics@1":
                ids = [item["id"] for item in projection["diagnostics"]]
                targets = ids + [
                    item["target"] for item in projection.get("outcomes", [])
                ]
            elif capability == "omnicaliber/code-dependencies@1":
                ids = [item["evidence"] for item in projection["edges"]]
                targets = ids + [item["id"] for item in projection["nodes"]]
                targets += [item["target"] for item in projection.get("outcomes", [])]
            elif capability == "omnicaliber/relationships@1":
                ids = [
                    item["evidence"]
                    for item in projection["nodes"] + projection["edges"]
                ]
                targets = ids + [item["id"] for item in projection["nodes"]]
            elif capability == "omnicaliber/code-comments@1":
                ids = [
                    fact
                    for item in projection["comments"]
                    for fact in (item["id"], item.get("context_id"))
                    if fact
                ]
                targets = ids
            elif capability == "omnicaliber/declarations@1":
                ids = [
                    fact
                    for item in projection["declarations"]
                    for fact in (
                        item["id"],
                        item.get("value_id"),
                        item.get("comment_id"),
                        *(
                            identifier
                            for field in ("parts", "operand")
                            for part in item.get(field, ())
                            for identifier in (
                                part["id"],
                                part.get("key_id"),
                                part.get("computed_key_id"),
                            )
                        ),
                    )
                    if fact
                ]
                targets = ids
            elif capability in {CAPABILITY, RECORD_CAPABILITY}:
                ids = [field["id"] for field in projection["fields"]]
                targets = [
                    field["id"]
                    for field in projection["fields"]
                    if field.get("location") is not None
                ]
                for field in projection["fields"]:
                    self._evidence[name, field["id"]] = Field(
                        name,
                        projection["identity"],
                        field["id"],
                        field["value"]["kind"],
                        field["value"].get("value"),
                        field.get("location") is not None,
                    )
            else:
                raise ValueError(f"unsupported invocation capability: {capability}")
            self._targets[name] = set(targets)
            for fact in ids:
                self._evidence.setdefault(
                    (name, fact), Evidence(name, projection["identity"], fact)
                )

    def _initialize(self, inputs: dict, decisions: Decisions | None = None) -> None:
        self.results = ResultCollector(self)
        self.inputs = copy.deepcopy(inputs)
        self._inputs = copy.deepcopy(inputs)
        self._decisions = decisions
        self._evidence: dict[tuple[str, str], Field | Evidence] = {}
        self._targets: dict[str, set[str]] = {}
        self._outcomes: list[Outcome] = []

    def decide(self, state: str, questions: Mapping[str, str]) -> dict[str, float]:
        if self._decisions is None:
            raise ValueError("decisions need a host; in a test, supply `Decisions`")
        return self._decisions.decide(state, questions)

    def evidence(self, input_name: str, fact: str) -> Field | Evidence:
        return self._evidence[input_name, fact]

    def _projection(self, name: str, capability: str) -> dict:
        projection = self._inputs[name]
        if projection["capability"] != capability:
            raise ValueError(f"{name}: expected {capability}")
        return projection

    def source_text(self, input_name: str) -> str:
        projection = self._projection(input_name, "omnicaliber/source-text@1")
        if projection.get("complete") is not True or not isinstance(
            projection.get("text"), str
        ):
            raise ValueError(f"{input_name}: expected complete source text")
        return projection["text"]

    def records(self, input_name: str) -> tuple[RecordView, ...]:
        projection = self._projection(input_name, RECORD_CAPABILITY)
        return tuple(
            RecordView(
                row["id"],
                row["pointer"],
                MappingProxyType(
                    {
                        alias: self.field(input_name, identity)
                        for alias, identity in row["fields"].items()
                    }
                ),
                tuple(row["errors"]),
            )
            for row in projection["records"]
        )

    def prose(self, name: str) -> ProseView:
        projection = self._projection(name, "omnicaliber/mapped-prose@1")
        for item in projection["segments"]:
            confidence = item.get("confidence")
            if not isinstance(item.get("text"), str) or (
                "confidence" in item
                and (
                    type(confidence) not in (int, float)
                    or not math.isfinite(confidence)
                    or not 0 <= confidence <= 1
                )
            ):
                raise ValueError("invalid prose segment")
        return ProseView(
            projection["format"],
            projection["complete"],
            tuple(
                ProseSegment(
                    item["id"],
                    item["text"],
                    item.get("confidence"),
                    self.evidence(name, item["id"]),
                )
                for item in projection["segments"]
            ),
            tuple(ExtractionOutcome(**item) for item in projection.get("outcomes", [])),
        )

    def declarations(self, name: str) -> DeclarationsView:
        projection = self._projection(name, "omnicaliber/declarations@1")

        def scalar(value: dict) -> DeclaredValue:
            return DeclaredValue(value["kind"], value.get("value"), value.get("reason"))

        def parts(nodes: list[dict]) -> tuple[LiteralPart, ...]:
            # Walk backward so each immutable child exists before its parent.
            children: dict[str, list[LiteralPart]] = {}
            result = []
            for part in reversed(nodes):
                node = LiteralPart(
                    part["id"],
                    part.get("parent"),
                    part.get("key"),
                    part["kind"],
                    scalar(part["value"]) if "value" in part else None,
                    part.get("reference"),
                    self.evidence(name, part["key_id"]) if "key_id" in part else None,
                    part.get("computed_key_text"),
                    part.get("computed_key_reference"),
                    self.evidence(name, part["computed_key_id"])
                    if "computed_key_id" in part
                    else None,
                    self.evidence(name, part["id"]),
                    tuple(reversed(children.pop(part["id"], []))),
                )
                result.append(node)
                if node.parent is not None:
                    children.setdefault(node.parent, []).append(node)
            return tuple(reversed(result))

        return DeclarationsView(
            projection["complete"],
            tuple(
                Declaration(
                    item["id"],
                    item["name"],
                    item["kind"],
                    scalar(item["value"]),
                    self.evidence(name, item["value_id"])
                    if item.get("value_id") is not None
                    else None,
                    LeadingComment(
                        item["comment"], self.evidence(name, item["comment_id"])
                    )
                    if item.get("comment_id") is not None
                    and item.get("comment") is not None
                    else None,
                    parts(item.get("parts", [])),
                    item.get("operator"),
                    parts(item.get("operand", [])),
                    self.evidence(name, item["id"]),
                )
                for item in projection["declarations"]
            ),
            tuple(projection["errors"]),
        )

    def comments(self, name: str) -> CommentsView:
        projection = self._projection(name, "omnicaliber/code-comments@1")
        return CommentsView(
            projection["complete"],
            tuple(
                Comment(
                    item["id"],
                    item["text"],
                    item["documentation"],
                    item["context_complete"],
                    CommentContext(
                        item["context"], self.evidence(name, item["context_id"])
                    )
                    if item.get("context_id") is not None
                    else None,
                    self.evidence(name, item["id"]),
                )
                for item in projection["comments"]
            ),
            tuple(projection["errors"]),
        )

    def relationships(self, name: str) -> RelationshipsView:
        projection = self._projection(name, "omnicaliber/relationships@1")
        return RelationshipsView(
            projection["complete"],
            tuple(
                RelationshipNode(
                    item["id"],
                    item["role"],
                    MappingProxyType(copy.deepcopy(item["attributes"])),
                    item["absence_complete"],
                    self.evidence(name, item["evidence"]),
                )
                for item in projection["nodes"]
            ),
            tuple(
                RelationshipEdge(
                    item["source"],
                    item["target"],
                    item["kind"],
                    self.evidence(name, item["evidence"]),
                )
                for item in projection["edges"]
            ),
            tuple(ExtractionOutcome(**item) for item in projection.get("outcomes", [])),
        )

    def field(self, input_name: str, alias: str) -> Field:
        field = self.evidence(input_name, alias)
        if not isinstance(field, Field):
            raise ValueError("expected scalar field")
        return field

    def finding(
        self,
        message: str,
        *evidence: Field | Evidence,
        code: str | None = None,
        prose_range: tuple[int, int] | None = None,
    ) -> Finding:
        """Optionally narrow the first prose segment to a Python character range."""
        return Finding(message, evidence, code, prose_range)

    def outcome(
        self, input_name: str, target: str, reason: str, status: str = "inconclusive"
    ) -> Outcome:
        if target not in self._targets[input_name]:
            raise ValueError("unknown outcome target")
        if status not in {"failed", "inconclusive"} or not reason.strip():
            raise ValueError("invalid outcome status or reason")
        outcome = Outcome(
            input_name, self._inputs[input_name]["identity"], target, status, reason
        )
        self._outcomes.append(outcome)
        return outcome

    def encode(self, finding: Finding) -> dict:
        if not isinstance(finding.message, str):
            raise ValueError("a finding message must be a string")
        if not finding.evidence:
            raise ValueError("a finding needs original evidence")
        for evidence in finding.evidence:
            if isinstance(evidence, Field) and not evidence.has_location:
                raise ValueError("a missing field cannot anchor a finding")
            if self._evidence.get((evidence.input, evidence.alias)) is not evidence:
                raise ValueError("evidence belongs to another invocation")
        refs: list[dict] = [
            {"input": item.input, "identity": item.identity, "fact": item.alias}
            for item in finding.evidence
        ]
        if finding.prose_range is not None:
            first = finding.evidence[0]
            projection = self._projection(first.input, "omnicaliber/mapped-prose@1")
            segment = next(s for s in projection["segments"] if s["id"] == first.alias)
            text = segment["text"]
            start, end = finding.prose_range
            if (
                type(start) is not int
                or type(end) is not int
                or not 0 <= start < end <= len(text)
            ):
                raise ValueError("invalid prose range")
            base = segment["span"]["start"]
            refs[0]["span"] = {
                "start": base + len(text[:start].encode()),
                "end": base + len(text[:end].encode()),
            }
        return {
            "message": finding.message,
            **({"code": finding.code} if finding.code is not None else {}),
            "facts": refs,
        }

    def result(
        self, items: Iterable[Finding | Outcome], plan: str | None = None
    ) -> dict:
        findings = self.results._findings
        outcomes = self.results._outcomes
        errors = self.results._errors
        for name, projection in self._inputs.items():
            errors.extend(f"{name}: {error}" for error in projection.get("errors", []))
            if (
                projection["capability"]
                in {
                    "omnicaliber/code-comments@1",
                    "omnicaliber/declarations@1",
                    "omnicaliber/mapped-prose@1",
                    "omnicaliber/source-text@1",
                }
                and projection["complete"] is not True
            ):
                errors.append(f"{name}: incomplete projection")
        try:
            for item in items:
                try:
                    self.results.add(item)
                except Exception as error:  # noqa: PERF203 - Keep later results.
                    self.results._fail(error)
        except Exception as error:
            self.results._fail(error)
        return {
            "inputs": {
                name: {
                    key: value[key] for key in ("identity", "capability", "snapshot")
                }
                for name, value in self._inputs.items()
            },
            "findings": findings,
            **self._coverage(),
            "outcomes": outcomes,
            "errors": errors,
            "plan": plan,
        }


@dataclass(frozen=True)
class InputRule:
    """Check fixed projections declared in the manifest with ordinary Python."""

    check: Callable[[Invocation, dict], Iterable[Finding | Outcome] | None]


@dataclass(frozen=True)
class Scalars:
    """A request for named scalar fields from one captured source role."""

    fields: Mapping[str, str]
    source: str = "primary"
    records: str | None = None

    @property
    def capability(self) -> str:
        return RECORD_CAPABILITY if self.records is not None else CAPABILITY

    def __post_init__(self) -> None:
        object.__setattr__(self, "fields", MappingProxyType(dict(self.fields)))


@dataclass(frozen=True)
class Field:
    """A scalar state and its host-issued evidence identity."""

    input: str
    identity: str
    alias: str
    kind: str
    value: str | bool | None
    has_location: bool

    def text(self) -> str:
        if self.kind != "string" or not isinstance(self.value, str):
            raise ValueError(
                f"{self.input}/{self.alias}: expected string, got {self.kind}"
            )
        return self.value

    def date(self) -> datetime.date:
        """Convert a strict ASCII YYYY-MM-DD string in years 0001 through 9999."""
        text = self.text()
        error = (
            f"{self.input}/{self.alias}: expected a valid YYYY-MM-DD date "
            "in years 0001..9999"
        )
        if not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", text):
            raise ValueError(error)
        try:
            return datetime.date.fromisoformat(text)
        except ValueError as exc:
            raise ValueError(error) from exc

    def boolean(self) -> bool:
        if self.kind != "boolean" or not isinstance(self.value, bool):
            raise ValueError(
                f"{self.input}/{self.alias}: expected boolean, got {self.kind}"
            )
        return self.value

    def decimal(self) -> Decimal:
        if (
            self.kind != "decimal"
            or not isinstance(self.value, str)
            or not re.fullmatch(
                r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?", self.value
            )
        ):
            raise ValueError(
                f"{self.input}/{self.alias}: expected finite decimal, got {self.kind}"
            )
        result = Decimal(self.value)
        if not result.is_finite():
            raise ValueError("expected a finite decimal")
        return result


@dataclass(frozen=True)
class Finding:
    message: str
    evidence: tuple[Field | Evidence, ...]
    code: str | None = None
    prose_range: tuple[int, int] | None = None


class Facts(Invocation):
    """Validated fields for one invocation; missing and null stay distinct."""

    def __init__(
        self,
        inputs: dict,
        requests: Mapping[str, Scalars],
        decisions: Decisions | None = None,
    ) -> None:
        if set(inputs) != set(requests):
            raise ValueError("supplied inputs differ from declared requests")
        self._initialize(inputs, decisions)
        self._fields: dict[tuple[str, str], Field] = {}
        snapshots: dict[str, dict] = {}
        for name, request in requests.items():
            facts = inputs[name]
            if (
                facts["capability"] != request.capability
                or facts["complete"] is not True
            ):
                raise ValueError(f"{name}: unsupported or incomplete projection")
            identity, snapshot = facts["identity"], facts["snapshot"]
            if not re.fullmatch(r"[0-9a-f]{64}", identity) or not re.fullmatch(
                r"[0-9a-f]{64}", snapshot["digest"]
            ):
                raise ValueError("invalid projection or snapshot identity")
            length = snapshot["byte_length"]
            if type(length) is not int or length < 0:
                raise ValueError("invalid snapshot length")
            if facts["source"]["role"] != request.source:
                raise ValueError("input belongs to a different source role")
            if request.source in snapshots and snapshots[request.source] != {
                "digest": snapshot["digest"],
                "byte_length": length,
            }:
                raise ValueError(
                    "inputs belong to different snapshots of the same source"
                )
            snapshots[request.source] = {
                "digest": snapshot["digest"],
                "byte_length": length,
            }
            expected = dict(request.fields)
            if request.records is not None:
                if facts["selector"] != request.records:
                    raise ValueError("record selector differs from request")
                expected = {}
                rows = facts["records"]
                if (
                    not rows
                    or len(rows) > MAX_RECORDS
                    or len({row["id"] for row in rows}) != len(rows)
                ):
                    raise ValueError("invalid record enumeration")
                for row in rows:
                    if set(row["fields"]) != set(request.fields):
                        raise ValueError("record aliases differ from request")
                    for alias, field_id in row["fields"].items():
                        if field_id in expected:
                            raise ValueError("duplicate record field ID")
                        expected[field_id] = request.fields[alias]
            fields = facts["fields"]
            if (
                len(fields) != len(expected)
                or {field["id"]: field["selector"] for field in fields} != expected
            ):
                raise ValueError(f"{name}: supplied selectors differ from requests")
            for field in fields:
                cell, location = field["value"], field.get("location")
                kind = cell["kind"]
                if kind not in {"missing", "null", "string", "decimal", "boolean"}:
                    raise ValueError("unknown scalar state")
                if (kind == "missing") != (location is None):
                    raise ValueError(
                        "missing fields have no evidence; present fields require it"
                    )
                if location is not None:
                    start, end = location["span"]["start"], location["span"]["end"]
                    if (
                        type(start) is not int
                        or type(end) is not int
                        or not 0 <= start <= end <= length
                    ):
                        raise ValueError("invalid original evidence span")
                self._fields[name, field["id"]] = Field(
                    name,
                    identity,
                    field["id"],
                    kind,
                    cell.get("value"),
                    location is not None,
                )

        self._evidence = dict(self._fields)
        for name in inputs:
            self._targets[name] = {
                field.alias
                for field in self._fields.values()
                if field.input == name and field.has_location
            }


class ResultCollector:
    """Retain validated findings and explicitly handled evaluation failures."""

    def __init__(self, facts: Invocation) -> None:
        self._facts = facts
        self._findings: list[dict] = []
        self._outcomes: list[dict] = []
        self._errors: list[str] = []
        self._target: str | None = None
        self._contexts: dict[int, tuple[Exception, str]] = {}

    def _fail(self, error: Exception) -> None:
        context = self._contexts.pop(id(error), None)
        target = context[1] if context is not None else self._target
        message = str(error) or type(error).__name__
        self._errors.append(f"{target}: {message}" if target is not None else message)

    def add(self, finding: Finding | Outcome) -> None:
        """Collect findings or outcomes; retain invalid evidence as an error."""
        try:
            if isinstance(finding, Outcome):
                if not any(finding is owned for owned in self._facts._outcomes):
                    raise ValueError("outcome belongs to another invocation")
                self._outcomes.append(vars(finding))
            else:
                self._findings.append(self._facts.encode(finding))
        except (KeyError, TypeError, ValueError, AttributeError) as error:
            self._fail(error)

    @contextmanager
    def independent(
        self, target: str, *, catch: tuple[type[Exception], ...]
    ) -> Generator[None]:
        """Abort this target on a declared failure, allowing independent siblings."""
        previous = self._target
        label = target if previous is None else f"{previous}/{target}"
        self._target = label
        try:
            yield
        except catch as error:
            self._fail(error)
        except Exception as error:
            # Preserve the innermost label for an outer error handler.
            self._contexts.setdefault(id(error), (error, label))
            raise
        finally:
            self._target = previous


@dataclass(frozen=True)
class Rule:
    """Pure input declaration and ordinary predicate code, run in separate callbacks."""

    inputs: Callable[[dict], Mapping[str, Scalars]]
    check: Callable[[Facts, dict], Iterable[Finding | Outcome] | None]


class FetchedArtifact(TypedDict):
    name: str
    format: Literal["md", "txt", "json", "html"]
    content: str


class Fetched(TypedDict):
    id: str
    scope: str
    artifacts: list[FetchedArtifact]
    errors: list[str]


class _ResourceIdentity(TypedDict):
    id: str
    url: str
    revision: str


class ListedResource(_ResourceIdentity, total=False):
    """Omit evidence when the host should fetch this item separately."""

    evidence: Fetched


class Enumerated(TypedDict):
    scope: str
    items: list[ListedResource]
    errors: list[str]


@dataclass(frozen=True)
class Fetcher:
    """Read one resource and optionally list a collection by URL."""

    fetch: Callable[[str], Fetched]
    enumerate: Callable[[str], Enumerated] | None = None


class Worker:
    def __init__(
        self,
        identity: str,
        version: str,
        rules: Mapping[str, Rule | InputRule | DocumentRule | FileSetRule | Fetcher],
    ) -> None:
        self.identity = identity
        self.version = version
        self.rules = dict(rules)

    def handle(self, request: dict, decisions: Decisions | None = None) -> dict:
        """Return the result of a request for one export."""
        rule = self._rule(request["export"])
        operation = request["operation"]
        if operation in ("fetch", "enumerate"):
            if not isinstance(rule, Fetcher):
                raise ValueError("source operations require a fetcher")
            callback = rule.fetch if operation == "fetch" else rule.enumerate
            if callback is None:
                raise ValueError("fetcher does not support enumeration")
            url = request["url"]
            try:
                return cast(dict, callback(url))
            except Exception:
                # Service errors can contain credentials or private response bodies.
                raise ValueError(f"source {operation} failed") from None
        if isinstance(rule, Fetcher):
            raise ValueError("fetchers require fetch or enumerate")
        options = request["options"]
        if isinstance(rule, DocumentRule):
            raise ValueError("document rules require check")
        if isinstance(rule, FileSetRule):
            if request["operation"] == "collect":
                return rule.collected(Member(request), options)
            if request["operation"] == "compare":
                return rule.compared(CollectedSets(request["sets"]), options)
            raise ValueError("file-set rules require collect and compare")
        if isinstance(rule, InputRule):
            if request["operation"] != "check-inputs@1":
                raise ValueError("fixed input rules require check-inputs@1")
            invocation = Invocation(request["inputs"], decisions)

            def evaluate() -> Iterable[Finding | Outcome]:
                returned = rule.check(invocation, options)
                if returned is not None:
                    yield from returned

            return invocation.result(evaluate(), request.get("plan"))
        declared = dict(rule.inputs(options))
        if operation == "plan-inputs@1":
            if not declared:
                raise ValueError("a scalar rule must request at least one input")
            for projection in declared.values():
                if projection.capability not in request["sources"].get(
                    projection.source, {}
                ).get("capabilities", []):
                    raise ValueError("this rule requires structured scalar fields")
            return {
                "request_identity": request["request_identity"],
                "requests": [
                    {
                        "name": name,
                        "source": projection.source,
                        "capability": projection.capability,
                        **(
                            {"records": projection.records}
                            if projection.records is not None
                            else {}
                        ),
                        "fields": dict(projection.fields),
                    }
                    for name, projection in sorted(declared.items())
                ],
            }
        if operation != "check-inputs@1":
            raise ValueError("unsupported operation")
        inputs = request["inputs"]
        facts = Facts(inputs, declared, decisions)

        def evaluate() -> Iterable[Finding | Outcome]:
            returned = rule.check(facts, options)
            if returned is not None:
                yield from returned

        return facts.result(evaluate(), request.get("plan"))

    def _rule(
        self, export: str
    ) -> Rule | InputRule | DocumentRule | FileSetRule | Fetcher:
        if export not in self.rules:
            raise ValueError("unknown rule export")
        return self.rules[export]

    def _check(self, document: Document, export: str, options: dict) -> dict:
        rule = self._rule(export)
        if not isinstance(rule, DocumentRule):
            raise ValueError("only document rules support check")
        return rule.result(document, options)

    def respond(
        self,
        request: dict,
        decisions: Decisions | None = None,
        *,
        exchange: Callable[[dict], object] | None = None,
    ) -> Generator[dict]:
        """Yield each export's response as soon as it's ready.

        An exception fails only the export that raised it.
        """
        if request["operation"] == "check":
            document = Document(request, exchange)
            work = [
                (
                    check["export"],
                    partial(self._check, document, check["export"], check["options"]),
                )
                for check in request["checks"]
            ]
        else:
            work = [(request["export"], partial(self.handle, request, decisions))]
        for export, evaluate in work:
            response = {
                "protocol": PROTOCOL,
                "request": request["request"],
                "export": export,
                "id": self.identity,
                "version": self.version,
            }
            try:
                if request["protocol"] != PROTOCOL:
                    raise ValueError("unsupported protocol")
                response["result"] = evaluate()
            except Exception as error:
                response["error"] = f"{type(error).__name__}: {error}"
            yield response

    def serve(self) -> None:
        """Answer the host's requests until it closes standard input.

        One process checks many files, so a module-level cache saves work. A rule
        must give the same findings whatever it checked before.
        """
        with standard_streams() as channel:
            decisions = Decisions(channel.exchange)
            while (request := channel.read()) is not None:
                for response in self.respond(
                    request, decisions, exchange=channel.exchange
                ):
                    channel.write(response)
