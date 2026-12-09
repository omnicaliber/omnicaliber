import assert from 'node:assert/strict';
import test from 'node:test';
import { WorkerDecisions } from '../src/worker.ts';

test('worker decisions preserve typed answers and host errors', async () => {
  const client = new WorkerDecisions(async (request) => ({
    id: request.id,
    result: { model: 'fake', answers: { supported: 0.95 } },
  }));
  assert.deepEqual(
    await client.decide('evidence', { supported: 'Supported?' }),
    { supported: 0.95 },
  );
  const refused = new WorkerDecisions(async (request) => ({
    id: request.id,
    error: 'budget exhausted',
  }));
  await assert.rejects(
    refused.decide('evidence', { supported: 'Supported?' }),
    /budget exhausted/,
  );
});

test('worker decisions reject miscorrelated and malformed responses', async () => {
  for (const reply of [
    { id: 'wrong', result: { model: 'fake', answers: { supported: 1 } } },
    { id: '1', result: { model: 'fake', answers: { supported: NaN } } },
    { id: '1', result: { model: 'fake', answers: { other: 1 } } },
  ]) {
    const client = new WorkerDecisions(async () => reply);
    await assert.rejects(
      client.decide('evidence', { supported: 'Supported?' }),
    );
  }
});
