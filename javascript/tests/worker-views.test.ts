import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import type { InputCheckRequest } from '../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { Invocation } from '../src/worker.ts';

function inputs(): InputCheckRequest['inputs'] {
  return JSON.parse(
    readFileSync(
      new URL('../../tests/fixtures/worker-views.json', import.meta.url),
      'utf8',
    ),
  );
}

test('views retain evidence, extraction failures, optional context, and coverage', async () => {
  const invocation = new Invocation(inputs());
  const prose = invocation.prose('prose');
  assert.equal(prose.complete, false);
  assert.equal(prose.segments[0].confidence, undefined);
  assert.equal(prose.outcomes[0].reason, 'extraction failed');
  const comments = invocation.comments('comments');
  assert.equal(comments.comments[0].context, undefined);
  assert.deepEqual(comments.errors, ['context unavailable']);
  const context = comments.comments[1].context;
  assert.ok(context);
  assert.equal(context.text, 'code');
  assert.equal(context.evidence.alias, 'ctx');
  const declarations = invocation.declarations('declarations');
  assert.equal(declarations.complete, false);
  const [declared, other] = declarations.declarations;
  assert.equal(declared.name, 'MAX');
  assert.deepEqual(declared.value, { kind: 'number', value: '10000000' });
  assert.equal(declared.comment?.evidence.alias, 'decl-comment');
  assert.equal(declared.valueEvidence?.alias, 'decl-value');
  assert.deepEqual(other.value, { kind: 'not-evaluable', reason: 'mapping' });
  assert.equal(other.valueEvidence, undefined);
  assert.equal(other.comment, undefined);
  const graph = invocation.relationships('graph');
  assert.equal(graph.nodes[0].absence_complete, false);
  assert.equal(graph.nodes[0].id, 'node');
  assert.equal(graph.nodes[0].evidence.alias, 'node-evidence');
  assert.equal(graph.edges[0].evidence.alias, 'edge-evidence');
  const row = invocation.records('records')[0];
  assert.deepEqual(row.errors, ['missing value']);
  assert.equal(row.fields.missing.kind, 'missing');
  assert.equal(row.fields.null.kind, 'null');
  const result = await invocation.evaluate(() => [
    invocation.finding(
      'valid',
      prose.segments[0].evidence,
      context.evidence,
      graph.nodes[0].evidence,
      row.fields.null,
    ),
    invocation.finding('invalid', row.fields.missing),
  ]);
  assert.equal(result.findings.length, 1);
  assert.ok(result.errors?.includes('prose: incomplete projection'));
  assert.ok(result.errors?.includes('comments: context unavailable'));
  assert.ok(result.errors?.includes('declarations: incomplete projection'));
});

test('captured values and evidence survive caller mutation', () => {
  const supplied = inputs();
  const invocation = new Invocation(supplied);
  const source = supplied.prose;
  assert.equal(source.capability, 'omnicaliber/mapped-prose@1');
  if (source.capability !== 'omnicaliber/mapped-prose@1') {
    throw new Error('fixture');
  }
  source.segments[0].text = 'changed';
  invocation.inputs.prose.identity = 'changed';
  const segment = invocation.prose('prose').segments[0];
  assert.equal(segment.text, 'hello');
  assert.equal(segment.evidence.identity, 'a'.repeat(64));
  assert.throws(() => Object.assign(segment, { id: 'changed' }), TypeError);
  const graph = invocation.relationships('graph');
  Object.assign(graph.nodes[0].attributes.nested as object, {
    value: 'changed',
  });
  assert.deepEqual(
    invocation.relationships('graph').nodes[0].attributes.nested,
    { value: 'original' },
  );
});

test('valid results survive foreign handles and later callback failure', async () => {
  const invocation = new Invocation(inputs());
  const foreign = new Invocation(inputs()).prose('prose').segments[0].evidence;
  const evidence = invocation.prose('prose').segments[0].evidence;
  invocation.outcome('prose', 's', 'not collected');
  const result = await invocation.evaluate(function* () {
    yield invocation.finding('valid', evidence).withCode('valid');
    yield invocation.finding('foreign', foreign);
    yield invocation.outcome('prose', 'omitted', 'extraction omitted target');
    throw new Error('later callback failed');
  });
  assert.equal(result.findings.length, 1);
  assert.equal(result.findings[0].code, 'valid');
  assert.equal(result.outcomes?.length, 1);
  assert.ok(result.errors?.includes('later callback failed'));
  assert.ok(result.errors?.includes('evidence belongs to another invocation'));
  assert.throws(
    () => invocation.outcome('prose', 'unknown', 'unknown'),
    /unknown/,
  );
});

test('empty and malformed projections and wrong capabilities fail explicitly', async () => {
  const supplied = inputs();
  const source = supplied.prose;
  if (source.capability !== 'omnicaliber/mapped-prose@1') {
    throw new Error('fixture');
  }
  source.segments = [];
  const invocation = new Invocation(supplied);
  assert.deepEqual(invocation.prose('prose').segments, []);
  const emptyResult = await invocation.evaluate(() => []);
  assert.ok(emptyResult.errors?.length);
  assert.throws(() => invocation.prose('records'), /expected/);
  assert.throws(() => invocation.comments('records'), /expected/);
  assert.throws(() => invocation.relationships('records'), /expected/);
  assert.throws(() => invocation.records('prose'), /expected/);
  source.segments = [{ id: 's', text: 'hello', span: { start: 0, end: 5 } }];
  Reflect.deleteProperty(source.segments[0], 'text');
  const malformed = new Invocation(supplied);
  const result = await malformed.evaluate(() => {
    malformed.prose('prose');
  });
  assert.ok(
    result.errors?.some((error) => error.includes('invalid prose segment')),
  );
});

test('confidence is optional but supplied values must be probabilities', () => {
  for (const confidence of [null, true, '0.9', -0.1, 1.1, NaN]) {
    const supplied = inputs();
    const source = supplied.prose;
    if (source.capability !== 'omnicaliber/mapped-prose@1') {
      throw new Error('fixture');
    }
    Object.assign(source.segments[0], { confidence });
    assert.throws(
      () => new Invocation(supplied).prose('prose'),
      /invalid prose segment/,
    );
  }
  const supplied = inputs();
  const source = supplied.prose;
  if (source.capability !== 'omnicaliber/mapped-prose@1') {
    throw new Error('fixture');
  }
  source.segments[0].confidence = 0.95;
  assert.equal(
    new Invocation(supplied).prose('prose').segments[0].confidence,
    0.95,
  );
});

test('literal evidence belongs to the element in the captured declaration', async () => {
  const facts = inputs();
  const projection = facts.declarations;
  assert.equal(projection.capability, 'omnicaliber/declarations@1');
  projection.declarations[0].parts = [
    { id: 'items', kind: 'array' },
    {
      id: 'option',
      parent: 'items',
      kind: 'leaf',
      value: { kind: 'string', value: 'refund' },
    },
  ];
  const invocation = new Invocation(facts);
  const [root, element] =
    invocation.declarations('declarations').declarations[0].parts;
  assert.equal(element.parent, root.id);
  assert.ok(Object.isFrozen(element.value));
  const result = await invocation.evaluate(() => [
    invocation.finding('Unexpected option', element.evidence),
  ]);
  assert.equal(result.findings[0].facts[0].fact, 'option');
});

test('right operands and computed keys retain their own evidence', () => {
  const facts = inputs();
  const projection = facts.declarations;
  assert.equal(projection.capability, 'omnicaliber/declarations@1');
  const [update] = projection.declarations;
  update.operator = '+=';
  update.operand = [
    { id: 'mapping', kind: 'object' },
    {
      id: 'value',
      parent: 'mapping',
      kind: 'leaf',
      reference: 'Flags.X',
      computed_key_id: 'key',
      computed_key_reference: 'Reasons.IDLE',
    },
    {
      id: 'static',
      parent: 'mapping',
      kind: 'leaf',
      key: 'ads-hide',
      key_id: 'token',
    },
  ];
  const invocation = new Invocation(facts);
  const [view] = invocation.declarations('declarations').declarations;
  assert.equal(view.operator, '+=');
  assert.equal(view.parts.length, 0);
  const part = view.operand[1];
  assert.equal(part.reference, 'Flags.X');
  assert.equal(part.computed_key_reference, 'Reasons.IDLE');
  assert.equal(part.computedKeyEvidence?.alias, 'key');
  assert.equal(view.operand[2].keyEvidence?.alias, 'token');
  assert.equal(part.evidence.alias, 'value');
});

test('source text preserves syntax and one document anchor', () => {
  const text = 'Café\r\n```\nOK\n```';
  const document = {
    capability: 'omnicaliber/source-text@1' as const,
    identity: 'a'.repeat(64),
    source: { role: 'primary', path: 'guide.md' },
    snapshot: { digest: 'b'.repeat(64), byte_length: Buffer.byteLength(text) },
    complete: true,
    text,
  };
  const invocation = new Invocation({ page: document });
  assert.equal(invocation.sourceText('page'), text);
  assert.equal(
    invocation.evidence('page', 'document').identity,
    document.identity,
  );
  const partial = new Invocation({ page: { ...document, complete: false } });
  assert.throws(() => partial.sourceText('page'), /complete source text/);
});
