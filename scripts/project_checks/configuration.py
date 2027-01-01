import json
import subprocess
from collections.abc import Iterator

from omnicaliber_worker import Document, DocumentFinding
from project_checks.fences import fences
from project_checks.paths import DATA, ROOT


def configs(source: str) -> Iterator[tuple[int, str]]:
    schema = ROOT / "schemas/omnicaliber.schema.json"
    keys = json.loads(schema.read_text())["properties"].keys()
    for start, block in fences(source, {"json"}):
        if not block.lstrip().startswith("{"):
            continue
        try:
            obj = json.loads(block)
        except json.JSONDecodeError:
            yield start, block
            continue
        if "protocol" in obj or {"files", "check"} <= obj.keys():
            continue
        rules = obj.get("rules")
        if isinstance(rules, dict) and any(
            isinstance(rule, dict) and "options_schema" in rule
            for rule in rules.values()
        ):
            continue
        if {"repository", "workflow", "cache"} <= obj.keys():
            continue
        if obj.keys() & keys:
            yield start, block


def validate(blocks: list[str]) -> list[str | None]:
    result = subprocess.run(
        ["node", "docs-site/check-examples.mjs"],  # noqa: S607
        input=json.dumps(blocks),
        text=True,
        stdout=subprocess.PIPE,
        check=True,
        timeout=60,
    )
    return json.loads(result.stdout)


def configuration(doc: Document, _options: dict) -> Iterator[DocumentFinding]:
    errors = json.loads((DATA / "configs.json").read_text())
    blocks = list(configs(doc.source))
    doc.report_targets(len(blocks))
    for start, block in blocks:
        if error := errors[block]:
            yield doc.source_finding(
                start, start + 1, f"Correct the configuration. {error}"
            )
