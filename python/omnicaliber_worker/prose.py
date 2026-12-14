"""Native string ranges in document text, without a native parser dependency."""

from itertools import accumulate
from typing import TypedDict


class Span(TypedDict):
    """A UTF-8 byte range for the worker protocol."""

    start: int
    end: int


class LocatedText:
    """Index text once; the host retains original-source mapping."""

    def __init__(self, text: str) -> None:
        self._length = len(text)
        # Each character of ASCII text is one byte, so its indexes are offsets.
        self._offsets = (
            None
            if text.isascii()
            else tuple(accumulate((len(c.encode()) for c in text), initial=0))
        )

    def span(self, start: int, end: int) -> Span:
        """Convert a nonempty character range; reject invalid indexes."""
        if start == end:
            raise ValueError("expected a nonempty range within decoded text")
        return self.edit_span(start, end)

    def edit_span(self, start: int, end: int) -> Span:
        """Convert a character range that may be empty, for an insertion."""
        if type(start) is not int or type(end) is not int:
            raise ValueError("indexes must be integers")
        if not 0 <= start <= end <= self._length:
            raise ValueError("expected a range within the text")
        if self._offsets is None:
            return {"start": start, "end": end}
        return {"start": self._offsets[start], "end": self._offsets[end]}
