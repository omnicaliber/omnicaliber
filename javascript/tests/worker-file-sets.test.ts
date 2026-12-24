import assert from 'node:assert/strict';
import test from 'node:test';
import type {
  CollectRequest,
  CompareRequest,
} from '../../schemas/worker-protocol/typescript/worker-protocol.ts';
import {
  type Fact,
  fileSetRule,
  Incomplete,
  type Member,
  Worker,
} from '../src/worker.ts';

const collect: CollectRequest = {
  protocol: 2,
  request: 1,
  operation: 'collect',
  export: 'rule',
  options: {},
  root: '/project',
  set: 'usages',
  path: 'src/é.ts',
  snapshot: { digest: 'digest', byte_length: 0 },
  source: 'é flag',
};

const compare: CompareRequest = {
  protocol: 2,
  request: 2,
  operation: 'compare',
  export: 'rule',
  options: { minimum: 1 },
  root: '/project',
  sets: {
    usages: {
      complete: false,
      files: [
        { path: 'a.ts', status: 'collected', facts: ['x', 'y'] },
        { path: 'b.ts', status: 'failed', reason: 'unreadable', facts: [] },
      ],
    },
    registry: { complete: true, files: [] },
  },
};

async function result(
  request: CollectRequest | CompareRequest,
  rule: Partial<Parameters<typeof fileSetRule<Record<string, unknown>>>[0]>,
): Promise<unknown> {
  const worker = new Worker('team', '1.0.0', {
    rule: fileSetRule({
      options: (value) => value,
      collect() {},
      compare() {},
      ...rule,
    }),
  });
  const [response] = await Array.fromAsync(worker.respond(request));
  assert.equal(response.error, undefined);
  return response.result;
}

test('a member gives located facts and its set', async () => {
  const seen: string[] = [];
  const collected = await result(collect, {
    *collect(member) {
      seen.push(member.set, member.name ?? '');
      yield member.sourceFact(2, 6, 'flag');
      yield member.fileFact([null]);
    },
  });
  assert.deepEqual(seen, ['usages', 'é.ts']);
  assert.deepEqual(collected, {
    facts: [
      {
        value: 'flag',
        location: { kind: 'source', span: { start: 3, end: 7 } },
      },
      { value: [null] },
    ],
    errors: [],
  });
});

test('facts before an error are kept', async () => {
  const steps: ((member: Member) => Generator<Fact | Incomplete>)[] = [
    function* (member) {
      yield member.fileFact(1);
      yield new Incomplete('unparsed');
    },
    function* (member) {
      yield member.fileFact(1);
      throw new SyntaxError('unparsed');
    },
  ];
  for (const step of steps) {
    assert.deepEqual(await result(collect, { collect: step }), {
      facts: [{ value: 1 }],
      errors: ['unparsed'],
    });
  }
});

test('findings name facts and files of the request', async () => {
  const compared = await result(compare, {
    *compare({ usages, registry }, { minimum }) {
      assert.equal(minimum, 1);
      assert.equal(registry.complete, true);
      const [first, second] = usages.facts;
      const [, failed] = usages.files;
      assert.equal(failed.reason, 'unreadable');
      yield second.finding(`unlike ${String(first.value)}`, {
        related: [first, failed],
        requiresComplete: ['registry'],
      });
      yield failed.finding('whole file').withCode('missing');
    },
  });
  const fact = { kind: 'fact', set: 'usages', path: 'a.ts' };
  assert.deepEqual(compared, {
    findings: [
      {
        message: 'unlike x',
        primary: { ...fact, index: 1 },
        related: [
          { ...fact, index: 0 },
          { kind: 'file', path: 'b.ts' },
        ],
        requires_complete: ['registry'],
      },
      {
        message: 'whole file',
        code: 'missing',
        primary: { kind: 'file', path: 'b.ts' },
        related: [],
      },
    ],
    errors: [],
  });
});

test('steps that return nothing find nothing', async () => {
  assert.deepEqual(await result(collect, {}), { facts: [], errors: [] });
  assert.deepEqual(await result(compare, {}), { findings: [], errors: [] });
});

test('data alone locates a mapping key and its value', async () => {
  const key = { start: 1, end: 4 };
  const value = { start: 5, end: 6 };
  const data = {
    value: { a: 1 },
    locations: [{ pointer: '' }, { pointer: '/a', key, value }],
  };
  const request = { ...collect, data };
  delete request.source;
  const collected = await result(request, {
    *collect(member) {
      assert.deepEqual(member.data, { a: 1 });
      yield member.keyFact('/a', 'key');
      yield member.fieldFact('/a', 'value');
      yield member.fieldFact('', 'root');
    },
  });
  assert.deepEqual(collected, {
    facts: [
      { value: 'key', location: { kind: 'source', span: key } },
      { value: 'value', location: { kind: 'source', span: value } },
      { value: 'root' },
    ],
    errors: [],
  });
});

test('reference facts keep UTF-8 byte offsets without source', async () => {
  const span = { start: 3, end: 11 };
  const idSpan = { start: 5, end: 10 };
  const request: CollectRequest = {
    ...collect,
    references: {
      origin: { project: 'p', revision: 'r', path: 'doc.md' },
      matches: [
        {
          reference_type: 'skill',
          spelling: './a.txt,',
          id: 'a.txt',
          id_span: idSpan,
          span,
          resolution: { kind: 'missing', reason: 'p:a.txt' },
        },
      ],
    },
  };
  delete request.source;
  const collected = await result(request, {
    *collect(member) {
      for (const match of member.references.matches) {
        yield member.referenceFact(match, match.spelling);
        yield member.referenceFact(match, match.id, match.id_span);
        assert.throws(
          () => member.referenceFact(match, 'bad', { start: 0, end: 6 }),
          RangeError,
        );
      }
    },
  });
  assert.deepEqual(collected, {
    facts: [
      { value: './a.txt,', location: { kind: 'source', span } },
      { value: 'a.txt', location: { kind: 'source', span: idSpan } },
    ],
    errors: [],
  });
});

test('a declaration fact refers to the projected literal without source', async () => {
  const request: CollectRequest = {
    ...collect,
    declarations: {
      capability: 'omnicaliber/declarations@1',
      source: { role: 'primary', path: collect.path },
      identity: 'projection',
      snapshot: collect.snapshot,
      complete: true,
      errors: [],
      declarations: [
        {
          id: 'd',
          name: 'A',
          kind: 'constant',
          value: { kind: 'not-evaluable', reason: 'array' },
          parts: [
            { id: 'root', kind: 'array' },
            {
              id: 'element',
              parent: 'root',
              kind: 'leaf',
              value: { kind: 'string', value: 'é' },
            },
          ],
        },
      ],
    },
  };
  delete request.source;
  const output = await result(request, {
    *collect(member) {
      const part = member.declarations.declarations[0].parts[1];
      yield member.declarationFact(part.evidence, part.value);
    },
  });
  assert.deepEqual((output as { facts: unknown[] }).facts, [
    {
      value: { kind: 'string', value: 'é' },
      location: {
        kind: 'declaration',
        identity: 'projection',
        fact: 'element',
      },
    },
  ]);
});

test('each step declares only its own external inputs', async () => {
  const steps = {
    collect(
      _member: Member,
      _options: unknown,
      declareDependencies: (values: Record<string, string | null>) => void,
    ) {
      declareDependencies({ catalog: '2026-12', lock: null });
    },
  };
  assert.deepEqual(await result(collect, steps), {
    facts: [],
    errors: [],
    dependencies: { values: { catalog: '2026-12', lock: null } },
  });
  assert.deepEqual(
    await result(compare, {
      compare(_sets, _options, declareDependencies) {
        declareDependencies({});
      },
    }),
    { findings: [], errors: [], dependencies: { values: {} } },
  );
  assert.deepEqual(await result(compare, {}), { findings: [], errors: [] });
  assert.deepEqual(
    await result(collect, {
      collect(_member, _options, declareDependencies) {
        declareDependencies({});
        declareDependencies({});
      },
    }),
    {
      facts: [],
      errors: ['Declare dependencies only once per step'],
      dependencies: { values: {} },
    },
  );
});
