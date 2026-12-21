import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  Document,
  NoEmDash,
  type Rule,
  type RunResult,
  run,
} from '../src/index.ts';

const spans = (result: RunResult) =>
  result.report.artifacts[0].findings.map((finding) =>
    finding.fragments.map(({ span }) => [span.start, span.end]),
  );

// Locate each finding's primary fragment in the run report.
const findings = (source: string) => {
  const document = new Document(source);
  const result = run(
    document,
    { 'omnicaliber/no-em-dash': new NoEmDash() },
    { path: 'input.md' },
  );
  return spans(result).map(([[start, end]]) => document.location(start, end));
};

test('native tree and immutable source snapshot', () => {
  const document = new Document('# Hello **world**\n');
  assert.equal(document.nodes[0].kind, 'document');
  assert.equal(document.nodes[1].kind, 'heading');
  assert.equal(
    document.nodes.find((node) => node.kind === 'strong')?.parent,
    1,
  );
  assert.ok(Object.isFrozen(document));
  assert.ok(document.nodes.every((node) => Object.isFrozen(node)));
});

test('UTF-8 byte locations differ from UTF-16 indexes', () => {
  const source = '# Title\r\n\r\n😀 Café **word**—aside.\r\n';
  const [loc] = findings(source);
  assert.equal(loc.line, 3);
  assert.equal(loc.column, 20);
  assert.equal(loc.context, '😀 Café **word**—aside.');
  assert.equal(loc.prefix, '😀 Café **word**');
  assert.equal(
    Buffer.from(source).subarray(loc.start, loc.end).toString(),
    '—',
  );
});

test('number ranges and non-ranges', () => {
  assert.deepEqual(
    findings('10—20; 10 — 20; 1.5—2.5; 2020&mdash;2026; ١—٢'),
    [],
  );
  assert.equal(findings('word—2; 2—word; 2—\n3').length, 3);
});

test('range whitespace must be horizontal', () => {
  const unicodeSpaces = '\u{A0}\u{2003}\u{202F}\u{3000}';
  for (const space of ['\t', ' ', ...unicodeSpaces]) {
    assert.deepEqual(findings(`1${space}—${space}2`), []);
  }
  const separators = '\v\f\u{85}\u{2028}\u{2029}\u{1C}';
  for (const space of separators) {
    assert.equal(findings(`1${space}—2`).length, 1);
    assert.equal(findings(`1—${space}2`).length, 1);
  }
});

test('entities preserve spelling and escaped entities are not em dashes', () => {
  const result = findings(
    'Café &amp; tea &mdash; prose &#8212; more &#x2014; done.',
  );
  assert.deepEqual(
    result.map((loc) => loc.sourceText),
    ['&mdash;', '&#8212;', '&#x2014;'],
  );
  assert.deepEqual(findings(String.raw`Escaped \&mdash; and &amp;mdash;`), []);
  assert.deepEqual(
    // Bun 1.3.14 changes this Unicode fixture when expressed with String.raw.
    // eslint-disable-next-line unicorn/prefer-string-raw
    findings('Escaped \\&mdash; then —').map((loc) => loc.sourceText),
    ['—'],
  );
});

test('skip code, HTML and link destinations; check visible prose', () => {
  const source =
    '`a—b`\n\n```text\na—b\n```\n\n    a—b\n\n<pre>a—b</pre>\n\n[plain](https://example.com/a—b)\n\n[ref]: https://example.com/a—b\n';
  assert.deepEqual(findings(source), []);
  assert.equal(findings('[a—b](url)\n\n> c—d\n\n- e—f').length, 3);
});

test('multiple findings and line endings', () => {
  for (const ending of ['\n', '\r\n', '\r']) {
    const result = findings(`intro${ending}one—two—three`);
    assert.deepEqual(
      result.map((loc) => [loc.line, loc.column]),
      [
        [2, 4],
        [2, 10],
      ],
    );
  }
  assert.deepEqual(findings(''), []);
});

test('invalid spans and EOF', () => {
  const document = new Document('é\r\n');
  for (const [start, end] of [
    [-1, 0],
    [2, 1],
    [0, 99],
    [1, 1],
    [0, 1],
    [0.5, 2],
    [NaN, 2],
  ]) {
    assert.throws(() => document.location(start, end), RangeError);
  }
  const loc = document.location(4, 4);
  assert.deepEqual([loc.line, loc.column, loc.context], [2, 1, '']);
  const loneSurrogate = '\u{D800}';
  assert.throws(() => new Document(loneSurrogate), /surrogates/);
});

test('custom TypeScript rule', () => {
  const rule: Rule = {
    *check(document) {
      for (const node of document.nodes) {
        if (node.kind === 'text' && node.text === 'hello') {
          yield {
            ruleId: 'project/ban-hello',
            message: 'Say hi',
            location: document.location(node.start, node.end),
          };
        }
      }
    },
  };
  const result = run(
    new Document('**hello**'),
    { 'project/ban-hello': rule },
    { path: 'input.md' },
  );
  assert.equal(result.report.gate, 'findings');
  const [finding] = result.report.artifacts[0].findings;
  assert.equal(finding.rule_id, 'project/ban-hello');
  assert.deepEqual(finding.producer, { runner: 'sdk' });
  assert.deepEqual(spans(result), [[[2, 7]]]);
});
