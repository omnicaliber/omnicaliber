import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import test from 'node:test';
import type {
  InputCheckRequest,
  MappedProse,
  StructuredFields,
} from '../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { worker as comparison } from '../examples/compare-prose.ts';
import { worker as deployment } from '../examples/deployment.ts';
import {
  Fetcher,
  Invocation,
  Scalars,
  scalarRule,
  Worker,
  WorkerDecisions,
} from '../src/worker.ts';

function scalar(
  supplied?: StructuredFields['fields'][number]['value'],
): StructuredFields {
  const value = supplied ?? { kind: 'decimal', value: '9007199254740993.01' };
  return {
    capability: 'omnicaliber/structured-fields@1',
    source: { role: 'primary', path: 'input.json' },
    identity: 'a'.repeat(64),
    snapshot: { digest: 'b'.repeat(64), byte_length: 80 },
    complete: true,
    fields: [
      {
        id: 'amount',
        selector: '$.amount',
        value,
        ...(value.kind !== 'missing' && {
          location: {
            span: { start: 10, end: 30 },
            pointer: '/amount',
            coarse: false,
          },
        }),
      },
    ],
  };
}

function request(supplied?: InputCheckRequest['inputs']): InputCheckRequest {
  const inputs = supplied ?? { record: scalar() };
  return {
    protocol: 2,
    request: 1,
    operation: 'check-inputs@1',
    export: 'check',
    options: {},
    inputs,
    plan: 'plan-identity',
  };
}

function prose(): MappedProse {
  const text = 'hello';
  return {
    capability: 'omnicaliber/mapped-prose@1',
    identity: 'c'.repeat(64),
    source: { role: 'primary', path: 'statement.md' },
    snapshot: { digest: 'd'.repeat(64), byte_length: text.length },
    representation: { digest: 'e'.repeat(64), byte_length: text.length },
    extraction: {},
    format: 'markdown',
    provider: 'markdown',
    complete: true,
    outcomes: [],
    segments: [{ id: 'segment-0', text, span: { start: 0, end: text.length } }],
  };
}

const field = (value: StructuredFields['fields'][number]['value']) =>
  new Invocation({ record: scalar(value) }).field('record', 'amount');
test('scalar values preserve precision, missing/null, and strict calendar dates', () => {
  assert.equal(
    field({ kind: 'decimal', value: '9007199254740993.01' }).decimal(),
    '9007199254740993.01',
  );
  for (const kind of ['missing', 'null'] as const) {
    const value = field({ kind });
    assert.equal(value.kind, kind);
    assert.throws(() => value.decimal(), /record\/amount/);
    assert.throws(() => value.text(), /record\/amount/);
  }
  for (const date of ['0001-01-01', '2000-02-29', '9999-12-31']) {
    assert.equal(field({ kind: 'string', value: date }).date(), date);
  }
  for (const date of [
    '0000-01-01',
    '1900-02-29',
    '2024-04-31',
    '2024-1-01',
    '20240101',
    '2024-W01-1',
    '2024-01-01T00:00:00Z',
    '2024-01-01\n',
  ]) {
    assert.throws(
      () => field({ kind: 'string', value: date }).date(),
      /record\/amount/,
    );
  }
  assert.ok(
    field({ kind: 'string', value: '2024-12-31' }).date() <
      field({ kind: 'string', value: '2025-01-01' }).date(),
  );
});

test('collected and yielded findings and outcomes survive later failure, with ownership checks', async () => {
  const invocation = new Invocation({ text: prose() });
  const other = new Invocation({ text: prose() });
  const result = await invocation.evaluate(async function* () {
    invocation.results.add(
      invocation.finding('collected', invocation.evidence('text', 'segment-0')),
    );
    invocation.results.add(
      invocation.outcome('text', 'segment-0', 'uncertain'),
    );
    invocation.results.add(other.outcome('text', 'segment-0', 'foreign'));
    yield invocation.finding('foreign', other.evidence('text', 'segment-0'));
    yield invocation.finding(
      'yielded',
      invocation.evidence('text', 'segment-0'),
    );
    invocation.inputs.text.identity = 'changed';
    throw new Error('failed later');
  }, 'plan');
  assert.deepEqual(
    result.findings.map((finding) => finding.message),
    ['collected', 'yielded'],
  );
  assert.deepEqual(
    result.outcomes?.map((outcome) => outcome.reason),
    ['uncertain'],
  );
  assert.equal(result.errors?.length, 3);
  assert.match(result.errors?.[2] ?? '', /failed later/);
  assert.equal(result.inputs.text.identity, 'c'.repeat(64));
  assert.equal(result.plan, 'plan');
});

test('independent targets catch declared failures and retain nested labels for unexpected errors', async () => {
  const invocation = new Invocation({ text: prose() });
  const result = await invocation.evaluate(async () => {
    await invocation.results.independent(
      'first',
      () => {
        throw new TypeError('bad value');
      },
      (error) => error instanceof TypeError,
    );
    invocation.results.add(
      invocation.finding('sibling', invocation.evidence('text', 'segment-0')),
    );
    await invocation.results.independent(
      'outer',
      async () => {
        await invocation.results.independent(
          'inner',
          () => {
            throw new Error('unexpected');
          },
          () => false,
        );
      },
      () => false,
    );
    assert.fail('dependent work must not run');
  });
  assert.equal(result.findings.length, 1);
  assert.deepEqual(result.errors, [
    'first: bad value',
    'outer/inner: unexpected',
  ]);
});

test('invalid dependencies prevent evaluation', async () => {
  const worker = new Worker('test', '1.0.0', {
    check: scalarRule({
      options: () => ({}),
      inputs: () => ({ record: new Scalars({ amount: '$.amount' }) }),
      check: () => {
        throw new Error('predicate ran');
      },
    }),
  });
  for (const mutate of [
    (input: StructuredFields) => {
      input.fields[0].selector = '$.changed';
    },
    (input: StructuredFields) => {
      input.fields.push(input.fields[0]);
    },
    (input: StructuredFields) => {
      input.source.role = 'other';
    },
    (input: StructuredFields) => {
      input.identity = 'invalid';
    },
    (input: StructuredFields) => {
      input.fields[0].location = {
        span: { start: 0, end: 100 },
        pointer: '',
        coarse: false,
      };
    },
  ]) {
    const input = scalar();
    mutate(input);
    await assert.rejects(
      worker.handle(request({ record: input })),
      (error: Error) => !error.message.includes('predicate ran'),
    );
  }
  const result = await worker.handle(request());
  assert.ok('findings' in result);
  assert.deepEqual(result.errors, ['predicate ran']);
});

test('missing fields cannot anchor findings while null fields can', async () => {
  for (const kind of ['missing', 'null'] as const) {
    const invocation = new Invocation({ record: scalar({ kind }) });
    const result = await invocation.evaluate(() => [
      invocation.finding('present', invocation.field('record', 'amount')),
    ]);
    assert.equal(result.findings.length, kind === 'missing' ? 0 : 1);
    assert.equal(result.errors?.length, kind === 'missing' ? 1 : 0);
  }
});

test('prose comparison retains contradiction, support, uncertainty, and host failure', async () => {
  for (const [answers, findings, outcomes] of [
    [{ contradiction: 0.95, supported: 0.05 }, 1, 0],
    [{ contradiction: 0.05, supported: 0.95 }, 0, 0],
    [{ contradiction: 0.1, supported: 0.1 }, 0, 1],
  ] as const) {
    const result = await comparison.handle(
      {
        ...request({ statement: prose(), reference: prose() }),
        export: 'comparison',
      },
      new WorkerDecisions(async ({ id }) => ({
        id,
        result: { model: 'fixture', answers },
      })),
    );
    assert.ok('findings' in result);
    assert.equal(result.findings.length, findings);
    assert.equal(result.outcomes?.length, outcomes);
    assert.deepEqual(result.errors, []);
    if (findings) {
      assert.deepEqual(
        result.findings[0].facts.map((fact) => fact.input),
        ['statement', 'reference'],
      );
    }
  }
  const failed = await comparison.handle(
    {
      ...request({ statement: prose(), reference: prose() }),
      export: 'comparison',
    },
    new WorkerDecisions(async ({ id }) => ({ id, error: 'budget exhausted' })),
  );
  assert.ok('findings' in failed);
  assert.deepEqual(failed.errors, ['budget exhausted']);
  const incomplete = prose();
  incomplete.complete = false;
  const invocation = new Invocation({ text: incomplete });
  const incompleteResult = await invocation.evaluate(() => []);
  assert.deepEqual(incompleteResult.errors, ['text: incomplete projection']);
});

test('decision requests are sequential even when callers use Promise.all', async () => {
  let outstanding = 0;
  const decisions = new WorkerDecisions(async ({ id }) => {
    assert.equal(++outstanding, 1);
    await new Promise((resolve) => setImmediate(resolve));
    outstanding--;
    return { id, result: { model: 'fixture', answers: { supported: 1 } } };
  });
  const answers = await Promise.all([
    decisions.decide('one', { supported: '?' }),
    decisions.decide('two', { supported: '?' }),
  ]);
  assert.equal(answers.length, 2);
});

test('deployment worker serves planning through a real process without native bindings', {
  timeout: 10_000,
}, async (context) => {
  const child = spawn(process.execPath, ['javascript/examples/deployment.ts'], {
    cwd: new URL('../../', import.meta.url),
  });
  context.after(() => {
    child.kill();
  });
  const output: Buffer[] = [];
  child.stdout.on('data', (chunk) => {
    output.push(chunk);
  });
  const exited = new Promise((resolve, reject) => {
    child.on('exit', resolve);
    child.on('error', reject);
  });
  child.stdin.end(
    JSON.stringify({
      protocol: 2,
      request: 1,
      operation: 'plan-inputs@1',
      export: 'tested-build',
      options: { environments: ['production_eu'] },
      request_identity: 'request',
      sources: {
        primary: { capabilities: ['omnicaliber/structured-fields@1'] },
      },
    }),
  );
  assert.equal(await exited, 0);
  const response = JSON.parse(Buffer.concat(output).toString());
  assert.equal(response.id, 'typescript-deployment');
  assert.equal(response.result.requests.length, 2);
});

test('semantic worker exchanges JSON lines and echoes evidence identities', {
  timeout: 10_000,
}, async (context) => {
  const child = spawn(
    process.execPath,
    ['javascript/examples/compare-prose.ts'],
    { cwd: new URL('../../', import.meta.url) },
  );
  context.after(() => {
    child.kill();
  });
  const lines = createInterface({ input: child.stdout });
  const exited = new Promise((resolve, reject) => {
    child.on('exit', resolve);
    child.on('error', reject);
  });
  const inputs = { statement: prose(), reference: prose() };
  child.stdin.write(
    `${JSON.stringify({ ...request(inputs), export: 'comparison' })}\n`,
  );
  const responses = [];
  for await (const line of lines) {
    const message = JSON.parse(line);
    if (message.operation === 'decide@1') {
      child.stdin.write(
        `${JSON.stringify({ id: message.id, result: { model: 'fixture', answers: { contradiction: 0.99, supported: 0.01 } } })}\n`,
      );
    } else {
      responses.push(message);
      child.stdin.end();
    }
  }
  assert.equal(await exited, 0);
  assert.equal(responses.length, 1);
  assert.equal(responses[0].result.findings.length, 1);
  assert.equal(responses[0].result.inputs.statement.identity, 'c'.repeat(64));
});

// The example's predicate should retain a mismatch before an independent bad value.
test('deployment checks retain valid siblings when a field has the wrong type', async () => {
  const inputs: InputCheckRequest['inputs'] = {};
  const declarations = {
    release: { build: 'candidate', date: '2026-01-01' },
    eu: { build: 'old', approved: true, expires: '2025-01-01' },
    us: { build: true, approved: true, expires: '2027-01-01' },
  };
  for (const [name, fields] of Object.entries(declarations)) {
    inputs[name] = {
      ...scalar(),
      fields: Object.entries(fields).map(([id, value]) => ({
        id,
        selector:
          name === 'release'
            ? `$.release.${id === 'date' ? 'deploy_on' : id}`
            : `$.environments.${name}.${{ build: 'tested_build', approved: 'approved', expires: 'approval_expires' }[id]}`,
        value: {
          kind: typeof value === 'boolean' ? 'boolean' : 'string',
          value,
        } as StructuredFields['fields'][number]['value'],
        location: { span: { start: 0, end: 1 }, pointer: '', coarse: false },
      })),
    };
  }
  const result = await deployment.handle({
    ...request(inputs),
    export: 'tested-build',
    options: { environments: ['eu', 'us'] },
  });
  assert.ok('findings' in result);
  assert.equal(result.findings.length, 1);
  assert.match(result.errors?.[0] ?? '', /^us: us\/build:/);
  const approval = await deployment.handle({
    ...request(inputs),
    export: 'deployment-approval',
    options: { environments: ['eu', 'us'] },
  });
  assert.ok('findings' in approval);
  assert.equal(approval.findings.length, 1);
  assert.deepEqual(approval.errors, []);
});

test('comment and graph projections expose typed evidence without inferring absence', async () => {
  const invocation = new Invocation({
    comments: {
      capability: 'omnicaliber/code-comments@1',
      identity: 'comments',
      source: { role: 'primary', path: 'source.ts' },
      snapshot: scalar().snapshot,
      complete: false,
      errors: ['context extraction failed'],
      comments: [
        {
          id: 'comment',
          text: 'This returns a value',
          context_id: 'context',
          context: 'return;',
          context_complete: true,
          documentation: false,
        },
      ],
    },
    graph: {
      capability: 'omnicaliber/relationships@1',
      identity: 'graph',
      source: { role: 'primary', path: 'requirements.json' },
      snapshot: scalar().snapshot,
      selection: { scope: 'review', kinds: ['verifies'] },
      scope: 'review',
      complete: true,
      declarations: {},
      nodes: [
        {
          id: 'requirement',
          role: 'requirement',
          attributes: {},
          evidence: 'node-evidence',
          absence_complete: false,
        },
      ],
      edges: [],
      outcomes: [],
    },
  });
  const result = await invocation.evaluate(() => {
    const comment = invocation.comments('comments').comments[0];
    assert.ok(comment.context);
    invocation.results.add(
      invocation.finding(
        'contradiction',
        comment.evidence,
        comment.context.evidence,
      ),
    );
    const requirement = invocation.relationships('graph').nodes[0];
    assert.equal(requirement.absence_complete, false);
    invocation.results.add(
      invocation.outcome(
        'graph',
        requirement.id,
        'Reviewer coverage is incomplete',
      ),
    );
  });
  assert.equal(result.findings[0].facts.length, 2);
  assert.equal(result.outcomes?.[0].status, 'inconclusive');
  assert.deepEqual(result.errors, [
    'comments: context extraction failed',
    'comments: incomplete projection',
  ]);
  assert.throws(
    () => invocation.prose('comments'),
    /expected omnicaliber\/mapped-prose/,
  );
  assert.throws(
    () => invocation.outcome('graph', 'unknown', 'unavailable'),
    /unknown outcome target/,
  );
});

test('a rejected decision does not poison later callbacks', async () => {
  const decisions = new WorkerDecisions(async ({ id }) =>
    id === '1'
      ? { id, error: 'budget exhausted' }
      : { id, result: { model: 'fixture', answers: { supported: 0.8 } } },
  );
  await assert.rejects(
    decisions.decide('first', { supported: 'Supported?' }),
    /budget exhausted/,
  );
  const answers = await decisions.decide('second', { supported: 'Supported?' });
  assert.equal(answers.supported, 0.8);
});

test('record rules enumerate scalar rows and retain projection errors', async () => {
  const base = scalar();
  const projection = {
    ...base,
    capability: 'omnicaliber/structured-records@1' as const,
    selector: '$.rows[*]',
    fields: [{ ...base.fields[0], id: 'r0/amount' }],
    records: [
      {
        id: 'r0',
        pointer: '/rows/0',
        fields: { amount: 'r0/amount' },
        errors: [],
      },
    ],
    errors: ['r1: malformed row'],
  };
  const worker = new Worker('test', '1.0.0', {
    check: scalarRule({
      options: (value) => value,
      inputs: () => ({
        record: new Scalars({ amount: '$.amount' }, 'primary', '$.rows[*]'),
      }),
      check(invocation) {
        for (const row of invocation.records('record')) {
          const amount = row.fields.amount;
          assert.equal(amount.decimal(), '9007199254740993.01');
          invocation.results.add(invocation.finding('amount mismatch', amount));
        }
      },
    }),
  });
  const result = await worker.handle(request({ record: projection }));
  assert.ok('findings' in result);
  assert.equal(result.findings.length, 1);
  assert.equal(result.findings[0].facts[0].fact, 'r0/amount');
  assert.deepEqual(result.errors, ['record: r1: malformed row']);
  await assert.rejects(
    worker.handle(
      request({ record: { ...projection, selector: '$.other[*]' } }),
    ),
    /selector/,
  );
  await assert.rejects(
    worker.handle(
      request({
        record: {
          ...projection,
          records: [...projection.records, projection.records[0]],
        },
      }),
    ),
    /enumeration/,
  );
});

test('a fetch-only export isolates failures and keeps partial evidence', async () => {
  const calls: string[] = [];
  const result = { id: 'A', scope: 'body', artifacts: [], errors: ['missing'] };
  const ticket = new Fetcher({
    async fetch(url) {
      calls.push(url);
      if (url.endsWith('/private')) {
        throw new Error('secret');
      }
      return result;
    },
  });
  const worker = new Worker('sample', '1', { ticket });
  const source = {
    protocol: 2,
    request: 1,
    export: 'ticket',
    options: {},
    url: 'https://example.org/private',
    operation: 'fetch',
  } as const;
  for (const invalid of [
    { ...source, operation: 'enumerate' as const },
    { ...request(), export: 'ticket' },
    source,
  ]) {
    const [reply] = await Array.fromAsync(worker.respond(invalid));
    assert.ok(reply.error);
    assert.doesNotMatch(reply.error, /secret/);
    assert.equal(reply.result, undefined);
  }
  const url = 'https://example.org/A';
  const [reply] = await Array.fromAsync(
    worker.respond({ ...source, request: 2, url }),
  );
  assert.equal(reply.request, 2);
  assert.deepEqual(reply.result, result);
  assert.deepEqual(calls, [source.url, url]);
});

test('plain fetcher objects dispatch the same operations as Fetcher instances', async () => {
  const result = { id: 'A', scope: 'body', artifacts: [], errors: ['missing'] };
  const ticket = {
    fetch: () => result,
    enumerate: (url: string) => ({
      scope: 'tickets',
      items: [{ id: 'A', url, revision: '1', evidence: result }],
      errors: [],
    }),
  };
  const worker = new Worker('sample', '1', {
    ticket,
    single: { fetch: ticket.fetch },
  });
  const source = {
    protocol: 2,
    request: 1,
    export: 'ticket',
    options: {},
    url: 'https://example.org/A',
  } as const;
  const listing = await worker.handle({ ...source, operation: 'enumerate' });
  assert.deepEqual(listing.items[0].evidence, result);
  assert.deepEqual(
    await worker.handle({ ...source, operation: 'fetch' }),
    result,
  );
  assert.deepEqual(
    await worker.handle({ ...source, export: 'single', operation: 'fetch' }),
    result,
  );
  await assert.rejects(
    worker.handle({ ...source, export: 'single', operation: 'enumerate' }),
    /does not support enumeration/,
  );
});
