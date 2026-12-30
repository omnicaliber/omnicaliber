"""Publish code snippets and check hook inventories and documentation syntax."""

import ast
import json
import re
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path

from markdown_it import MarkdownIt

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "python"))

from omnicaliber_worker import (  # noqa: E402
    CollectedSets,
    Fact,
    FileSetRule,
    Incomplete,
    Member,
    SetFinding,
    Worker,
)

STEP = "Lint changed documentation and skill instructions"
LANGUAGES = {
    "python": "python",
    "rust": "rust",
    "ts": "typescript",
    "typescript": "typescript",
}


def workflow(member: Member) -> Iterator[Fact | Incomplete]:
    data = member.data
    jobs = data.get("jobs") if isinstance(data, dict) else None
    job = jobs.get("linter") if isinstance(jobs, dict) else None
    if not isinstance(data, dict) or not isinstance(job, dict):
        yield Incomplete("Expected a linter job")
        return
    steps = job.get("steps")
    if not isinstance(steps, list) or not all(isinstance(s, dict) for s in steps):
        yield Incomplete("Expected jobs.linter.steps")
        return
    matches = [i for i, step in enumerate(steps) if step.get("name") == STEP]
    if len(matches) != 1:
        yield Incomplete(f"Expected one {STEP!r} step in linter")
        return
    index = matches[0]
    step = steps[index]
    script = step.get("run")
    shell = "bash"
    for scope in (data, job):
        defaults = scope.get("defaults", {})
        run = defaults.get("run", {}) if isinstance(defaults, dict) else None
        if not isinstance(run, dict):
            yield Incomplete("Expected a defaults.run mapping")
            return
        shell = run.get("shell", shell)
    if not isinstance(script, str) or step.get("shell", shell) not in ("bash", "sh"):
        yield Incomplete("Expected a shell script in the lint step")
        return
    lines = script.rstrip("\n").split("\n")
    if (
        lines[:1] != ["python - <<'PYTHON'"]
        or lines.count("PYTHON") != 1
        or lines[-1] != "PYTHON"
        or "${{" in script
    ):
        yield Incomplete("Expected one literal Python heredoc without expressions")
        return
    source = "\n".join(lines[1:-1])
    yield member.field_fact(
        f"/jobs/linter/steps/{index}/run", {"language": "python", "source": source}
    )


def extract(member: Member, _options: dict) -> Iterator[Fact | Incomplete]:
    if member.set == "workflow":
        member.declare_dependencies({})
        yield from workflow(member)
        return
    member.declare_dependencies({"markdown-it-py": None})
    offsets = [0, *(m.end() for m in re.finditer(r"\r\n?|\n", member.source))]
    offsets.append(len(member.source))
    for token in MarkdownIt().parse(member.source):
        if token.type != "fence" or token.map is None:
            continue
        language = LANGUAGES.get(token.info.strip())
        if language:
            start, end = token.map
            yield member.source_fact(
                offsets[start],
                offsets[end],
                {"language": language, "source": token.content},
            )


def hooks(sets: CollectedSets, options: dict) -> Iterator[SetFinding | Incomplete]:
    sets.declare_dependencies({})
    if not sets["workflow"].facts:
        if sets["workflow"].complete:
            yield Incomplete("Expected a workflow snippet")
        return
    for fact in sets["workflow"].facts:
        if fact.value["language"] != "python":
            yield Incomplete(f"{fact.path}: expected Python")
            continue
        try:
            body = ast.parse(fact.value["source"]).body
        except SyntaxError as error:
            yield Incomplete(f"{fact.path}: Python syntax error at {error.lineno}")
            continue
        assignments = [
            i
            for i, node in enumerate(body)
            if isinstance(node, ast.Assign)
            and any(isinstance(t, ast.Name) and t.id == "hooks" for t in node.targets)
        ]
        if len(assignments) != 1:
            yield Incomplete(f"{fact.path}: expected one hooks assignment")
            continue
        match body[assignments[0] :]:
            case [
                ast.Assign(targets=[ast.Name(id="hooks")], value=ast.List(elts=items)),
                ast.For(iter=ast.Name(id="hooks")),
                *_,
            ]:
                pass
            case _:
                yield Incomplete(f"{fact.path}: expected a list followed by its loop")
                continue
        names = set()
        dynamic = False
        for item in items:
            if not isinstance(item, ast.Constant) or not isinstance(item.value, str):
                dynamic = True
            elif item.value in names:
                yield fact.finding(f"Duplicate hook {item.value}", requires_complete=[])
            else:
                names.add(item.value)
        if dynamic:
            yield Incomplete(f"{fact.path}: dynamic hooks prevent checking omissions")
        else:
            for name in options["required"]:
                if name not in names:
                    yield fact.finding(
                        f"Missing {name} in hooks for {STEP}", requires_complete=[]
                    )


def syntax(sets: CollectedSets, _options: dict) -> Iterator[SetFinding | Incomplete]:
    sets.declare_dependencies({"snippet-syntax": None})
    facts = sets["docs"].facts
    if not facts:
        yield Incomplete("No supported examples found")
        return
    result = subprocess.run(  # noqa: S603 - fixed local parser, input only on stdin
        [ROOT / "target/debug/examples/snippet-syntax"],
        input=json.dumps([fact.value for fact in facts]),
        text=True,
        capture_output=True,
        timeout=10,
        check=True,
    )
    for fact, errors in zip(facts, json.loads(result.stdout), strict=True):
        language = fact.value["language"]
        if errors is None:
            yield Incomplete(f"{fact.path}: unsupported snippet language {language}")
            continue
        if language == "python" and not errors:
            try:
                ast.parse(fact.value["source"])
            except SyntaxError as error:
                errors.append(f"{error.msg} at line {error.lineno}")
        if errors:
            details = "\n".join(errors)
            yield fact.finding(f"{language} example: {details}", requires_complete=[])


if __name__ == "__main__":
    Worker(
        "snippets",
        "1.0.0",
        {
            "extract": FileSetRule(collect=extract),
            "hooks": FileSetRule(compare=hooks),
            "syntax": FileSetRule(compare=syntax),
        },
    ).serve()
