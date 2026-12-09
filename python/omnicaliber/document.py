"""Immutable source snapshots; all spans use UTF-8 byte offsets."""

from collections.abc import Iterator
from dataclasses import dataclass, field

from . import _native
from .prose import ProseView


@dataclass(frozen=True)
class Location:
    start: int
    end: int
    line: int
    column: int  # One-based UTF-8 byte column, matching Rust.
    context: str  # Entire original source line.
    prefix: str  # Source line up to the finding, for rendering a caret.
    source_text: str


@dataclass(frozen=True)
class Document:
    source: str
    nodes: tuple[_native.Node, ...] = field(init=False)
    _prose: ProseView = field(init=False, repr=False)
    _snapshot: _native.Snapshot = field(init=False, repr=False)

    def __post_init__(self) -> None:
        snapshot = _native.Snapshot(self.source)
        object.__setattr__(self, "nodes", tuple(snapshot.nodes))
        object.__setattr__(self, "_prose", ProseView(snapshot))
        object.__setattr__(self, "_snapshot", snapshot)

    def prose(self) -> ProseView:
        """Return the shared document-wide prose snapshot."""
        return self._prose

    def source_text(self, start: int, end: int) -> str:
        """Return original spelling, rejecting invalid spans/UTF-8 boundaries."""
        return self._snapshot.source_text(start, end)

    def location(self, start: int, end: int) -> Location:
        """Locate a span and recover its starting line as surrounding context."""
        line, column, context, prefix, spelling = self._snapshot.location(start, end)
        return Location(start, end, line, column, context, prefix, spelling)

    def ancestors(self, node: _native.Node) -> Iterator[_native.Node]:
        """Walk parents in this snapshot, nearest first."""
        parent = node.parent
        while parent is not None:
            ancestor = self.nodes[parent]
            yield ancestor
            parent = ancestor.parent
