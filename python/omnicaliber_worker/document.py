"""Rules that check one document's path, source, or decoded prose."""

from __future__ import annotations

import posixpath
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from functools import cached_property
from pathlib import Path
from typing import Literal

from .prose import LocatedText

Safety = Literal["safe", "unsafe", "display"]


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

    def encode(self) -> dict:
        encoded = {"location": self.location, "message": self.message}
        return encoded if self.fix is None else {**encoded, "fix": self.fix}


class Document:
    """The checked file. Every rule of one request shares it, so it has no setters."""

    def __init__(self, request: Mapping) -> None:
        self._request = request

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

    def _require(self, name: str) -> None:
        if name not in self._request:
            raise ValueError(f"the manifest's `requires` must list {name!r}")

    @cached_property
    def _located_prose(self) -> LocatedText:
        return LocatedText(self.prose)

    @cached_property
    def _located_source(self) -> LocatedText:
        return LocatedText(self.source)

    def prose_finding(
        self, start: int, end: int, message: str, fix: Fix | None = None
    ) -> DocumentFinding:
        """Report a nonempty character range of `prose`."""
        text = self._located_prose
        location = {"kind": "prose", "span": text.span(start, end)}
        return DocumentFinding(location, message, _fix(fix, text))

    def source_finding(
        self, start: int, end: int, message: str, fix: Fix | None = None
    ) -> DocumentFinding:
        """Report a nonempty character range of `source`."""
        text = self._located_source
        location = {"kind": "source", "span": text.span(start, end)}
        return DocumentFinding(location, message, _fix(fix, text))

    def file_finding(self, message: str, fix: Fix | None = None) -> DocumentFinding:
        """Report the whole file, for a problem that no text shows.

        A fix edits `source`, so it needs the rule to require that.
        """
        edits = None if fix is None else _fix(fix, self._located_source)
        return DocumentFinding({"kind": "file"}, message, edits)


def _fix(fix: Fix | None, text: LocatedText) -> dict | None:
    if fix is None:
        return None
    return {
        "safety": fix.safety,
        "edits": [
            {
                "span": text.edit_span(edit.start, edit.end),
                "replacement": edit.replacement,
            }
            for edit in fix.edits
        ],
    }


@dataclass(frozen=True)
class DocumentRule:
    """A predicate over one document, for rules that require `prose` or `source`."""

    check: Callable[[Document, dict], Iterable[DocumentFinding] | None]

    def result(self, document: Document, options: dict) -> dict:
        findings = []
        for finding in self.check(document, options) or ():
            if not isinstance(finding, DocumentFinding):
                raise TypeError("a document rule returns the document's findings")
            findings.append(finding.encode())
        return {"findings": findings}
