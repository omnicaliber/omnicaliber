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

test('comment spans and syntax context use UTF-16 indexes', () => {
  const source = '😀 /** x */ y';
  const document = new Document(
    requestFor(['rule'], {
      source,
      comment_spans: {
        supported: true,
        errors: ['parse error'],
        spans: [
          {
            span: { start: 5, end: 13 },
            documentation: true,
            context: { start: 14, end: 15 },
            context_complete: false,
          },
        ],
      },
    }),
  );
  assert.deepEqual(document.commentSpans, [
    {
      start: 3,
      end: 11,
      documentation: true,
      context: [12, 13],
      contextComplete: false,
    },
  ]);
  assert.deepEqual(document.commentErrors, ['parse error']);
  for (const supported of [false, true]) {
    const empty = new Document(
      requestFor(['rule'], {
        source: '',
        comment_spans: { supported, errors: [], spans: [] },
      }),
    );
    assert.deepEqual(empty.commentSpans, supported ? [] : undefined);
  }
  assert.throws(
    () => new Document({ root: '/' }).commentSpans,
    /comment_spans/u,
  );
});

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
  assert.deepEqual(
    document.proseFinding(2, 6, 'prose').withCode('style').wire,
    {
      code: 'style',
      location: { kind: 'prose', span: { start: 3, end: 7 } },
      message: 'prose',
    },
  );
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

test('front matter keeps source order and is a copy', () => {
  // The host sorts the keys of `fields`, and the locations give the order.
  const document = new Document(
    requestFor(['rule'], {
      front_matter: {
        fields: { a: { b: [1], 'y/': null }, z: 'last' },
        locations: ['/z', '/a', '/a/y~1', '/a/b', '/a/b/0'].map((pointer) => ({
          pointer,
        })),
      },
    }),
  );
  const fields = document.frontMatter as { a: { b: number[] }; z: string };
  assert.deepEqual(fields, { a: { b: [1], 'y/': null }, z: 'last' });
  assert.deepEqual(Object.keys(fields), ['z', 'a']);
  assert.deepEqual(Object.keys(fields.a), ['y/', 'b']);
  fields.a.b.push(2);
  assert.deepEqual(document.frontMatter?.a, { b: [1], 'y/': null });
});

test('missing front matter differs from empty', () => {
  for (const [fields, expected] of [
    [null, undefined],
    [{}, {}],
  ] as const) {
    const front_matter = { fields, locations: [] };
    const document = new Document(requestFor(['rule'], { front_matter }));
    assert.deepEqual(document.frontMatter, expected);
  }
  assert.throws(
    () => new Document(requestFor(['rule'])).frontMatter,
    /must list "front_matter"/u,
  );
});

test('a field finding covers the value or the nearest key', () => {
  // The source is `tags: [[a]]` after the opening line.
  const key = { start: 4, end: 8 };
  const value = { start: 12, end: 13 };
  const document = new Document(
    requestFor(['rule'], {
      front_matter: {
        fields: { tags: [['a']] },
        locations: [
          { pointer: '/tags', key },
          { pointer: '/tags/0' },
          { pointer: '/tags/0/0', value },
        ],
      },
    }),
  );
  for (const [pointer, span] of [
    ['/tags', key],
    ['/tags/0', key],
    ['/tags/0/0', value],
  ] as const) {
    assert.deepEqual(document.fieldFinding(pointer, 'message').wire.location, {
      kind: 'source',
      span,
    });
  }
  for (const pointer of ['', '/name', '/tags/1']) {
    assert.throws(() => document.fieldFinding(pointer, 'message'), /no field/u);
  }
});

test('a fix can replace a front matter value', () => {
  const bom = '\u{FEFF}';
  const source = `${bom}---\né: '😀 b'\nn:\n---\n`;
  // The host counts bytes, and the range counts UTF-16 units.
  const document = new Document(
    requestFor(['rule'], {
      source,
      front_matter: {
        fields: { é: '😀 b', n: null },
        locations: [
          {
            pointer: '/é',
            key: { start: 7, end: 9 },
            value: { start: 11, end: 19 },
          },
          { pointer: '/n', key: { start: 20, end: 21 } },
        ],
      },
    }),
  );
  const [start, end] = document.fieldRange('/é') ?? [0, 0];
  assert.equal(source.slice(start, end), "'😀 b'");
  assert.equal(document.fieldRange('/n'), undefined);
  const { wire } = document.fieldFinding('/é', 'message', {
    safety: 'safe',
    edits: [{ start, end, replacement: 'c' }],
  });
  assert.deepEqual(wire.fix?.edits[0].span, { start: 11, end: 19 });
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

test('data preserves null and source order without sharing mutations', () => {
  const key = { start: 1, end: 4 };
  const value = { start: 5, end: 6 };
  const data = {
    value: { a: null, z: 1 },
    locations: [
      { pointer: '' },
      { pointer: '/z', key, value },
      { pointer: '/a' },
    ],
  };
  const document = new Document(requestFor(['rule'], { data }));
  const copy = document.data as Record<string, unknown>;
  assert.deepEqual(Object.keys(copy), ['z', 'a']);
  copy.z = false;
  assert.deepEqual(document.data, data.value);
  assert.deepEqual(document.keyFinding('/z', 'key').wire.location, {
    kind: 'source',
    span: key,
  });
  assert.deepEqual(document.fieldFinding('/z', 'value').wire.location, {
    kind: 'source',
    span: value,
  });
  assert.equal(
    new Document(
      requestFor(['rule'], {
        data: { value: null, locations: [{ pointer: '' }] },
      }),
    ).data,
    null,
  );
});

test('Markdown parents and UTF-16 indexes belong to this source', () => {
  const root = { kind: 'document', span: { start: 0, end: 7 } } as const;
  const text = { kind: 'text', parent: 0, span: { start: 4, end: 7 } } as const;
  const document = new Document(
    requestFor(['rule'], { source: '🐝bad', markdown_tree: [root, text] }),
  );
  const node = document.markdownTree[1];
  assert.ok(node);
  assert.equal(document.source.slice(node.start, node.end), 'bad');
  assert.equal(node.parent, 0);
  assert.equal(document.markdownTree, document.markdownTree);
  assert.throws(() => new Document(requestFor(['rule'])).markdownTree);
  for (const tree of [
    [],
    [text],
    [root, { ...text, parent: 1 }],
    [root, { ...text, span: { start: 1, end: 7 } }],
  ]) {
    assert.throws(
      () =>
        new Document(
          requestFor(['rule'], { source: '🐝bad', markdown_tree: tree }),
        ).markdownTree,
    );
  }
});

test('Markdown definitions use UTF-16 offsets', () => {
  const document = new Document(
    requestFor(['rule'], {
      source: '🐝[a]\n\n[a]: b',
      markdown_tree: [
        { kind: 'document', span: { start: 0, end: 15 } },
        {
          kind: 'link',
          parent: 0,
          span: { start: 4, end: 7 },
          link_kind: 'shortcut',
          destination: 'b',
          definition_span: { start: 9, end: 15 },
        },
      ],
    }),
  );
  const node = document.markdownTree[1];
  assert.ok(node);
  assert.equal(node.destination, 'b');
  assert.equal(node.linkKind, 'shortcut');
  assert.deepEqual(node.definitionSpan, [7, 13]);
});
