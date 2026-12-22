import assert from 'node:assert/strict';
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { checkFile } from '../src/index.ts';

const config = {
  rules: {
    'omnicaliber/pdf-title-required': {},
    'omnicaliber/no-em-dash': { severity: 'error' },
    'omnicaliber/unused-suppression': { enabled: false },
  },
  extractors: { 'pdf-text': null },
};

test('checkFile applies the configuration to text bytes', () => {
  const data = new TextEncoder().encode('An aside—here.');
  const result = checkFile(data, {
    config: { rules: { 'omnicaliber/no-em-dash': { severity: 'error' } } },
    configDir: '.',
    path: 'notes.md',
  });
  const [artifact] = result.report.artifacts;
  assert.equal(artifact.path, 'notes.md');
  assert.deepEqual(
    artifact.findings.map((finding) => [finding.rule_id, finding.severity]),
    [['omnicaliber/no-em-dash', 'error']],
  );
  assert.equal(result.report.gate, 'findings');
});

test('checkFile skips default rules that cannot check the file', () => {
  const schema = { options: { schema: { required: ['name'] } } };
  const { report } = checkFile(new TextEncoder().encode('{}'), {
    config: { rules: { 'omnicaliber/json-schema': schema } },
    configDir: '.',
    path: 'a.json',
  });
  const [artifact] = report.artifacts;
  const skipped = artifact.skipped?.map((skip) => skip.rule);
  assert.ok(skipped?.includes('omnicaliber/front-matter-truncated-value'));
  assert.equal(artifact.findings.length, 1);
  assert.equal(report.completion, 'complete');
});

test('checkFile keeps the PDF structure route when text extraction is off', () => {
  const data = readFileSync(
    new URL('../../examples/pdf/release-draft.pdf', import.meta.url),
  );
  const result = checkFile(data, { config, configDir: '.', path: 'a.pdf' });
  const routes = Object.fromEntries(
    result.report.artifacts.map((artifact) => [artifact.selected[0], artifact]),
  );
  assert.deepEqual(routes['omnicaliber/pdf-title-required'].completed, [
    'omnicaliber/pdf-title-required',
  ]);
  assert.deepEqual(
    routes['omnicaliber/no-em-dash'].failures.map((failure) => failure.message),
    [
      'pdf -[pdf-text]-> text: mapped-prose unavailable: no extractor is configured for pdf-text',
    ],
  );
  assert.equal(result.report.gate, 'error');
});

test('checkFile keeps the report when a baseline cannot apply', () => {
  const data = readFileSync(
    new URL('../../examples/pdf/release-draft.pdf', import.meta.url),
  );
  const result = checkFile(data, {
    config,
    configDir: '.',
    path: 'a.pdf',
    baseline: 'not a baseline',
  });
  assert.equal(result.report.artifacts.length, 2);
  assert.ok(
    result.report.artifacts.some((artifact) =>
      artifact.failures.some((failure) => failure.extension === 'baseline'),
    ),
  );
  assert.equal(result.report.gate, 'error');
});

test('checkFile runs a configured command only when the caller allows it', {
  skip: process.platform === 'win32',
}, () => {
  const directory = mkdtempSync(path.join(tmpdir(), 'omnicaliber-commands-'));
  try {
    const marker = path.join(directory, 'ran');
    writeFileSync(
      path.join(directory, 'ocr.sh'),
      `#!/bin/sh\n: >'${marker}'\nexit 1\n`,
      { mode: 0o700 },
    );
    const options = {
      config: {
        rules: { 'omnicaliber/no-em-dash': {} },
        extractors: {
          'image-ocr': { backend: 'command', command: './ocr.sh' },
        },
      },
      configDir: directory,
      path: 'scan.png',
    };
    // A 1x1 PNG.
    const data = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
      'base64',
    );
    const blocked = checkFile(data, options);
    assert.equal(existsSync(marker), false);
    assert.equal(blocked.report.gate, 'error');
    assert.match(JSON.stringify(blocked.report), /allowConfigCommands: true/);
    checkFile(data, { ...options, allowConfigCommands: true });
    assert.equal(existsSync(marker), true);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
