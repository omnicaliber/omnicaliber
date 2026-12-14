import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import type { Request } from '../src/worker/runtime.ts';
import {
  type Finding,
  type Invocation,
  inputRule,
  type Outcome,
  Scalars,
  scalarRule,
  Worker,
} from '../src/worker.ts';

interface Action {
  kind: 'raise' | 'decimal' | 'finding' | 'outcome';
  input: string;
  fact: string;
  message: string;
}
interface RuleSpec {
  setup_error?: string;
  fixed?: boolean;
  delivery?: 'return' | 'yield' | 'collect';
  inputs?: Record<
    string,
    { fields: Record<string, string>; source?: string; records?: string }
  >;
  actions?: Action[];
}
interface Case {
  name: string;
  base: string;
  request: Partial<Request>;
  rule: RuleSpec;
  records?: number;
  transport?: boolean;
  expected: { error?: string; result?: unknown };
}
const corpus: { requests: Record<string, Request>; cases: Case[] } = JSON.parse(
  readFileSync(
    new URL(
      '../../tests/fixtures/worker-sdk-conformance.json',
      import.meta.url,
    ),
    'utf8',
  ),
);

function requestFor(entry: Case): Request {
  const request = structuredClone({
    ...corpus.requests[entry.base],
    ...entry.request,
  }) as Request;
  if (entry.records !== undefined && request.operation === 'check-inputs@1') {
    const projection = request.inputs.record;
    assert.equal(projection.capability, 'omnicaliber/structured-records@1');
    if (projection.capability !== 'omnicaliber/structured-records@1') {
      throw new Error('expected records');
    }
    for (let index = 0; index < entry.records; index++) {
      const id = String(index);
      projection.records.push({
        id,
        pointer: `/${index}`,
        fields: { amount: id },
        errors: [],
      });
      projection.fields.push({
        id,
        selector: '$.amount',
        value: { kind: 'null' },
        location: {
          span: { start: 0, end: 1 },
          pointer: `/${index}`,
          coarse: false,
        },
      });
    }
  }
  return request;
}

function* actionItems(
  invocation: Invocation,
  action: Action,
): Generator<Finding | Outcome> {
  switch (action.kind) {
    case 'raise': {
      throw new Error(action.message);
    }
    case 'decimal': {
      invocation.field(action.input, action.fact).decimal();
      return;
    }
    case 'finding': {
      yield invocation.finding(
        action.message,
        invocation.evidence(action.input, action.fact),
      );
      return;
    }
    case 'outcome': {
      yield invocation.outcome(action.input, action.fact, action.message);
      return;
    }
    default: {
      throw new Error('unknown action');
    }
  }
}

const options = (value: Record<string, unknown>) => value;

function workerFor(spec: RuleSpec): Worker {
  const inputs = () => {
    if (spec.setup_error) {
      throw new Error(spec.setup_error);
    }
    return Object.fromEntries(
      Object.entries(
        spec.inputs ?? { record: { fields: { amount: '$.amount' } } },
      ).map(([name, value]) => [
        name,
        new Scalars(value.fields, value.source, value.records),
      ]),
    );
  };
  const check = (invocation: Invocation) => {
    function* items(): Generator<Finding | Outcome> {
      const actions = spec.actions ?? [];
      for (const action of actions) {
        yield* actionItems(invocation, action);
      }
    }
    switch (spec.delivery ?? 'yield') {
      case 'yield': {
        return items();
      }
      case 'return': {
        return [...items()];
      }
      case 'collect': {
        for (const item of items()) {
          invocation.results.add(item);
        }
        return;
      }
      default: {
        throw new Error('unknown delivery');
      }
    }
  };
  return new Worker('conformance', '1', {
    check: spec.fixed
      ? inputRule({ options, check })
      : scalarRule({ options, inputs, check }),
  });
}

if (process.argv[2] === '--serve-case') {
  const entry = corpus.cases.find((value) => value.name === process.argv[3]);
  assert.ok(entry);
  await workerFor(entry.rule).serve();
} else {
  for (const entry of corpus.cases) {
    test(`worker conformance: ${entry.name}`, async () => {
      const request = requestFor(entry);
      if (entry.transport) {
        const child = spawnSync(
          process.execPath,
          [import.meta.filename, '--serve-case', entry.name],
          { input: `${JSON.stringify(request)}\n`, encoding: 'utf8' },
        );
        assert.equal(child.status, 0, child.stderr);
        assert.deepEqual(JSON.parse(child.stdout), {
          protocol: 2,
          request: 1,
          export: 'check',
          id: 'conformance',
          version: '1',
          error: entry.expected.error,
        });
      } else if (entry.expected.error === undefined) {
        assert.deepEqual(
          await workerFor(entry.rule).handle(request),
          entry.expected.result,
        );
      } else {
        await assert.rejects(workerFor(entry.rule).handle(request), {
          message: entry.expected.error,
        });
      }
    });
  }
}
