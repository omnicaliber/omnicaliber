"""Rust Markdown parsing, Python rule callbacks, and shared Rust runs."""

from ._native import compare_dates, compare_decimal, search_corpus, select_corpus
from .document import Document, Location
from .prose import FrequencyPolicy, FrequencyResult, Occurrence, ProseView
from .rules import EmDashFrequency, Finding, Frequency, NoEmDash, Rule
from .run import check_file, list_rules, run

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
    "check_file",
    "compare_dates",
    "compare_decimal",
    "list_rules",
    "run",
    "search_corpus",
    "select_corpus",
]
