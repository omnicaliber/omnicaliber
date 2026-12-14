import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import type { CheckRequest } from '../../schemas/worker-protocol/typescript/worker-protocol.ts';
import {
  Document,
  documentRule,
  inputRule,
  Worker,
  type WorkerResponse,
} from '../src/worker.ts';

const options = (value: Record<string, unknown>) => value;

const check = (name: string) => ({ export: name, options: {} });

function requestFor(
  names: [string, ...string[]],
  inputs: Partial<CheckRequest> = {},
): CheckRequest {
  return {
    protocol: 2,
    request: 7,
    operation: 'check',
    root: '/project',
    snapshot: { digest: 'digest', byte_length: 0 },
    checks: [check(names[0]), ...names.slice(1).map((name) => check(name))],
    ...inputs,
  };
}

async function respond(
  worker: Worker,
  request: CheckRequest,
): Promise<WorkerResponse[]> {
  return Array.fromAsync(worker.respond(request));
}

test('a document resolves its path against the root', () => {
  const document = new Document(
    requestFor(['rule'], { path: 'skills/a/SKILL.md' }),
  );
  assert.equal(document.name, 'SKILL.md');
  assert.equal(document.file, '/project/skills/a/SKILL.md');
  const outside = new Document(
    requestFor(['rule'], { path: '/other/notes.md' }),
  );
  assert.equal(outside.file, '/other/notes.md');
  const input = new Document(requestFor(['rule']));
  assert.equal(input.path, undefined);
  assert.equal(input.file, undefined);
});

test('findings use byte spans of the text that they name', () => {
  const document = new Document(
    requestFor(['rule'], {
      source: '**é** TODO',
      prose: { text: 'é TODO', words: 2 },
    }),
  );
  assert.deepEqual(document.proseFinding(2, 6, 'prose').wire, {
    location: { kind: 'prose', span: { start: 3, end: 7 } },
    message: 'prose',
  });
  assert.deepEqual(document.sourceFinding(6, 10, 'source').wire.location, {
    kind: 'source',
    span: { start: 7, end: 11 },
  });
  assert.deepEqual(
    document.fileFinding('insert', {
      safety: 'safe',
      edits: [{ start: 10, end: 10, replacement: '\n' }],
    }).wire,
    {
      location: { kind: 'file' },
      message: 'insert',
      fix: {
        safety: 'safe',
        edits: [{ span: { start: 11, end: 11 }, replacement: '\n' }],
      },
    },
  );
});

test('text that the manifest does not require is an error', () => {
  const document = new Document(requestFor(['rule'], { source: '' }));
  assert.throws(() => document.prose, /must list "prose"/u);
  assert.throws(() => document.sourceFinding(0, 0, 'empty'), RangeError);
});

test('one failure keeps the findings of the other rules', async () => {
  const worker = new Worker('test', '1', {
    broken: documentRule({
      options,
      check() {
        throw new Error('broken rule');
      },
    }),
    name: documentRule({
      options,
      check: (document) => [document.fileFinding(document.path ?? '')],
    }),
    silent: documentRule({
      options,
      check() {
        // Finds nothing.
      },
    }),
    facts: inputRule({ options, check: () => [] }),
  });
  const request = requestFor(['broken', 'name', 'silent', 'facts', 'absent'], {
    path: 'a.md',
  });
  const responses = await respond(worker, request);
  assert.deepEqual(
    responses.map((response) => response.export),
    request.checks.map((value) => value.export),
  );
  assert.ok(responses.every((response) => response.request === 7));
  assert.equal(responses[0].error, 'broken rule');
  assert.deepEqual(responses[1].result, {
    findings: [{ location: { kind: 'file' }, message: 'a.md' }],
  });
  assert.deepEqual(responses[2].result, { findings: [] });
  assert.match(String(responses[3].error), /only document rules/u);
  assert.match(String(responses[4].error), /unknown rule export/u);
});

test('one process answers until its input ends, whatever a rule prints', () => {
  const script = `
    import { documentRule, Worker } from ${JSON.stringify(new URL('../src/worker.ts', import.meta.url).href)};
    const check = (document) => {
      console.log('printed');
      return [document.fileFinding(process.pid + ' ' + document.path)];
    };
    const rule = documentRule({ options: (value) => value, check });
    await new Worker('test', '1', { rule }).serve();
  `;
  const result = spawnSync(
    process.execPath,
    ['--input-type=module', '--eval', script],
    {
      input: ['a.md', 'b.md', 'c.md']
        .map((path) => `${JSON.stringify(requestFor(['rule'], { path }))}\n`)
        .join(''),
      encoding: 'utf8',
      timeout: 30_000,
    },
  );
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line).result.findings[0].message.split(' '));
  assert.deepEqual(
    messages.map(([, path]) => path),
    ['a.md', 'b.md', 'c.md'],
  );
  assert.equal(new Set(messages.map(([pid]) => pid)).size, 1);
  assert.match(result.stderr, /printed/u);
});
