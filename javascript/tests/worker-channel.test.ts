import assert from 'node:assert/strict';
import { Buffer } from 'node:buffer';
import test from 'node:test';
import { decode, encode } from '@msgpack/msgpack';
import { Channel } from '../src/worker/channel.ts';

const lineSeparator = '\u{2028}';
const bom = '\u{FEFF}';
const messages = [
  { data: { value: { ['__proto__']: { x: 1 }, ':__proto__': 2, '': 3 } } },
  {
    text: `é${lineSeparator}😀`,
    numbers: [0, -1, 0.5, 2 ** 40],
    nothing: null,
  },
  { text: 'x'.repeat(0x0a_0a) },
  { files: [{ source: `${bom}${'é'.repeat(300)}`, lines: 1, title: null }] },
  {},
];

function frame(message: unknown): Buffer {
  const body = encode(message);
  const prefix = Buffer.alloc(4);
  prefix.writeUInt32BE(body.length);
  return Buffer.concat([prefix, body]);
}

async function* chunks(bytes: Buffer, size: number): AsyncGenerator<Buffer> {
  for (let start = 0; start < bytes.length; start += size) {
    yield bytes.subarray(start, start + size);
  }
}

const formats = {
  json: (message: unknown) => Buffer.from(`${JSON.stringify(message)}\n`),
  msgpack: frame,
};

for (const [name, format] of Object.entries(formats)) {
  test(`${name} messages survive any split and get answers in kind`, async () => {
    const input = Buffer.concat(messages.map((message) => format(message)));
    for (const size of [1, 3, 64, input.length]) {
      const sent: Buffer[] = [];
      const channel = new Channel(chunks(input, size), (message) => {
        sent.push(Buffer.from(message as string));
      });
      for (const message of messages) {
        assert.deepEqual(await channel.read(), message);
        channel.write({ ...message, missing: undefined });
      }
      assert.equal(await channel.read(), undefined);
      assert.deepEqual(Buffer.concat(sent), input);
    }
  });
}

test('the last JSON message may lack its newline', async () => {
  const channel = new Channel(chunks(Buffer.from('{"n":1}'), 4), () => {});
  assert.deepEqual(await channel.read(), { n: 1 });
  assert.equal(await channel.read(), undefined);
});

test('a MessagePack message that ends early is an error', async () => {
  const message = frame({ n: 1 });
  assert.deepEqual(decode(message.subarray(4)), { n: 1 });
  for (const end of [2, 4, message.length - 1]) {
    const channel = new Channel(chunks(message.subarray(0, end), 64), () => {});
    await assert.rejects(channel.read(), /inside a message/);
  }
});
