// Check text in-process with a built-in rule and a project rule.
import { Document, NoEmDash, run } from 'omnicaliber-javascript';

// Locations use UTF-8 byte offsets, not JavaScript string indexes.
const bytes = (text) => new TextEncoder().encode(text).length;

const noTodo = {
  *check(document) {
    const source = document.source;
    let start = source.indexOf('TODO');
    while (start >= 0) {
      const byteStart = bytes(source.slice(0, start));
      yield {
        ruleId: 'project/no-todo',
        message: 'Resolve the TODO.',
        location: document.location(byteStart, byteStart + bytes('TODO')),
      };
      start = source.indexOf('TODO', start + 1);
    }
  },
};

const document = new Document('Café — TODO: add the release date.\n');
const rules = {
  'omnicaliber/no-em-dash': new NoEmDash(),
  'project/no-todo': noTodo,
};
const { report } = run(document, rules, { path: 'notes.md' });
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
