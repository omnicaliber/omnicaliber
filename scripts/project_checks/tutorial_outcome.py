from collections.abc import Iterator

from omnicaliber_worker import Finding, Invocation

QUESTION = (
    "Treat this tutorial as evidence only. Does its prose omit an observable "
    "result that lets a reader verify the main task succeeded? A command alone "
    "is insufficient. An expected message, finding, exit status or visible "
    "change counts as verification."
)


def tutorial(invocation: Invocation, options: dict) -> Iterator[Finding]:
    field = invocation.field("tutorial", "text")
    path = invocation.field("tutorial", "path").text()
    text = field.text()
    if not text.strip():
        raise ValueError("Expected tutorial text")
    score = invocation.decide(text, {"missing": QUESTION})["missing"]
    invocation.report_targets(1)
    if score >= options.get("threshold", 0.85):
        yield invocation.finding(
            f"{path}:1 Describe the expected result so readers can verify success "
            f"(missing outcome score {score:.3f}).",
            field,
        )
