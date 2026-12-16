"""Shared Rust results, baseline matching, and completion for Python rules."""

import json
import os
import re
from collections.abc import Mapping
from typing import Any, cast

from . import _native
from .document import Document
from .rules import BuiltinRule, EmDashFrequency, Finding, Rule, _builtin_rule_id


def _capture(finding: Finding) -> dict[str, Any]:
    frequency = finding.frequency
    locations = frequency.locations if frequency is not None else (finding.location,)
    captured = {
        "message": finding.message,
        "severity": finding.severity,
        "confidence": finding.confidence,
        "finding_code": finding.finding_code,
        "spans": [{"start": item.start, "end": item.end} for item in locations],
        "frequency": None
        if frequency is None
        else {
            "count": frequency.count,
            "words": frequency.words,
            "rate": frequency.per_1000_words,
            "per": 1000,
            "maximum": frequency.max_per_1000_words,
        },
    }
    # Validate each item before it can invalidate the whole binding envelope.
    json.dumps(captured, allow_nan=False)
    return captured


def run(
    document: Document,
    rules: Mapping[str, Rule | BuiltinRule],
    *,
    path: str,
    baseline: str | None = None,
    generate_baseline: bool = False,
    semantics: str = "source-check-v1",
    revision: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """Evaluate named rules once and return report, baseline, and baseline_error.

    The SDK report has no CLI command outcome. Read ``gate`` and ``completion``
    in the report and check ``baseline_error`` alongside it.

    Keys are qualified IDs, such as omnicaliber/no-em-dash or project/terminology.
    Rust evaluates built-in handles; custom rules' check methods run once here.
    Callback exceptions preserve findings already yielded and make work incomplete.
    Baselines are JSON strings; persistence belongs to the caller.
    """
    for identity, rule in rules.items():
        if re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", identity) is None:
            raise ValueError(f"rule identity must use canonical owner/name: {identity}")
        if identity.startswith("builtin/"):
            raise ValueError(f"obsolete first-party rule identity: {identity}")
        builtin = _builtin_rule_id(rule)
        if (
            identity.startswith("omnicaliber/") or builtin is not None
        ) and builtin != identity:
            raise ValueError(
                f"reserved identity requires its SDK-owned handle: {identity}"
            )
    checks = []
    builtin_rules: dict[str, dict[str, float]] = {}
    for identity, rule in rules.items():
        if _builtin_rule_id(rule) is not None:
            builtin_rules[identity] = (
                {"max_per_1000_words": rule.max_per_1000_words}
                if isinstance(rule, EmDashFrequency)
                else {}
            )
            continue
        findings = []
        failures = []
        try:
            # Subclassed handles carry no provenance; without check they fail here.
            for finding in cast(Rule, rule).check(document):
                try:
                    findings.append(_capture(finding))
                except Exception as error:
                    failures.append(str(error) or type(error).__name__)
        except Exception as error:
            failures.append(str(error) or type(error).__name__)
        checks.append({"id": identity, "findings": findings, "failures": failures})
    request = json.dumps(
        {
            "path": path,
            "source": document.source,
            "checks": checks,
            "builtin_rules": builtin_rules,
            "semantics": semantics,
            "revision": revision,
        }
    )
    return json.loads(_native.finish_run(request, baseline, generate_baseline))


def check_file(
    data: bytes | bytearray | memoryview,
    *,
    config: Mapping[str, Any],
    config_dir: str | os.PathLike[str],
    path: str | os.PathLike[str],
    format: str | None = None,
    baseline: str | None = None,
    generate_baseline: bool = False,
    allow_config_commands: bool = False,
) -> dict[str, Any]:
    """Check one file's bytes with a configuration and return report, baseline,
    and baseline_error.

    The SDK report has no CLI command outcome. Read ``gate`` and ``completion``
    in the report and check ``baseline_error`` alongside it.

    ``config`` has the schema the CLI reads: its rules, overrides, severity
    policy, and extractors apply. ``config_dir`` anchors override globs and
    extractor commands; a relative directory resolves against the working
    directory. ``path`` names the file, relative to ``config_dir`` or absolute,
    and selects overrides; ``format`` defaults to the one its extension implies,
    as in the CLI, and a missing or unknown extension needs ``format``. PDF, DOCX,
    audio, and image routes run the configured extractors as subprocesses.

    An extractor that sets ``command`` runs only with
    ``allow_config_commands=True``; otherwise the rules that need it fail by
    name. Pass it only for a configuration you trust, because the command runs
    with this process's permissions.
    """
    return json.loads(
        _native.check_file(
            bytes(data),
            json.dumps(config),
            os.path.abspath(config_dir),
            os.fspath(path),
            format,
            baseline,
            generate_baseline,
            allow_config_commands,
        )
    )


def list_rules() -> list[dict[str, Any]]:
    """List composed metadata and option schemas without evaluating a rule."""
    return json.loads(_native.rule_catalog())
