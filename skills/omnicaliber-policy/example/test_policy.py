"""Run from the example directory with the matching OmniCaliber CLI on PATH."""

import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

TERM = "omnicaliber/preferred-terms"
BIN = "warehouse/bin-check"


class Policy(unittest.TestCase):
    def check(
        self,
        path: str,
        text: str,
        rule: str,
        expected: str | None = None,
        *,
        selected: bool = True,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("omnicaliber.json", "warehouse.json", "bin_check.py"):
                shutil.copy(name, root)
            (root / path).parent.mkdir()
            (root / path).write_text(text, encoding="utf-8")
            run = subprocess.run(  # noqa: S603 - fixed fixtures and CLI arguments
                ["omnicaliber", "check", "--output-format", "json", path],  # noqa: S607 - test the CLI on PATH
                cwd=root,
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            self.assertEqual(run.returncode, int(expected is not None), run.stderr)
            (artifact,) = json.loads(run.stdout)["artifacts"]
            self.assertEqual(artifact["path"], path)
            self.assertFalse(artifact["failures"])
            self.assertEqual(rule in artifact["completed"], selected)
            if expected is None:
                self.assertEqual(artifact["findings"], [])
                return
            (finding,) = artifact["findings"]
            self.assertEqual(finding["rule_id"], rule)
            if rule == TERM:
                (edit,) = finding["fix"]["edits"]
                self.assertEqual(edit["replacement"], "invoice")
            (fragment,) = finding["fragments"]
            start = text.encode().index(expected.encode())
            self.assertEqual(
                fragment["span"],
                {"start": start, "end": start + len(expected.encode())},
            )

    def test_billing(self) -> None:
        self.check("billing/a.md", "Close the ticket.", TERM, "ticket")
        self.check("billing/a.md", "Ticket.", TERM, "Ticket")
        self.check("billing/a.md", "Close the invoice.", TERM)
        self.check("billing/a.md", "Retain the ticketing log.", TERM)
        self.check("billing/a.md", "Keep `ticket`.", TERM)
        self.check("support/a.md", "Close the ticket.", TERM, selected=False)

    def test_bins(self) -> None:
        self.check("warehouse/a.md", "Café BIN-123-7.", BIN, "BIN-123-7")
        self.check("warehouse/a.md", "Café BIN-123-6.", BIN)
        self.check("warehouse/a.md", "BIN-901-0 and BIN-000-0.", BIN)
        self.check("warehouse/a.md", "XBIN-123-7 or BIN-123-70.", BIN)
        self.check("support/a.md", "BIN-123-7.", BIN, selected=False)


if __name__ == "__main__":
    unittest.main()
