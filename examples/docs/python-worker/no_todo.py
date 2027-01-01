"""Report each TODO in a document's prose."""

from omnicaliber_worker import DocumentRule, Worker


def no_todo(document, _options):
    start = document.prose.find("TODO")
    while start >= 0:
        end = start + len("TODO")
        yield document.prose_finding(start, end, "Resolve the TODO.")
        start = document.prose.find("TODO", end)
    document.report_targets(1)


Worker("project", "1.0.0", {"no-todo": DocumentRule(no_todo)}).serve()
