import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  Document,
  EmDashFrequency,
  emDashLocations,
  lint,
} from '../src/index.ts';

const cases = JSON.parse(
  readFileSync(
    new URL('../../examples/frequency-cases.json', import.meta.url),
    'utf8',
  ),
);
for (const c of cases) {
  test(`frequency: ${c.name}`, () => {
    const document = new Document(c.source);
    const findings = lint(document, [new EmDashFrequency(0)]);
    assert.equal(findings.length, 1);
    const stats = findings[0].frequency;
    assert.ok(stats);
    assert.deepEqual([stats.words, stats.count], [c.words, c.count]);
    assert.deepEqual(stats.locations, [...emDashLocations(document)]);
    assert.deepEqual(findings[0].location, stats.locations[0]);
    assert.equal(stats.per1000Words, (stats.count * 1000) / stats.words);
    for (const loc of stats.locations) {
      assert.equal(document.sourceText(loc.start, loc.end), loc.sourceText);
    }
  });
}

test('frequency boundaries, short texts, empty scopes, document average', () => {
  const document = new Document(`one—two ${'word '.repeat(198)}`);
  for (const limit of [5, 6]) {
    assert.deepEqual(lint(document, [new EmDashFrequency(limit)]), []);
  }
  assert.equal(lint(document, [new EmDashFrequency(4.99)]).length, 1);
  for (const source of ['', '—', '```\na—b\n```', 'no dashes']) {
    assert.deepEqual(lint(new Document(source), [new EmDashFrequency(0)]), []);
  }
  assert.equal(
    lint(new Document('one—two'), [new EmDashFrequency(5)]).length,
    1,
  );
  const longDocument = new Document(`one—two—three\n\n${'word '.repeat(997)}`);
  assert.deepEqual(lint(longDocument, [new EmDashFrequency(2)]), []);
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
    lint(new NoDiagnostics('one—two'), [new EmDashFrequency(500)]),
    [],
  );
});

test('CLI frequency reports all locations and validates limits', () => {
  const directory = mkdtempSync(path.join(tmpdir(), 'lint-frequency-'));
  try {
    const inputPath = path.join(directory, 'input.md');
    writeFileSync(inputPath, 'café&mdash;tea—fin');
    const cli = fileURLToPath(new URL('../src/cli.ts', import.meta.url));
    const run = (limit: string) =>
      spawnSync(
        process.execPath,
        [cli, inputPath, '--max-em-dashes-per-1000-words', limit],
        { encoding: 'utf8' },
      );
    const result = run('5');
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stdout, /Found 2 em dashes in 3 words/);
    assert.equal(result.stdout.match(/UTF-8 bytes/g)?.length, 2);
    assert.equal(
      result.stdout.match(/omnicaliber\/em-dash-frequency:/g)?.length,
      1,
    );
    assert.equal(run('1000').status, 0);
    for (const limit of ['-1', 'NaN', 'Infinity', 'bad', '']) {
      assert.equal(run(limit).status, 2);
    }
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
