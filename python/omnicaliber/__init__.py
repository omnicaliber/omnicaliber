"""Rust Markdown parsing and a minimal Python rule interface."""

from ._native import compare_dates, compare_decimal, search_corpus, select_corpus
from .document import Document, Location
from .prose import FrequencyPolicy, FrequencyResult, Occurrence, ProseView
from .rules import (
    EmDashFrequency,
    Finding,
    Frequency,
    NoEmDash,
    Rule,
    em_dash_locations,
    lint,
)
from .run import list_rules, run

__all__ = [
    "Document",
    "EmDashFrequency",
    "Finding",
    "Frequency",
    "FrequencyPolicy",
    "FrequencyResult",
    "Location",
    "NoEmDash",
    "Occurrence",
    "ProseView",
    "Rule",
    "compare_dates",
    "compare_decimal",
    "em_dash_locations",
    "lint",
    "list_rules",
    "run",
    "search_corpus",
    "select_corpus",
]
