import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { Document, EmDashFrequency, NoEmDash, run } from '../src/index.ts';

const cases = JSON.parse(
  readFileSync(
    new URL('../../tests/fixtures/em-dash-rules.json', import.meta.url),
    'utf8',
  ),
);
for (const c of cases) {
  test(`shared em-dash findings: ${c.name}`, () => {
    const result = run(
      new Document(c.source),
      {
        'omnicaliber/no-em-dash': new NoEmDash(),
        'omnicaliber/em-dash-frequency': new EmDashFrequency(c.maximum),
      },
      { path: 'input.md' },
    );
    const [artifact] = result.report.artifacts;
    assert.deepEqual(artifact.failures, []);
    const actual = artifact.findings
      .map((finding) => {
        const stats = finding.frequency;
        const spans = finding.fragments.map(({ span }) => [
          span.start,
          span.end,
        ]);
        return {
          rule_id: finding.rule_id,
          message: finding.message,
          span: spans[0],
          frequency: stats
            ? {
                count: stats.count,
                words: stats.words,
                rate: stats.rate,
                maximum: stats.maximum,
                spans,
              }
            : null,
        };
      })
      .toSorted(
        (a, b) => a.span[0] - b.span[0] || a.rule_id.localeCompare(b.rule_id),
      );
    assert.deepEqual(actual, c.findings);
  });
}
