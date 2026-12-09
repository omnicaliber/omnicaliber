"""Rules consume one parsed snapshot and yield source-backed findings."""

from collections.abc import Iterable
from dataclasses import dataclass
from typing import Literal, Protocol
from weakref import WeakKeyDictionary

from .document import Document, Location
from .prose import FrequencyPolicy


@dataclass(frozen=True)
class Frequency:
    count: int
    words: int
    per_1000_words: float
    max_per_1000_words: float
    locations: tuple[Location, ...]


@dataclass(frozen=True)
class Finding:
    rule_id: str
    message: str
    location: Location
    frequency: Frequency | None = None
    severity: Literal["info", "warning", "error"] = "error"
    confidence: float | None = None
    check_id: str | None = None


class Rule(Protocol):
    def check(self, document: Document) -> Iterable[Finding]: ...


def _em_dash_findings(
    document: Document, maximum: float | None = None
) -> Iterable[Finding]:
    for finding in document._snapshot.em_dash_findings(maximum):
        stats = finding.frequency
        frequency = None
        if stats is not None:
            locations = tuple(document.location(*span) for span in stats.spans)
            frequency = Frequency(
                len(locations), stats.words, stats.rate, stats.maximum, locations
            )
        yield Finding(
            finding.rule_id,
            finding.message,
            document.location(finding.start, finding.end),
            frequency,
        )


def em_dash_locations(document: Document) -> Iterable[Location]:
    """Return every eligible occurrence independently of any frequency limit."""
    for finding in _em_dash_findings(document):
        yield finding.location


def _builtin_rule_id(rule: Rule) -> str | None:
    if isinstance(rule, (NoEmDash, EmDashFrequency)) and type(rule) in (
        NoEmDash,
        EmDashFrequency,
    ):
        return _builtin_rules.get(rule)
    return None


@dataclass(frozen=True, eq=False)
class NoEmDash:
    """Ban prose em dashes, except numeric ranges."""

    rule_id = "omnicaliber/no-em-dash"

    def __post_init__(self) -> None:
        _builtin_rules[self] = self.rule_id

    def check(self, document: Document) -> Iterable[Finding]:
        yield from _em_dash_findings(document)


@dataclass(frozen=True, eq=False)
class EmDashFrequency:
    """Report once when document prose exceeds an explicit per-1,000-word limit."""

    max_per_1000_words: float
    rule_id = "omnicaliber/em-dash-frequency"

    def __post_init__(self) -> None:
        FrequencyPolicy(self.max_per_1000_words)
        _builtin_rules[self] = self.rule_id

    def check(self, document: Document) -> Iterable[Finding]:
        yield from _em_dash_findings(document, self.max_per_1000_words)


_builtin_rules: WeakKeyDictionary[NoEmDash | EmDashFrequency, str] = WeakKeyDictionary()


def lint(document: Document, rules: Iterable[Rule]) -> list[Finding]:
    """Run explicitly supplied Python rules against the same parsed snapshot."""
    return sorted(
        (finding for rule in rules for finding in rule.check(document)),
        key=lambda finding: (finding.location.start, finding.rule_id),
    )
