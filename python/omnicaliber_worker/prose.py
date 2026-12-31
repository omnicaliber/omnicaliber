"""Native string ranges in document text, without a native parser dependency."""

import ast
import re
from bisect import bisect_left
from functools import cached_property
from itertools import accumulate
from typing import TypedDict


class Span(TypedDict):
    """A UTF-8 byte range for the worker protocol."""

    start: int
    end: int


class LocatedText:
    """Index the exact string searched once for all matches."""

    def __init__(self, text: str) -> None:
        self._text = text
        # Each character of ASCII text is one byte, so its indexes are offsets.
        self._offsets = (
            None
            if text.isascii()
            else tuple(accumulate((len(c.encode()) for c in text), initial=0))
        )

    def character_index(self, offset: int) -> int:
        """Return the string index at a UTF-8 byte boundary."""
        if type(offset) is int and offset >= 0:
            if self._offsets is None:
                if offset <= len(self._text):
                    return offset
            else:
                index = bisect_left(self._offsets, offset)
                if index < len(self._offsets) and self._offsets[index] == offset:
                    return index
        raise ValueError("invalid UTF-8 byte offset")

    def span(self, start: int, end: int) -> Span:
        """Convert a nonempty character range; reject invalid indexes."""
        if start == end:
            raise ValueError("expected a nonempty range within decoded text")
        return self.byte_span(start, end)

    def byte_span(self, start: int, end: int) -> Span:
        """Return UTF-8 byte offsets for the character range [start, end).

        Empty matches are valid, including at the end of the string.
        Raise ValueError for noninteger, reversed or out-of-bounds indexes.
        """
        if type(start) is not int or type(end) is not int:
            raise ValueError("indexes must be integers")
        if not 0 <= start <= end <= len(self._text):
            raise ValueError("expected 0 <= start <= end <= text length")
        if self._offsets is None:
            return {"start": start, "end": end}
        return {"start": self._offsets[start], "end": self._offsets[end]}

    @cached_property
    def _lines(self) -> list[tuple[int, int]]:
        """Character ranges excluding Python's physical line terminators."""
        lines = []
        start = 0
        for match in re.finditer(r"\r\n?|\n", self._text):
            lines.append((start, match.start()))
            start = match.end()
        lines.append((start, len(self._text)))
        return lines

    def _ast_offset(self, line: object, column: object) -> int:
        if type(line) is not int or type(column) is not int:
            raise ValueError("AST locations require integer line and byte column")
        if not 1 <= line <= len(self._lines):
            raise ValueError("AST line outside source")
        start, end = self._lines[line - 1]
        offsets = self._offsets
        if offsets is None:
            if not 0 <= column <= end - start:
                raise ValueError("AST column outside line")
            return start + column
        target = offsets[start] + column
        if not offsets[start] <= target <= offsets[end]:
            raise ValueError("AST column outside line")
        index = bisect_left(offsets, target, start, end + 1)
        if offsets[index] != target:
            raise ValueError("AST column inside UTF-8 character")
        return index

    def ast_span(self, node: ast.AST) -> tuple[int, int]:
        """Return [start, end) character indexes for a node parsed from this text.

        Raise ValueError for missing, invalid or reversed locations.
        """
        start = self._ast_offset(
            getattr(node, "lineno", None), getattr(node, "col_offset", None)
        )
        end = self._ast_offset(
            getattr(node, "end_lineno", None), getattr(node, "end_col_offset", None)
        )
        if end < start:
            raise ValueError("reversed AST range")
        return start, end
