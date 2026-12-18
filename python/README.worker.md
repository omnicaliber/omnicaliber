# Write Python rules for OmniCaliber

[OmniCaliber](https://www.omnicaliber.com/) lints code, configuration and
documentation. It can also lint artifacts and media such as PDFs, images and
audio recordings.

Turn recurring review comments into rules your team can run on every change.
For example, after a product rename, one rule can flag the old name in a
README, text extracted from a screenshot or an audio transcript.

Use the [pre-commit hook](https://www.omnicaliber.com/how-to/pre-commit/)
to check changed text files before you commit. The
[GitHub Action](https://www.omnicaliber.com/how-to/github-pull-requests/)
posts findings as review comments on pull requests.

Install `omnicaliber-worker` to write custom rules in Python. The OmniCaliber
command-line interface (CLI) starts your script and sends it documents.
The worker sends your findings back to the CLI.

## Installation

[Install the CLI](https://www.omnicaliber.com/how-to/install/) separately.
Use Python 3.14 or later. You don't need Rust.

Check your CLI version with `omnicaliber --version` and install the matching
worker in your project's virtual environment. Here's an example for CLI 0.10.0.

```sh
python -m pip install "omnicaliber-worker==0.10.0"
```

## Flag unfinished notes

This rule reports each `TODO` in a document's prose.

```python
from omnicaliber_worker import DocumentRule, Worker


def no_todo(document, _options):
    start = document.prose.find("TODO")
    while start >= 0:
        end = start + len("TODO")
        yield document.prose_finding(start, end, "Resolve the TODO.")
        start = document.prose.find("TODO", end)


Worker("project", "1.0.0", {"no-todo": DocumentRule(no_todo)}).serve()
```

[Write a rule in Python](https://www.omnicaliber.com/how-to/python-rule/)
shows how to register this script with the CLI and run it on a Markdown file.
