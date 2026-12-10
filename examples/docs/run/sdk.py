"""Check text in-process with a built-in rule and a project rule."""

import sys

from omnicaliber import Document, Finding, NoEmDash, run


class NoTodo:
    def check(self, document):
        source = document.source.encode()
        start = source.find(b"TODO")
        while start >= 0:
            location = document.location(start, start + len(b"TODO"))
            yield Finding("project/no-todo", "Resolve the TODO.", location)
            start = source.find(b"TODO", start + 1)


document = Document("Café — TODO: add the release date.\n")
rules = {"omnicaliber/no-em-dash": NoEmDash(), "project/no-todo": NoTodo()}
report = run(document, rules, path="notes.md")["report"]
if report["completion"] != "complete":
    sys.exit("The check did not complete.")
for artifact in report["artifacts"]:
    for finding in artifact["findings"]:
        fragment = finding["fragments"][0]
        print(
            f"{artifact['path']}:{fragment['line']}:{fragment['column']}",
            finding["rule_id"],
            finding["message"],
        )
