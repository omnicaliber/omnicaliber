"""Run the in-process SDK example from the documentation in a separate project.

The CLI examples run in `omnicaliber-cli/tests/docs_examples.rs`, which has the
binary. `scripts/check-doc-examples.py` keeps the documentation's code blocks
equal to the example and output files.
"""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

EXAMPLES = Path(__file__).resolve().parents[2] / "examples/docs"


class DocsExampleTests(unittest.TestCase):
    def test_sdk_example_writes_the_documented_output(self):
        with tempfile.TemporaryDirectory() as project:
            shutil.copy(EXAMPLES / "run/sdk.py", project)
            result = subprocess.run(
                [sys.executable, "sdk.py"],
                cwd=project,
                capture_output=True,
                text=True,
                check=True,
                timeout=30,
            )
        expected = (EXAMPLES / "run/sdk-output.txt").read_text(encoding="utf-8")
        self.assertEqual(result.stdout, expected)


if __name__ == "__main__":
    unittest.main()
