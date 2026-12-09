import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { Document } from '../src/index.ts';
import { NativeSnapshot } from '../src/prose.ts';

const cases = JSON.parse(
  readFileSync(
    new URL('../../tests/fixtures/source-locations.json', import.meta.url),
    'utf8',
  ),
) as {
  valid: {
    name: string;
    source: string;
    start: number;
    end: number;
    line: number;
    column: number;
    context: string;
    prefix: string;
    source_text: string;
  }[];
  invalid: { source: string; start: number; end: number }[];
};

test('shared source locations retain exact spelling across repeated calls', () => {
  for (const { name, source, source_text, ...expected } of cases.valid) {
    const document = new Document(source);
    for (let repeat = 0; repeat < 3; repeat++) {
      assert.deepEqual(
        document.location(expected.start, expected.end),
        {
          ...expected,
          sourceText: source_text,
        },
        name,
      );
      assert.equal(
        document.sourceText(expected.start, expected.end),
        source_text,
      );
    }
  }
});

test('invalid ranges and numeric conversions fail without truncation', () => {
  const invalid = [
    ...cases.invalid,
    ...[-1, 0.5, NaN, Infinity, 2 ** 32, Number.MAX_SAFE_INTEGER + 1].flatMap(
      (offset) => [
        { source: 'abc', start: offset, end: offset },
        { source: 'abc', start: 0, end: offset },
      ],
    ),
  ];
  for (const { source, start, end } of invalid) {
    const document = new Document(source);
    assert.throws(() => document.location(start, end), RangeError);
    assert.throws(() => document.sourceText(start, end), RangeError);
    const native = new NativeSnapshot(source);
    assert.throws(() => native.location(start, end));
    assert.throws(() => native.sourceText(start, end));
  }
});
