"""Rules that collect facts from sets of files, then compare them."""

from __future__ import annotations

from collections.abc import Callable, Iterable, Iterator, Mapping
from dataclasses import dataclass
from functools import cached_property
from pathlib import Path
from typing import TYPE_CHECKING, Any

from .document import Document, _Dependencies, _TargetCount

if TYPE_CHECKING:
    from . import DeclarationsView, Evidence, Field


@dataclass(frozen=True)
class Incomplete:
    """Something that a rule couldn't read or decide.

    Yield one from `collect` for a file that the rule can't parse, because the host
    can't tell that file from one without facts. Yield one from `compare` for a
    question that the facts can't answer. The host keeps the other results.
    """

    reason: str


@dataclass(frozen=True)
class Fact:
    """One fact in one file. `Member` methods create these."""

    value: object
    location: dict | None = None

    def encode(self) -> dict:
        encoded: dict = {"value": self.value}
        if self.location is not None:
            encoded["location"] = self.location
        return encoded


class Member(Document):
    """One file of a set, while the rule collects its facts."""

    def report_targets(self, count: int) -> None:  # noqa: ARG002 - Match Document.
        """Only the comparison can count targets across files."""
        raise ValueError("use CollectedSets.report_targets during comparison")

    @property
    def set(self) -> str:
        """The set's name in the manifest."""
        return self._request["set"]

    @cached_property
    def declarations(self) -> DeclarationsView:
        """Typed declaration facts for this member."""
        from . import Invocation

        self._require("declarations")
        return Invocation({"member": self._request["declarations"]}).declarations(
            "member"
        )

    def declaration_fact(self, evidence: Evidence | Field, value: object) -> Fact:
        """Locate a fact at a declaration, comment, value or literal part."""
        self._require("declarations")
        return Fact(
            value,
            {
                "kind": "declaration",
                "identity": evidence.identity,
                "fact": evidence.alias,
            },
        )

    @property
    def references(self) -> dict:
        """The origin and configured matches, with spans in UTF-8 bytes."""
        self._require("references")
        return self._request["references"]

    def reference_fact(
        self, match: Mapping, value: object, *, span: Mapping | None = None
    ) -> Fact:
        """Use the match or a UTF-8 byte range within it, like match["id_span"]."""
        whole = match["span"]
        if span is None:
            span = whole
        if not whole["start"] <= span["start"] < span["end"] <= whole["end"]:
            raise ValueError("Expected a nonempty byte range within the reference")
        return Fact(value, {"kind": "source", "span": dict(span)})

    def prose_fact(self, start: int, end: int, value: object) -> Fact:
        """Collect a fact from a nonempty character range of `prose`."""
        return Fact(value, self.prose_finding(start, end, "").location)

    def source_fact(self, start: int, end: int, value: object) -> Fact:
        """Collect a fact from a nonempty character range of `source`."""
        return Fact(value, self.source_finding(start, end, "").location)

    def key_fact(self, pointer: str, value: object) -> Fact:
        """Collect a fact at a mapping key."""
        return Fact(value, self.key_finding(pointer, "").location)

    def field_fact(self, pointer: str, value: object) -> Fact:
        """Collect a fact from a field, by its JSON Pointer.

        `Document.field_finding` gives the text that it covers.
        """
        location = self.field_finding(pointer, "").location
        return Fact(value, None if location["kind"] == "file" else location)

    def file_fact(self, value: object) -> Fact:
        """Collect a fact about the whole file."""
        return Fact(value)


@dataclass(frozen=True)
class SetFinding:
    """A problem that comparing files found. `finding` methods create these."""

    primary: dict
    message: str
    related: tuple[dict, ...]
    requires_complete: tuple[str, ...] | None
    code: str | None = None
    subject: str | None = None

    def encode(self) -> dict:
        encoded: dict = {"primary": self.primary, "message": self.message}
        if self.subject is not None:
            encoded["subject"] = self.subject
        if self.code is not None:
            encoded["code"] = self.code
        if self.related:
            encoded["related"] = list(self.related)
        if self.requires_complete is not None:
            encoded["requires_complete"] = list(self.requires_complete)
        return encoded


@dataclass(frozen=True)
class _Place:
    """Evidence that a finding can point at."""

    _reference: dict

    def finding(
        self,
        message: str,
        *,
        code: str | None = None,
        subject: str | None = None,
        related: Iterable[CollectedFact | CollectedFile] = (),
        requires_complete: Iterable[str] | None = None,
    ) -> SetFinding:
        """Report a problem here. `related` holds other facts and files that explain it.

        The host withholds the finding when a set in `requires_complete` is
        incomplete. The default is every set of the rule. Name fewer sets only when a
        file that is missing from the others couldn't make the finding wrong.
        """
        names = None if requires_complete is None else tuple(requires_complete)
        places = tuple(place._reference for place in related)
        return SetFinding(self._reference, message, places, names, code, subject)


@dataclass(frozen=True)
class CollectedFact(_Place):
    """One fact, with the file that it came from."""

    value: Any
    set: str
    path: str


@dataclass(frozen=True)
class CollectedFile(_Place):
    """One file of a set."""

    set: str
    path: str
    facts: tuple[CollectedFact, ...]
    reason: str | None
    """Why the file failed. A failed file can still have some facts."""


@dataclass(frozen=True)
class CollectedSet:
    """One set with every file in it, in path order."""

    complete: bool
    """Whether the host found and read every file, and the rule collected from each."""
    files: tuple[CollectedFile, ...]

    @cached_property
    def facts(self) -> tuple[CollectedFact, ...]:
        """The facts of every file, in path order."""
        return tuple(fact for file in self.files for fact in file.facts)


class CollectedSets(_TargetCount, _Dependencies, Mapping[str, CollectedSet]):
    """The sets of a rule by their names in the manifest."""

    def __init__(self, sets: Mapping[str, Mapping]) -> None:
        self._subject_dependencies: dict[str, dict] | None = None
        self._subjects: list[str] | None = None
        self._examined_files: list[str] = []
        self._sets = {
            name: CollectedSet(
                given["complete"],
                tuple(_collected(name, file) for file in given["files"]),
            )
            for name, given in sets.items()
        }

    def report_targets(
        self, count: int, *, files: Iterable[CollectedFile] = ()
    ) -> None:
        """Count distinct targets and name the files where you checked them."""
        paths = sorted({file.path for file in files})
        if paths and count == 0:
            raise ValueError("examined files require a positive target count")
        super().report_targets(count)
        self._examined_files = paths

    def report_subjects(
        self,
        subjects: Iterable[str],
        *,
        dependencies: Mapping[str, Mapping[str, str | None]] | None = None,
    ) -> None:
        """Name every checked subject, including clean ones.

        Declare shared inputs with declare_dependencies. If any subject has
        extra inputs, give each subject its own map, even when empty.
        """
        keys = list(subjects)
        if (
            self._subjects is not None
            or not all(isinstance(k, str) and k for k in keys)
            or len(keys) != len(set(keys))
        ):
            raise ValueError("report unique nonempty subject names once")
        if dependencies is not None:
            if set(dependencies) != set(keys):
                raise ValueError("declare dependencies for every checked subject")
            entries = {}
            for key, values in dependencies.items():
                declaration = _Dependencies()
                declaration.declare_dependencies(values)
                entries[key] = declaration._declaration()["dependencies"]
            self._subject_dependencies = entries
        self._subjects = keys

    def __getitem__(self, name: str) -> CollectedSet:
        return self._sets[name]

    def __iter__(self) -> Iterator[str]:
        return iter(self._sets)

    def __len__(self) -> int:
        return len(self._sets)


def _collected(name: str, file: Mapping) -> CollectedFile:
    path = file["path"]
    facts = tuple(
        CollectedFact(
            {"kind": "fact", "set": name, "path": path, "index": index},
            value,
            name,
            path,
        )
        for index, value in enumerate(file["facts"])
    )
    reference = {"kind": "file", "path": path}
    return CollectedFile(reference, name, path, facts, file.get("reason"))


def _sdk_version() -> str:
    try:
        version = (
            Path(__file__).with_name("VERSION").read_text(encoding="ascii").strip()
        )
    except (OSError, UnicodeError):
        return ""
    return f" [Python SDK {version}]" if version else ""


def _gather(returned: Callable[[], Iterable | None], kind: type) -> tuple[list, list]:
    """Keep the results that came before an error."""
    results: list[dict] = []
    errors: list[str] = []
    try:
        for item in returned() or ():
            if isinstance(item, Incomplete):
                errors.append(item.reason)
            elif isinstance(item, kind):
                results.append(item.encode())
            else:
                raise TypeError(
                    f"expected {kind.__name__} or Incomplete, not {type(item).__name__}"
                )
    except Exception as error:
        version = _sdk_version() if isinstance(error, AttributeError) else ""
        errors.append(f"{type(error).__name__}: {error}{version}")
    return results, errors


@dataclass(frozen=True)
class FileSetRule:
    """A rule over the sets of files that its manifest names.

    Supply only collect to publish a semantic view, or only compare to consume one.
    For ordinary rules the host calls `collect` once per file and set, possibly
    across processes. It then calls `compare` once with every fact. Don't
    pass anything between the two except facts.
    """

    collect: Callable[[Member, dict], Iterable[Fact | Incomplete] | None] | None = None
    compare: (
        Callable[[CollectedSets, dict], Iterable[SetFinding | Incomplete] | None] | None
    ) = None

    def __post_init__(self) -> None:
        if self.collect is None and self.compare is None:
            raise ValueError("Provide collect, compare or both")

    def collected(self, member: Member, options: dict) -> dict:
        collect = self.collect
        if collect is None:
            raise ValueError("A view consumer cannot collect")
        facts, errors = _gather(lambda: collect(member, options), Fact)
        if self.compare is None:
            for fact in facts:
                fact["value"] = {
                    "snapshot": member._request["snapshot"],
                    "occurrence": fact["value"],
                }
        return {"facts": facts, "errors": errors, **member._declaration()}

    def compared(self, sets: CollectedSets, options: dict) -> dict:
        compare = self.compare
        if compare is None:
            raise ValueError("A view provider cannot compare")
        findings, errors = _gather(lambda: compare(sets, options), SetFinding)
        result = {
            "findings": findings,
            "errors": errors,
            **sets._coverage(),
            **sets._declaration(),
        }
        if sets._examined_files:
            result["examined_files"] = sets._examined_files
        if sets._subjects is not None:
            result["subjects"] = sets._subjects
        if sets._subject_dependencies is not None:
            result["subject_dependencies"] = sets._subject_dependencies
        return result


def validate_replacements(records: CollectedSet) -> Iterator[SetFinding | Incomplete]:
    """Check one fact per record, located at its replacement declaration.

    Each fact holds [identifier, successor] with exact string IDs and None
    for a terminal record. Include terminal records in the same set.
    """
    declarations: dict[str, CollectedFact] = {}
    duplicates: set[str] = set()
    complete = records.complete
    for fact in records.facts:
        pair = fact.value
        if not (
            isinstance(pair, list)
            and len(pair) == 2
            and isinstance(pair[0], str)
            and pair[0].strip()
            and (pair[1] is None or (isinstance(pair[1], str) and pair[1].strip()))
        ):
            complete = False
            yield Incomplete(f"Invalid replacement record in {fact.path}")
            continue
        identifier, _ = pair
        if identifier in declarations:
            duplicates.add(identifier)
            yield fact.finding(
                f"Duplicate record {identifier}",
                related=[declarations[identifier]],
                requires_complete=[],
            )
        else:
            declarations[identifier] = fact

    if not complete:
        yield Incomplete("Cannot check missing replacements with an incomplete index")

    # Each record names at most one successor. A revisit on this walk
    # closes a cycle. A revisit from an earlier walk needs no more work.
    visited: set[str] = set()
    for start in declarations:
        current = start
        positions: dict[str, int] = {}
        path: list[str] = []
        while current not in visited and current not in duplicates:
            visited.add(current)
            positions[current] = len(path)
            path.append(current)
            fact = declarations[current]
            successor = fact.value[1]
            if successor is None:
                break
            if successor not in declarations:
                if complete:
                    yield fact.finding(
                        f"Missing replacement {successor}", requires_complete=[fact.set]
                    )
                break
            if successor in positions:
                for member in path[positions[successor] :]:
                    yield declarations[member].finding(
                        f"Replacement cycle at {member}", requires_complete=[]
                    )
                break
            current = successor
