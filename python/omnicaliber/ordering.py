"""Evaluate temporal patterns on one ordered sequence of classified events."""

import json
from collections.abc import Mapping, Sequence
from typing import TypedDict

from . import _native


class OrderingReport(TypedDict):
    """Event indices, with None for an occurrence that was missing."""

    violations: list[int | None]
    inconclusive: list[int | None]


def evaluate_ordering(
    *,
    events: Sequence[Mapping[str, object]],
    complete: bool,
    checks: Sequence[Mapping[str, object]],
) -> list[OrderingReport]:
    """Return one report per check. The caller retains each event's evidence."""
    batch = {"events": events, "complete": complete, "checks": checks}
    return json.loads(_native.evaluate_ordering(json.dumps(batch, allow_nan=False)))
