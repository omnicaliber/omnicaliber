import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  type BuiltinRule,
  Document,
  EmDashFrequency,
  NoEmDash,
  type RunFragment,
  run,
} from '../src/index.ts';

const findings = (document: Document, rule: BuiltinRule) => {
  const id =
    rule instanceof EmDashFrequency
      ? 'omnicaliber/em-dash-frequency'
      : 'omnicaliber/no-em-dash';
  const [artifact] = run(document, { [id]: rule }, { path: 'input.md' }).report
    .artifacts;
  assert.deepEqual(artifact.failures, []);
  return artifact.findings;
};

const spans = (finding: { fragments: readonly RunFragment[] }) =>
  finding.fragments.map(({ span }) => [span.start, span.end]);

const cases = JSON.parse(
  readFileSync(
    new URL('../../examples/frequency-cases.json', import.meta.url),
    'utf8',
  ),
);
for (const c of cases) {
  test(`frequency: ${c.name}`, () => {
    const document = new Document(c.source);
    const [finding, ...extra] = findings(document, new EmDashFrequency(0));
    assert.deepEqual(extra, []);
    const stats = finding.frequency;
    assert.ok(stats);
    assert.deepEqual([stats.words, stats.count], [c.words, c.count]);
    assert.deepEqual(
      spans(finding),
      findings(document, new NoEmDash()).flatMap((item) => spans(item)),
    );
    assert.equal(stats.rate, (stats.count * 1000) / stats.words);
    for (const { span, excerpt } of finding.fragments) {
      assert.equal(document.sourceText(span.start, span.end), excerpt);
    }
  });
}

test('frequency boundaries, short texts, empty scopes, document average', () => {
  const document = new Document(`one—two ${'word '.repeat(198)}`);
  for (const limit of [5, 6]) {
    assert.deepEqual(findings(document, new EmDashFrequency(limit)), []);
  }
  assert.equal(findings(document, new EmDashFrequency(4.99)).length, 1);
  for (const source of ['', '—', '```\na—b\n```', 'no dashes']) {
    assert.deepEqual(
      findings(new Document(source), new EmDashFrequency(0)),
      [],
    );
  }
  assert.equal(
    findings(new Document('one—two'), new EmDashFrequency(5)).length,
    1,
  );
  const longDocument = new Document(`one—two—three\n\n${'word '.repeat(997)}`);
  assert.deepEqual(findings(longDocument, new EmDashFrequency(2)), []);
});

test('frequency validates limits', () => {
  for (const limit of [-1, NaN, Infinity]) {
    assert.throws(() => new EmDashFrequency(limit), RangeError);
  }
});

test('passing frequency does not construct diagnostics', () => {
  class NoDiagnostics extends Document {
    override location(): never {
      throw new Error('unnecessary diagnostic');
    }
  }
  assert.deepEqual(
    findings(new NoDiagnostics('one—two'), new EmDashFrequency(500)),
    [],
  );
});
