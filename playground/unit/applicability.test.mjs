import assert from 'node:assert/strict';
import test from 'node:test';
import {applicability} from '../src/checks.ts';

const files = {
  'a.md': 'text', 'a.markdown': 'text', 'a.mdx': 'text', 'a.txt': 'text', 'a.toml': 'text', 'a.rs': 'text',
  'a.json': 'records', 'a.csv': 'records', 'a.pdf': 'documents', 'a.png': 'images', 'a.wav': 'audio', pair: 'relationships',
};
const applies = analysis => Object.entries(files)
  .filter(([name, kind]) => !applicability({id: 'omnicaliber/example', analysis, availability: {available: true}}, {name, kind}))
  .map(([name]) => name);

test('document analyses apply only to Markdown and MDX', () => {
  for (const analysis of ['headings', 'email-addresses', 'markdown-metadata']) {
    assert.deepEqual(applies(analysis), ['a.md', 'a.markdown', 'a.mdx'], analysis);
  }
});

test('source text applies to every text file, but not to extracted text', () => {
  assert.deepEqual(applies('source-text'), ['a.md', 'a.markdown', 'a.mdx', 'a.txt', 'a.toml', 'a.rs', 'a.json', 'a.csv']);
});
