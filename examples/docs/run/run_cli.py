"""Run the CLI with the project's configuration and read its JSON result."""

import json
import subprocess
import sys

result = subprocess.run(
    ["omnicaliber", "check", "--output-format", "json", "notes.md"],
    capture_output=True,
    text=True,
    check=False,
)
if result.returncode == 2:
    sys.exit(f"The check failed:\n{result.stderr}")

report = json.loads(result.stdout)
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
