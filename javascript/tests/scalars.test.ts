import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { compareDates, compareDecimal } from '../src/index.ts';

const cases = JSON.parse(
  readFileSync(
    new URL('../../tests/fixtures/scalar-comparisons.json', import.meta.url),
    'utf8',
  ),
) as {
  valid: {
    kind: 'decimal' | 'date';
    left: string;
    right: string;
    ordering: number;
  }[];
  invalid: { kind: 'decimal' | 'date'; value: string }[];
};
const compare = { decimal: compareDecimal, date: compareDates };

test('shared scalar ordering preserves decimal precision and calendar dates', () => {
  for (const item of cases.valid) {
    assert.equal(compare[item.kind](item.left, item.right), item.ordering);
  }
});

test('invalid operands and oversized decimals fail in the shared Rust parser', () => {
  for (const item of cases.invalid) {
    const valid = item.kind === 'decimal' ? '1' : '2027-01-15';
    assert.throws(() => compare[item.kind](item.value, valid));
    assert.throws(() => compare[item.kind](valid, item.value));
  }
  assert.throws(() => compareDecimal('1'.repeat(4097), '1'));
});
