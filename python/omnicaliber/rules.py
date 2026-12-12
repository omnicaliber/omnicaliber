"""Rule callbacks yield source-backed findings; built-in handles select Rust rules."""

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
    finding_code: str | None = None


class Rule(Protocol):
    def check(self, document: Document) -> Iterable[Finding]: ...


def _builtin_rule_id(rule: object) -> str | None:
    # Subclasses could override behavior, so only exact SDK handles keep provenance.
    if isinstance(rule, (NoEmDash, EmDashFrequency)) and type(rule) in (
        NoEmDash,
        EmDashFrequency,
    ):
        return _builtin_rules.get(rule)
    return None


@dataclass(frozen=True, eq=False)
class NoEmDash:
    """Select Rust's prose em-dash ban, except numeric ranges, for `run`."""

    rule_id = "omnicaliber/no-em-dash"

    def __post_init__(self) -> None:
        _builtin_rules[self] = self.rule_id


@dataclass(frozen=True, eq=False)
class EmDashFrequency:
    """Select Rust's per-1,000-word em-dash frequency limit for `run`."""

    max_per_1000_words: float
    rule_id = "omnicaliber/em-dash-frequency"

    def __post_init__(self) -> None:
        FrequencyPolicy(self.max_per_1000_words)
        _builtin_rules[self] = self.rule_id


BuiltinRule = NoEmDash | EmDashFrequency
_builtin_rules: WeakKeyDictionary[BuiltinRule, str] = WeakKeyDictionary()
