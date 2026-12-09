import assert from 'node:assert/strict';
import { test } from 'node:test';
import { WorkerClient } from '../src/worker-client.ts';

test('dispose settles pending and future requests without posting more work', async () => {
  const original = globalThis.Worker;
  const messages = [];
  let terminated = false;
  globalThis.Worker = class {
    addEventListener() {}
    postMessage(message) { messages.push(message); }
    terminate() { terminated = true; }
  };
  try {
    const client = new WorkerClient();
    const input = {type: 'local', source: 'text', config: {rules: {}}};
    const first = client.request(input);
    const second = client.request(input);
    client.dispose();
    assert.equal(terminated, true);
    const count = messages.length;
    for (const response of await Promise.all([first, second, client.request(input)])) {
      assert.match(response.error, /disposed/);
    }
    assert.equal(messages.length, count);
  } finally {
    globalThis.Worker = original;
  }
});
