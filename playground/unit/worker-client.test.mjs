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

test('a crashed worker fails its request and the next request starts another', async () => {
  const original = globalThis.Worker;
  const workers = [];
  globalThis.Worker = class {
    listeners = {};
    messages = [];
    constructor() { workers.push(this); }
    addEventListener(type, listener) { this.listeners[type] = listener; }
    postMessage(message) { this.messages.push(message); }
    terminate() { this.terminated = true; }
  };
  try {
    const client = new WorkerClient();
    const input = {type: 'local', source: 'text', config: {rules: {}}};
    const crashed = client.request(input);
    workers[0].listeners.error();
    assert.match((await crashed).error, /stopped on this input/);
    assert.equal(workers[0].terminated, true);
    assert.equal(workers.length, 1);
    const retried = client.request(input);
    assert.equal(workers.length, 2);
    const [{id}] = workers[1].messages;
    workers[1].listeners.message({data: {id, result: 'done'}});
    assert.equal((await retried).result, 'done');
  } finally {
    globalThis.Worker = original;
  }
});
