import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { LocatedText } from '../src/worker.ts';

test('byteSpan recovers regex matches from the original UTF-8 bytes', () => {
  for (const source of ['', 'skill', 'Résumé skill', '😀 café']) {
    const located = new LocatedText(source);
    const encoded = Buffer.from(source);
    for (const match of source.matchAll(/skill|😀|café|(?= )|$/gu)) {
      const { start, end } = located.byteSpan(
        match.index,
        match.index + match[0].length,
      );
      assert.equal(start, Buffer.byteLength(source.slice(0, match.index)));
      assert.equal(encoded.subarray(start, end).toString(), match[0]);
      assert.equal(end, start + Buffer.byteLength(match[0]));
    }
  }
});

test('regex ranges after accented, combining, and non-BMP text', () => {
  const combiningAcute = '\u{301}';
  const text = `é e${combiningAcute} 😀 café café`;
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
  assert.throws(() => located.byteSpan(1, 1), RangeError);
  assert.throws(() => located.byteSpan(4, 4), RangeError);
  assert.throws(() => new LocatedText('').span(0, 0), RangeError);
  const high = '\u{D800}';
  const low = '\u{DFFF}';
  for (const text of [high, low, `a${high}b`]) {
    assert.throws(() => new LocatedText(text), RangeError);
  }
});

const at = (start: number, end: number) => ({
  location: { kind: 'prose', span: { start, end } },
  message: 'Avoid this phrase',
});

test('bare node phrase worker finds nonoverlapping matches and rejects empty phrases', () => {
  const request = {
    protocol: 2,
    request: 1,
    operation: 'check',
    root: '/project',
    prose: { text: 'é 😀 aaaa', words: 3 },
    checks: [
      { export: 'avoid', options: { phrase: 'aa' } },
      { export: 'avoid', options: { phrase: '' } },
    ],
  };
  const command = new URL('../../examples/plugins/rule.mjs', import.meta.url);
  const result = spawnSync(process.execPath, [command.pathname], {
    input: `${JSON.stringify(request)}\n`,
    encoding: 'utf8',
    timeout: 5000,
  });
  assert.equal(result.status, 0, result.stderr);
  const [found, empty] = result.stdout
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  assert.deepEqual(found.result.findings, [at(8, 10), at(10, 12)]);
  assert.match(empty.error, /phrase must not be empty/u);
});
