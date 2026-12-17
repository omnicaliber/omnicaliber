// Run the CLI with the project's configuration and read its JSON result.
import { spawnSync } from 'node:child_process';

const cliArguments = ['check', '--output-format', 'json', 'notes.md'];
const result = spawnSync('omnicaliber', cliArguments, { encoding: 'utf8' });
if (result.error || result.status === 2) {
  throw new Error(`The check failed:\n${result.error ?? result.stderr}`);
}

const report = JSON.parse(result.stdout);
if (report.completion !== 'complete') {
  throw new Error('The check did not complete.');
}
for (const artifact of report.artifacts) {
  for (const finding of artifact.findings) {
    const [fragment] = finding.fragments;
    console.log(
      `${artifact.path}:${fragment.line}:${fragment.column}`,
      finding.rule_id,
      finding.message,
    );
  }
}
