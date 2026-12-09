"""Custom detectors over Rust-owned eligible prose and measurements."""

from collections.abc import Iterable
from dataclasses import dataclass, field

from . import _native


@dataclass(frozen=True)
class Occurrence:
    """Source fragments use UTF-8 byte offsets; markup between them is excluded."""

    spans: tuple[tuple[int, int], ...]
    _range: tuple[int, int] = field(repr=False)
    _view: ProseView = field(repr=False, compare=False)


@dataclass(frozen=True)
class FrequencyPolicy:
    maximum: float
    per: float = 1000

    def __post_init__(self) -> None:
        for value in (self.maximum, self.per):
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                raise ValueError("frequency values must be numbers")
        _native.validate_frequency(self.per, self.maximum)


@dataclass(frozen=True)
class FrequencyResult:
    occurrences: tuple[Occurrence, ...]
    words: int
    rate: float
    policy: FrequencyPolicy
    exceeded: bool

    @property
    def count(self) -> int:
        return len(self.occurrences)


@dataclass(frozen=True)
class ProseView:
    _snapshot: _native.Snapshot = field(repr=False)
    text: str = field(init=False)
    words: int = field(init=False)

    def __post_init__(self) -> None:
        object.__setattr__(self, "text", self._snapshot.text)
        object.__setattr__(self, "words", self._snapshot.words)

    def _occurrence(self, span: tuple[int, int]) -> Occurrence:
        return Occurrence(tuple(self._snapshot.spans(*span)), span, self)

    def find(self, literal: str) -> tuple[Occurrence, ...]:
        """Find decoded literal text, including entities and inline formatting."""
        return tuple(self._occurrence(span) for span in self._snapshot.find(literal))

    def occurrence(self, start: int, end: int) -> Occurrence:
        """Map Python string indexes in text to original source fragments."""
        if any(
            isinstance(i, bool)
            or not isinstance(i, int)
            or not 0 <= i <= len(self.text)
            for i in (start, end)
        ):
            raise ValueError("text indexes must be integers within the prose")
        return self._occurrence(self._snapshot.text_range(start, end))

    def frequency(
        self, occurrences: Iterable[Occurrence], policy: FrequencyPolicy
    ) -> FrequencyResult:
        ranges = []
        for occurrence in occurrences:
            if occurrence._view is not self:
                raise ValueError("occurrence belongs to another prose view")
            ranges.append(occurrence._range)
        result = self._snapshot.evaluate(ranges, policy.per, policy.maximum)
        return FrequencyResult(
            tuple(self._occurrence(span) for span in result.ranges),
            result.words,
            result.rate,
            policy,
            result.exceeded,
        )
