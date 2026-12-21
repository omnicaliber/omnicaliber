import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Document, FrequencyPolicy } from '../src/index.ts';

test('custom regex detector uses shared metrics and source fragments', () => {
  const document = new Document(
    '😀 ve**ry** &amp; very `very`\n\n<pre>very</pre>',
  );
  const view = document.prose();
  assert.equal(view, document.prose());
  const matches = Array.from(view.text.matchAll(/very/gu), (match) =>
    view.occurrence(match.index, match.index + match[0].length),
  );
  assert.deepEqual(matches, view.find('very'));
  assert.deepEqual(
    matches[0].spans.map((span) => document.sourceText(...span)),
    ['ve', 'ry'],
  );
  const result = view.frequency(
    [...matches, ...matches],
    new FrequencyPolicy(50, 100),
  );
  assert.deepEqual(
    [result.count, result.words, result.rate, result.exceeded],
    [2, 2, 100, true],
  );
  assert.equal(
    view.frequency(matches, new FrequencyPolicy(100, 100)).exceeded,
    false,
  );
  assert.equal(document.sourceText(...view.find('&')[0].spans[0]), '&amp;');
  assert.ok(Object.isFrozen(result));
  assert.ok(Object.isFrozen(result.occurrences[0].spans[0]));
});

test('UTF-16 mapping and invalid inputs', () => {
  const document = new Document('😀 na&#239;ve');
  const view = document.prose();
  assert.equal(
    document.sourceText(...view.occurrence(3, 8).spans[0]),
    'na&#239;ve',
  );
  for (const [start, end] of [
    [-1, 1],
    [0, 0],
    [0, 99],
    [3, 2],
    [1, 2],
    [0.1, 2],
    [NaN, 2],
    [0, 2 ** 32],
  ]) {
    assert.throws(() => view.occurrence(start, end), RangeError);
  }
  assert.throws(() => view.find(''), RangeError);
  const loneSurrogate = '\u{D800}';
  assert.throws(() => view.find(loneSurrogate), RangeError);
  assert.throws(
    () =>
      view.frequency(
        new Document('naïve').prose().find('naïve'),
        new FrequencyPolicy(1),
      ),
    RangeError,
  );
  for (const [maximum, per] of [
    [0, 0],
    [-1, 100],
    [0, Infinity],
    [NaN, 100],
  ]) {
    assert.throws(() => new FrequencyPolicy(maximum, per), RangeError);
  }
});

test('zero words and no matches', () => {
  const view = new Document('!!!').prose();
  const result = view.frequency(view.find('!'), new FrequencyPolicy(0));
  assert.deepEqual(
    [result.count, result.words, result.rate, result.exceeded],
    [3, 0, 0, false],
  );
  assert.equal(view.frequency([], new FrequencyPolicy(0)).exceeded, false);
});
