import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { Document, EmDashFrequency, lint, NoEmDash } from '../src/index.ts';

const cases = JSON.parse(
  readFileSync(
    new URL('../../tests/fixtures/em-dash-rules.json', import.meta.url),
    'utf8',
  ),
);
for (const c of cases) {
  test(`shared em-dash findings: ${c.name}`, () => {
    const document = new Document(c.source);
    const actual = lint(document, [
      new NoEmDash(),
      new EmDashFrequency(c.maximum),
    ]).map((finding) => {
      const stats = finding.frequency;
      return {
        rule_id: finding.ruleId,
        message: finding.message,
        span: [finding.location.start, finding.location.end],
        frequency: stats
          ? {
              count: stats.count,
              words: stats.words,
              rate: stats.per1000Words,
              maximum: stats.maxPer1000Words,
              spans: stats.locations.map((loc) => [loc.start, loc.end]),
            }
          : null,
      };
    });
    assert.deepEqual(actual, c.findings);
  });
}
