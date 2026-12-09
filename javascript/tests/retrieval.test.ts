import assert from 'node:assert/strict';
import { test } from 'node:test';
import { searchCorpus, selectCorpus } from '../src/index.ts';

test('Rust corpus exclusions preserve original UTF-8 coordinates', () => {
  const text = '# Current\nCafé exports.\n## Draft\nUnlimited access.\n';
  const sources = JSON.stringify([
    {
      path: 'approved.md',
      text,
      markdown: true,
      authority: 'approved',
      scope: 'current',
    },
  ]);
  const result = JSON.parse(searchCorpus(sources, 'café', 1));
  assert.deepEqual(result.search.documents, [0]);
  const passage = result.corpus.documents[0].passages[0];
  assert.equal(
    Buffer.from(text).subarray(passage.span.start, passage.span.end).toString(),
    passage.text,
  );
  assert.equal(
    JSON.parse(searchCorpus(sources, 'Unlimited', 1)).search.total_matches,
    0,
  );
  assert.deepEqual(
    JSON.parse(selectCorpus(sources, [0])).evidence[0].passages[0],
    passage,
  );
  assert.throws(() => selectCorpus(sources, [100]));
  assert.throws(() => searchCorpus('[]', 'exports', 1));
});
