// Runs the in-process SDK example from the documentation in a separate
// project. The CLI examples run in omnicaliber-cli/tests/docs_examples.rs.
// scripts/check-doc-examples.py keeps the documentation's code blocks equal to
// the example and output files.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));

test('SDK example writes the documented output', () => {
  const project = mkdtempSync(path.join(tmpdir(), 'omnicaliber-docs-'));
  try {
    cpSync(
      path.join(root, 'examples/docs/run/sdk.mjs'),
      path.join(project, 'sdk.mjs'),
    );
    // `npm install <clone>/javascript` links the package the same way.
    mkdirSync(path.join(project, 'node_modules'));
    symlinkSync(
      path.join(root, 'javascript'),
      path.join(project, 'node_modules/omnicaliber-javascript'),
    );
    const output = execFileSync(process.execPath, ['sdk.mjs'], {
      cwd: project,
      encoding: 'utf8',
    });
    const expected = readFileSync(
      path.join(root, 'examples/docs/run/sdk-output.txt'),
      'utf8',
    );
    assert.equal(output, expected);
  } finally {
    rmSync(project, { recursive: true, force: true });
  }
});
