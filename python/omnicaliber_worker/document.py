"""Rules that check one document's path, source, decoded prose, or front matter."""

from __future__ import annotations

import ast
import posixpath
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from functools import cached_property
from pathlib import Path
from typing import Literal, cast

from .prose import LocatedText

Safety = Literal["safe", "unsafe", "display"]


@dataclass(frozen=True)
class MarkdownNode:
    """One node in preorder, with source character indexes and a parent index."""

    kind: str
    start: int
    end: int
    parent: int | None
    level: int | None
    destination: str | None
    link_kind: str | None
    definition_span: tuple[int, int] | None


@dataclass(frozen=True)
class CommentSpan:
    """Whole comment and optional syntax context in source character indexes."""

    start: int
    end: int
    documentation: bool
    context: tuple[int, int] | None
    context_complete: bool


@dataclass(frozen=True)
class Edit:
    """Replace the characters from `start` to `end`. Equal indexes insert."""

    start: int
    end: int
    replacement: str


@dataclass(frozen=True)
class Fix:
    """Edits that remedy a finding, in the text that the finding points at."""

    safety: Safety
    edits: tuple[Edit, ...]


@dataclass(frozen=True)
class DocumentFinding:
    """A problem in one document. `Document` methods create these."""

    location: dict
    message: str
    fix: dict | None = None
    code: str | None = None

    def encode(self) -> dict:
        encoded = {"location": self.location, "message": self.message}
        if self.code is not None:
            encoded["code"] = self.code
        return encoded if self.fix is None else {**encoded, "fix": self.fix}


class _TargetCount:
    _examined: int | None = None

    def report_targets(self, count: int) -> None:
        """Report how many distinct targets this rule examined in this call."""
        if type(count) is not int or not 0 <= count <= 0xFFFFFFFF:
            raise ValueError("targets_examined must be an unsigned 32-bit integer")
        if self._examined is not None:
            raise ValueError("report_targets can only be called once")
        self._examined = count

    def _coverage(self) -> dict[str, int]:
        return {} if self._examined is None else {"targets_examined": self._examined}


class _Dependencies:
    _dependencies: dict[str, str | None] | None = None

    def declare_dependencies(self, values: Mapping[str, str | None]) -> None:
        """Declare all external comparison values. Use {} for no external inputs."""
        if self._dependencies is not None:
            raise ValueError("declare_dependencies can only be called once")
        if any(
            not isinstance(name, str)
            or not name
            or (value is not None and not isinstance(value, str))
            for name, value in values.items()
        ):
            raise ValueError(
                "dependencies require nonempty names and string or null values"
            )
        self._dependencies = dict(values)

    def _declaration(self) -> dict:
        return (
            {}
            if self._dependencies is None
            else {"dependencies": {"values": self._dependencies}}
        )


class Document(_TargetCount, _Dependencies):
    """One rule's view of the checked file."""

    def __init__(
        self, request: Mapping, exchange: Callable[[dict], object] | None = None
    ) -> None:
        self._exchange = exchange if request.get("cache_enabled") is True else None
        self._cache_calls = 0
        self._request = request
        self._dependencies: dict[str, str | None] | None = None

    def cache(
        self,
        action: Literal["get", "put", "invalidate"],
        source: str,
        revision: str,
        *,
        ttl_seconds: int,
        value: str | None = None,
    ) -> dict:
        """Read or update a local observation. Only a hit supplies a value."""
        if self._exchange is None:
            return {"status": "disabled"}
        self._cache_calls += 1
        identity = str(self._cache_calls)
        call = {
            "operation": "cache@1",
            "id": identity,
            "action": action,
            "source": source,
            "revision": revision,
            "ttl_seconds": ttl_seconds,
        }
        if value is not None:
            call["value"] = value
        reply = self._exchange(call)
        if not isinstance(reply, dict) or reply.get("id") != identity:
            raise ValueError("cache callback identity mismatch")
        result = reply.get("result")
        if not isinstance(result, dict) or not isinstance(result.get("status"), str):
            raise ValueError("invalid cache callback result")
        if result["status"] == "hit" and not isinstance(result.get("value"), str):
            raise ValueError("missing cached value")
        return result

    @property
    def path(self) -> str | None:
        """The path relative to the configuration's directory, with `/` separators.

        It's absolute for a file outside that directory, and `None` for
        standard input.
        """
        return self._request.get("path")

    @property
    def name(self) -> str | None:
        """The file name, or `None` for standard input."""
        return None if self.path is None else posixpath.basename(self.path)

    @property
    def root(self) -> Path:
        """The configuration's directory."""
        return Path(self._request["root"])

    @property
    def file(self) -> Path | None:
        """The absolute path, for finding the files beside this one.

        Read this document's text from `source`, because the host may be checking
        text that isn't on disk.
        """
        return None if self.path is None else self.root / self.path

    @property
    def prose(self) -> str:
        """The decoded prose. The rule must require `prose`."""
        self._require("prose")
        return self._request["prose"]["text"]

    @property
    def words(self) -> int:
        """The number of words in the prose. The rule must require `prose`."""
        self._require("prose")
        return self._request["prose"]["words"]

    @property
    def source(self) -> str:
        """The file's exact text. The rule must require `source`."""
        self._require("source")
        return self._request["source"]

    @cached_property
    def markdown_tree(self) -> tuple[MarkdownNode, ...]:
        """Read the tree requested with source and markdown_tree@1."""
        if "markdown_tree" not in self._request:
            raise ValueError("the manifest's `requires` must list 'markdown_tree@1'")
        index = self._located_source.character_index
        nodes = []
        for item in self._request["markdown_tree"]:
            span = item["span"]
            parent = item.get("parent")
            if not nodes:
                if item["kind"] != "document" or parent is not None:
                    raise ValueError("expected a Markdown document root")
            elif type(parent) is not int or not 0 <= parent < len(nodes):
                raise ValueError("invalid Markdown parent")
            definition = item.get("definition_span")
            nodes.append(
                MarkdownNode(
                    item["kind"],
                    index(span["start"]),
                    index(span["end"]),
                    parent,
                    item.get("level"),
                    item.get("destination"),
                    item.get("link_kind"),
                    (index(definition["start"]), index(definition["end"]))
                    if definition is not None
                    else None,
                )
            )
        if not nodes:
            raise ValueError("missing Markdown document root")
        return tuple(nodes)

    @cached_property
    def comment_spans(self) -> tuple[CommentSpan, ...] | None:
        """Ordered ranges including delimiters, or None for unsupported formats."""
        self._require("comment_spans")
        comments = self._request["comment_spans"]
        if not comments["supported"]:
            return None
        index = self._located_source.character_index

        def bounds(span: Mapping) -> tuple[int, int]:
            return index(span["start"]), index(span["end"])

        return tuple(
            CommentSpan(
                *bounds(item["span"]),
                documentation=item["documentation"],
                context=bounds(context) if (context := item.get("context")) else None,
                context_complete=item["context_complete"],
            )
            for item in comments["spans"]
        )

    @property
    def comment_errors(self) -> tuple[str, ...]:
        """Extraction errors that the host also reports."""
        self._require("comment_spans")
        return tuple(self._request["comment_spans"]["errors"])

    @property
    def front_matter(self) -> dict | None:
        """The decoded YAML fields in source order, or `None` without front matter.

        Empty front matter gives an empty dictionary. Each use returns a new copy.
        The rule must require `front_matter`.
        """
        self._require("front_matter")
        fields = self._request["front_matter"]["fields"]
        order = {pointer: index for index, pointer in enumerate(self._locations)}
        return cast("dict | None", _ordered(fields, "", order))

    @property
    def data(self) -> object:
        """A fresh copy of the decoded YAML or JSON, with keys in source order."""
        self._require("data")
        order = {pointer: index for index, pointer in enumerate(self._locations)}
        return _ordered(self._request["data"]["value"], "", order)

    def _require(self, name: str) -> None:
        if name not in self._request:
            raise ValueError(f"the manifest's `requires` must list {name!r}")

    @cached_property
    def _located_prose(self) -> LocatedText:
        return LocatedText(self.prose)

    @cached_property
    def _located_source(self) -> LocatedText:
        return LocatedText(self.source)

    @cached_property
    def _locations(self) -> dict[str, dict]:
        locations = self._request[
            "data" if "data" in self._request else "front_matter"
        ]["locations"]
        return {location["pointer"]: location for location in locations}

    def prose_finding(
        self,
        start: int,
        end: int,
        message: str,
        fix: Fix | None = None,
        *,
        code: str | None = None,
    ) -> DocumentFinding:
        """Report a nonempty character range of `prose`."""
        text = self._located_prose
        location = {"kind": "prose", "span": text.span(start, end)}
        return DocumentFinding(location, message, _fix(fix, text), code)

    def ast_span(self, node: ast.AST) -> tuple[int, int]:
        """Return character indexes into source for a node parsed from it.

        Pass the pair to source_finding or Edit. Invalid locations raise ValueError.
        """
        return self._located_source.ast_span(node)

    def source_finding(
        self,
        start: int,
        end: int,
        message: str,
        fix: Fix | None = None,
        *,
        code: str | None = None,
    ) -> DocumentFinding:
        """Report a nonempty character range of `source`."""
        text = self._located_source
        location = {"kind": "source", "span": text.span(start, end)}
        return DocumentFinding(location, message, _fix(fix, text), code)

    def _location(self, pointer: str) -> dict:
        if "data" not in self._request:
            self._require("front_matter")
        location = self._locations.get(pointer)
        if location is None:
            raise ValueError(f"the input has no field at {pointer!r}")
        return location

    def field_range(self, pointer: str) -> tuple[int, int] | None:
        """The start and end of a field's value in `source`, with any quotes.

        It's `None` for a list, a mapping, and an empty value. The rule must require
        `source` and either `front_matter` or `data`.
        """
        source = self.source.encode()
        span = self._location(pointer).get("value")
        if span is None:
            return None
        start = len(source[: span["start"]].decode())
        return start, start + len(source[span["start"] : span["end"]].decode())

    def key_finding(
        self, pointer: str, message: str, *, code: str | None = None
    ) -> DocumentFinding:
        """Report the mapping key at a JSON Pointer."""
        key = self._location(pointer).get("key")
        if key is None:
            raise ValueError(f"no key at {pointer!r}")
        return DocumentFinding({"kind": "source", "span": key}, message, code=code)

    def field_finding(
        self,
        pointer: str,
        message: str,
        fix: Fix | None = None,
        *,
        code: str | None = None,
    ) -> DocumentFinding:
        """Report a field by its JSON Pointer, such as `/tags/0`.

        The finding covers the value. For a list, a mapping, or an empty value, it
        covers the nearest key or the whole file if there is none.
        A field that doesn't exist is an error, so use
        `file_finding` for a missing one. A fix edits `source`, so it needs the
        rule to require that. `field_range` gives the indexes to edit.
        """
        location = self._location(pointer)
        while "value" not in location and "key" not in location:
            if not pointer:
                return self.file_finding(message, fix, code=code)
            pointer = pointer.rpartition("/")[0]
            location = self._locations[pointer]
        span = location.get("value") or location["key"]
        edits = None if fix is None else _fix(fix, self._located_source)
        return DocumentFinding({"kind": "source", "span": span}, message, edits, code)

    def file_finding(
        self, message: str, fix: Fix | None = None, *, code: str | None = None
    ) -> DocumentFinding:
        """Report the whole file, for a problem that no text shows.

        A fix edits `source`, so it needs the rule to require that.
        """
        edits = None if fix is None else _fix(fix, self._located_source)
        return DocumentFinding({"kind": "file"}, message, edits, code)


def _ordered(value: object, pointer: str, order: Mapping[str, int]) -> object:
    """Copy a value, with each mapping's keys in source order."""
    if isinstance(value, list):
        return [
            _ordered(item, f"{pointer}/{index}", order)
            for index, item in enumerate(value)
        ]
    if not isinstance(value, dict):
        return value
    names = {
        f"{pointer}/{name.replace('~', '~0').replace('/', '~1')}": name
        for name in value
    }
    return {
        names[child]: _ordered(value[names[child]], child, order)
        for child in sorted(names, key=order.__getitem__)
    }


def _fix(fix: Fix | None, text: LocatedText) -> dict | None:
    if fix is None:
        return None
    return {
        "safety": fix.safety,
        "edits": [
            {
                "span": text.byte_span(edit.start, edit.end),
                "replacement": edit.replacement,
            }
            for edit in fix.edits
        ],
    }


@dataclass(frozen=True)
class DocumentRule:
    """A predicate over one document.

    It's for rules that require `prose`, `source` (optionally with `comment_spans`),
    `front_matter`, or `data`.
    """

    check: Callable[[Document, dict], Iterable[DocumentFinding] | None]

    def result(self, document: Document, options: dict) -> dict:
        # Exports run sequentially and share the document's cached text indexes.
        document._examined = None
        document._dependencies = None
        findings = []
        try:
            for finding in self.check(document, options) or ():
                if not isinstance(finding, DocumentFinding):
                    raise TypeError("a document rule returns the document's findings")
                findings.append(finding.encode())
        except Exception as error:
            if not findings and document._examined is None:
                raise
            return {
                "findings": findings,
                "errors": [f"{type(error).__name__}: {error}"],
                **document._coverage(),
            }
        result = {"findings": findings, **document._coverage()}
        if document._dependencies is not None:
            result["dependencies"] = {"values": document._dependencies}
        return result
