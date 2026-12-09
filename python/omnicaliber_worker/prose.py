"""Native string ranges in decoded prose, without a native parser dependency."""

from typing import TypedDict


class Span(TypedDict):
    """A nonempty UTF-8 byte range for the worker protocol."""

    start: int
    end: int


class LocatedText:
    """Index decoded text once; the host retains original-source mapping."""

    def __init__(self, text: str) -> None:
        offsets = [0]
        for character in text:
            offsets.append(offsets[-1] + len(character.encode("utf-8")))
        self._offsets = tuple(offsets)

    def span(self, start: int, end: int) -> Span:
        """Convert a nonempty character range; reject invalid indexes."""
        if type(start) is not int or type(end) is not int:
            raise ValueError("indexes must be integers")
        if not 0 <= start < end < len(self._offsets):
            raise ValueError("expected a nonempty range within decoded text")
        return {"start": self._offsets[start], "end": self._offsets[end]}
