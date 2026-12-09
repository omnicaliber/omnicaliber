"""Report scanner findings using host-validated evidence."""

import sys
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))
from omnicaliber_worker import Finding, InputRule, Invocation, Worker


def check(invocation: Invocation, _options: dict) -> Iterable[Finding]:
    for diagnostic in invocation.inputs["diagnostics"]["diagnostics"]:
        yield invocation.finding(
            diagnostic["message"], invocation.evidence("diagnostics", diagnostic["id"])
        )


if __name__ == "__main__":
    Worker("code-diagnostics", "1.0.0", {"ownership": InputRule(check)}).serve()
