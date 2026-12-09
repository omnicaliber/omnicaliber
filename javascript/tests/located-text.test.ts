import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { LocatedText } from '../src/located-text.ts';

test('regex ranges after accented, combining, and non-BMP text', () => {
  const text = 'é e\u{301} 😀 café café';
  const located = new LocatedText(text);
  assert.deepEqual(
    Array.from(text.matchAll(/café/gu), (match) =>
      located.span(match.index, match.index + match[0].length),
    ),
    [
      { start: 12, end: 17 },
      { start: 18, end: 23 },
    ],
  );
  assert.deepEqual(located.span(2, 4), { start: 3, end: 6 });
  assert.deepEqual(located.span(5, 7), { start: 7, end: 11 });
});

test('rejects invalid ranges, split pairs, and malformed text', () => {
  const located = new LocatedText('😀é');
  for (const [start, end] of [
    [-1, 1],
    [2, 0],
    [0, 0],
    [0, 4],
    [0, 1.5],
    [NaN, 2],
    [0, Infinity],
    [0, 1],
    [1, 2],
  ]) {
    assert.throws(() => located.span(start, end), RangeError);
  }
  assert.throws(() => new LocatedText('').span(0, 0), RangeError);
  for (const text of ['\u{D800}', '\u{DFFF}', 'a\u{D800}b']) {
    assert.throws(() => new LocatedText(text), RangeError);
  }
});

test('bare node phrase worker finds nonoverlapping matches and rejects empty phrases', () => {
  const request = {
    protocol: 1,
    operation: 'check',
    prose: { text: 'é 😀 aaaa' },
    options: { phrase: 'aa' },
  };
  const command = new URL('../../examples/plugins/rule.mjs', import.meta.url);
  const run = () =>
    spawnSync(process.execPath, [command.pathname], {
      input: JSON.stringify(request),
      encoding: 'utf8',
      timeout: 5000,
    });
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout).result.findings, [
    { span: { start: 8, end: 10 }, message: 'Avoid this phrase' },
    { span: { start: 10, end: 12 }, message: 'Avoid this phrase' },
  ]);
  request.options.phrase = '';
  const empty = run();
  assert.notEqual(empty.status, 0);
  assert.match(empty.stderr, /phrase must not be empty/u);
});
